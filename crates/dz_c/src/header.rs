//! A library's C side (spec §15.5, T-0083): the header a C or C++ program includes, and what
//! `dz_glue.c` holds in place of `main`: each `#[export]` function under its own name, the
//! init function that makes the statics and runs the library's `main`, and the shutdown that
//! drops them.
//!
//! The header lays the structs that cross out as `types.rs` does, field for field: C may hold
//! one, copy one and read what it can name. What it has no name for (a `List`, an optional, a
//! union) is laid out where it is held, as a struct with no name.

use std::collections::HashMap;
use std::fmt::Write;

use dz_ast::{ItemKind, Vis};
use dz_check::{FnSig, ItemSig};
use dz_hir::ty::{FloatTy, Ty};
use dz_project::{cname, ModuleId, OutputKind};
use dz_resolve::{SymbolId, SymbolKind};

use crate::types::int_name;
use crate::Gen;

/// The header being written.
#[derive(Default)]
struct Header {
    /// The structs named so far, in the order found: declared, then defined.
    structs: Vec<SymbolId>,
    enums: Vec<SymbolId>,
    defined: Vec<SymbolId>,
    /// The structs' definitions, each after those it holds by value.
    defs: String,
}

/// `name`, or with a `_` after it where C or C++ keeps the word.
fn free_name(name: &str) -> String {
    let name = crate::types::sanitize(name);
    if cname::is_keyword(&name) {
        format!("{name}_")
    } else {
        name
    }
}

/// `v` as an integer constant every compiler reads without a warning.
fn constant(v: i128) -> String {
    if v > i64::MAX as i128 {
        format!("{v}ULL")
    } else if v == i64::MIN as i128 {
        format!("(-{}LL - 1)", i64::MAX)
    } else if v > i32::MAX as i128 || v <= i32::MIN as i128 {
        format!("{v}LL")
    } else {
        format!("{v}")
    }
}

impl Gen<'_> {
    /// The root module's `#[export]` functions, in the order they are written.
    fn exports(&self) -> Vec<(SymbolId, FnSig)> {
        self.table
            .exports
            .iter()
            .filter(|s| self.res.symbol(**s).module == self.ws.root)
            .filter_map(|s| match self.table.get(*s) {
                Some(ItemSig::Fn(sig)) => Some((*s, sig.clone())),
                _ => None,
            })
            .collect()
    }

    /// What the glue of a library holds after its statics: the exported functions, init and
    /// shutdown. `main` is the C name of the library's own `main`, when it has one.
    pub(crate) fn library_tail(&mut self, main: Option<&str>) -> String {
        let module = self.ws.module(self.ws.root);
        let (init, shutdown) = module.setup_names();
        let shared = module.build.output == OutputKind::SharedLib;
        // A shared library shows only what it exports: the build hides the rest.
        let mark = if shared {
            "#if defined(_WIN32)\n#define DZ_EXPORT __declspec(dllexport)\n#else\n\
             #define DZ_EXPORT __attribute__((visibility(\"default\")))\n#endif\n"
        } else {
            "#define DZ_EXPORT\n"
        };
        // A build made to be checked: an unoptimised one, and any with the checked memory.
        let checks = if self.optimized { "DZ_CHECK_MEMORY" } else { "1" };
        let mut out = format!(
            "\n#include <stdio.h>\n{mark}\
             // 0 not set up, 1 being set up, 2 ready, 3 shut down.\n\
             static int dz_library_state = 0;\n\
             #if {checks}\n\
             #define DZ_LIBRARY_READY(name) \\\n    do {{ \\\n        \
             if (dz_library_state == 0) {{ dz_panic(\"`\" name \"` was called before `{init}`, which sets the library up\"); }} \\\n        \
             if (dz_library_state == 3) {{ dz_panic(\"`\" name \"` was called after `{shutdown}`, which took the library down\"); }} \\\n    \
             }} while (0)\n\
             #else\n#define DZ_LIBRARY_READY(name) ((void)0)\n#endif\n"
        );
        for (sym, sig) in self.exports() {
            let name = self.res.symbol(sym).name.clone();
            let Some(f) = self.fn_name(sym, &[]) else { continue };
            let ret = self.c_ty(&sig.ret);
            let params: Vec<String> = sig
                .params
                .iter()
                .enumerate()
                .map(|(i, p)| format!("{} a{i}", self.c_ty(&p.ty)))
                .collect();
            let list = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
            // What the function gives back is C's to keep, so it is on the heap.
            let mut args: Vec<String> = (0..params.len()).map(|i| format!("a{i}")).collect();
            if self.named_takes_result(&f) {
                args.push(self.heap_placement_text());
            }
            let give = if ret == "void" { "" } else { "return " };
            let _ = write!(
                out,
                "\nDZ_EXPORT {ret} {name}({list});\nDZ_EXPORT {ret} {name}({list}) {{\n    \
                 DZ_LIBRARY_READY(\"{name}\");\n    {give}{f}({});\n}}\n",
                args.join(", ")
            );
        }
        let main = main.map(|m| format!("    {m}();\n")).unwrap_or_default();
        let _ = write!(
            out,
            "\nDZ_EXPORT void {init}(void);\nDZ_EXPORT void {init}(void) {{\n    \
             if (dz_library_state != 0) {{ dz_panic(\"`{init}` was called twice\"); }}\n    \
             dz_library_state = 1;\n    dz_library_start();\n    dz_statics_init();\n{main}    \
             dz_library_state = 2;\n}}\n\
             \nDZ_EXPORT void {shutdown}(void);\nDZ_EXPORT void {shutdown}(void) {{\n    \
             if (dz_library_state != 2) {{ dz_panic(dz_library_state == 3 ? \"`{shutdown}` was called twice\" : \"`{shutdown}` was called before `{init}` returned\"); }}\n    \
             dz_library_state = 3;\n    dz_library_stop();\n    dz_statics_drop();\n    \
             fflush(stdout);\n}}\n"
        );
        out
    }

    /// The header of the library, and its file's name.
    pub(crate) fn library_header(
        &mut self,
        files: &HashMap<ModuleId, Vec<dz_resolve::ParsedFile>>,
    ) -> (String, String) {
        let module = self.ws.module(self.ws.root);
        let name = module.name.clone();
        let stem = name.replace("::", "_");
        let (init, shutdown) = module.setup_names();
        let has_main = self.res.lookup(self.ws.root, "main").is_some();
        let docs: HashMap<&str, String> = files
            .get(&self.ws.root)
            .into_iter()
            .flatten()
            .flat_map(|f| f.ast.items.iter().map(move |i| (f.file, i)))
            .filter_map(|(file, i)| match &i.kind {
                ItemKind::Fn(f) => Some((f.name.name.as_str(), self.doc_text(file, &i.docs))),
                _ => None,
            })
            .collect();

        let mut h = Header::default();
        let mut fns = String::new();
        for (sym, sig) in self.exports() {
            let name = self.res.symbol(sym).name.clone();
            let mut taken: Vec<String> = Vec::new();
            let params: Vec<String> = sig
                .params
                .iter()
                .map(|p| {
                    let mut n = free_name(&p.name);
                    while taken.contains(&n) {
                        n.push('_');
                    }
                    taken.push(n.clone());
                    self.declared(&mut h, &p.ty, &n)
                })
                .collect();
            let list = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
            let text = docs.get(name.as_str()).map(|d| comment(d)).unwrap_or_default();
            let proto = match &sig.ret {
                Ty::Void | Ty::Never => format!("void {name}({list})"),
                ret => self.declared(&mut h, ret, &format!("{name}({list})")),
            };
            let _ = write!(fns, "\n{text}{proto};\n");
        }
        let mut next = 0;
        while next < h.structs.len() {
            let sym = h.structs[next];
            self.define_struct(&mut h, sym);
            next += 1;
        }

        let guard: String = stem.to_ascii_uppercase();
        let mut out = format!(
            "// The C interface of the Dazzle library `{name}`. Generated by `dz build`: do not \
             edit.\n#ifndef DAZZLE_{guard}_H\n#define DAZZLE_{guard}_H\n\n#include <stdbool.h>\n\
             #include <stddef.h>\n#include <stdint.h>\n\n\
             #ifdef __cplusplus\nextern \"C\" {{\n#endif\n"
        );
        let own = |g: &Self, s: SymbolId| g.res.symbol(s).module == g.ws.root;
        // A type of a module this one uses may be in another library's header too.
        let once = |out: &mut String, own: bool, c: &str, text: &str| {
            if own {
                out.push_str(text);
            } else {
                let _ =
                    write!(out, "#ifndef DAZZLE_TYPE_{c}\n#define DAZZLE_TYPE_{c}\n{text}#endif\n");
            }
        };
        for &e in &h.enums {
            let c = self.mangle(&Ty::plain(e));
            let Some(ItemSig::Enum { backing, variants, .. }) = self.table.get(e) else { continue };
            let mut text = format!("typedef {} {c};\n", int_name(*backing));
            let names: Vec<String> = variants.iter().map(|v| v.name.clone()).collect();
            for (i, v) in names.iter().enumerate() {
                let value = self.enum_value(e, i).text().parse().unwrap_or(i as i128);
                let _ = writeln!(text, "#define {c}_{v} (({c}){})", constant(value));
            }
            out.push('\n');
            once(&mut out, own(self, e), &c, &text);
        }
        if !h.structs.is_empty() {
            out.push('\n');
        }
        for &s in &h.structs {
            let c = self.mangle(&Ty::plain(s));
            // Written again with the definition, which C11 and C++ both allow.
            let _ = writeln!(out, "typedef struct {c} {c};");
        }
        out.push_str(&h.defs);
        let setup = if has_main { " and runs its `main`" } else { "" };
        let _ = write!(
            out,
            "\n// Sets the library up: builds its statics{setup}. Call it once, before anything \
             else\n// here, on the thread that will call the rest.\nvoid {init}(void);\n\
             // Takes it down: drops its statics. Nothing here may be called after it.\n\
             void {shutdown}(void);\n{fns}\n#ifdef __cplusplus\n}}\n#endif\n\n#endif\n"
        );
        (format!("{stem}.h"), out)
    }

    /// A declaration's `///` lines, their markers left out.
    fn doc_text(&self, file: dz_span::FileId, docs: &[dz_span::Span]) -> String {
        let Some(source) = self.map.try_get(file) else { return String::new() };
        docs.iter()
            .filter_map(|s| source.text().get(s.start as usize..s.end as usize))
            .map(|l| {
                let l = l.trim_end().trim_start_matches('/');
                l.strip_prefix(' ').unwrap_or(l)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Whether the header names struct `sym`: one of a module's own, neither generic nor a
    /// `view struct`, or one of the standard library's with nothing private in it.
    fn header_names(&self, sym: SymbolId, args: &[Ty]) -> bool {
        let s = self.res.symbol(sym);
        let Some(ItemSig::Struct(sig)) = self.table.get(sym) else { return false };
        args.is_empty()
            && self.ws.module(s.module).foreign.is_none()
            && !self.table.is_view_struct(sym)
            && (s.module != self.ws.prelude || sig.fields.iter().all(|f| f.vis == Vis::Public))
    }

    /// The type a pointer to `t` is written with, or `None` for one C cannot name, which is
    /// pointed at as `void`.
    fn pointee(&mut self, h: &mut Header, t: &Ty) -> Option<String> {
        match t {
            Ty::Bool | Ty::Char | Ty::Int(_) | Ty::Float(_) => Some(self.c_ty(t)),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => Some("const char*".to_owned()),
            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner }
                if self.trait_object(t).is_none() =>
            {
                let inner = self.pointee(h, inner).unwrap_or_else(|| "void".to_owned());
                Some(pointer(&inner, *mutable))
            }
            Ty::Named { sym, .. } if self.header_enum(h, *sym) => Some(self.mangle(t)),
            Ty::Named { sym, args } if self.header_names(*sym, args) => {
                if !h.structs.contains(sym) {
                    h.structs.push(*sym);
                }
                Some(self.mangle(t))
            }
            _ => None,
        }
    }

    /// Whether `sym` is a Dazzle enum, which the header then declares.
    fn header_enum(&self, h: &mut Header, sym: SymbolId) -> bool {
        if self.res.symbol(sym).kind != SymbolKind::Enum
            || self.ws.module(self.res.symbol(sym).module).foreign.is_some()
        {
            return false;
        }
        if !h.enums.contains(&sym) {
            h.enums.push(sym);
        }
        true
    }

    /// `name` declared with type `t`, as C writes it: `float speed`, `const engine_World* w`,
    /// `int32_t (*f)(void)`, `float m[16]`. Every type it names goes into the header.
    fn declared(&mut self, h: &mut Header, t: &Ty, name: &str) -> String {
        match t {
            Ty::Bool | Ty::Char | Ty::Int(_) => format!("{} {name}", self.c_ty(t)),
            Ty::Float(FloatTy::F32) => format!("float {name}"),
            Ty::Float(FloatTy::F64) => format!("double {name}"),
            Ty::CStr | Ty::ConstCStr | Ty::RawCStr => format!("const char* {name}"),
            Ty::Str | Ty::ConstStr => {
                format!("struct {{ const uint8_t* ptr; size_t len; }} {name}")
            }
            Ty::Slice { mutable, elem } => self.slice(h, elem, *mutable, name),
            Ty::ConstSlice(elem) => self.slice(h, elem, false, name),
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } | Ty::Ref { inner, .. } => {
                if let Some(tr) = self.trait_object(t) {
                    let vt = if self.thin_trait(tr) { "" } else { " const void* vt;" };
                    return format!("struct {{ void* data;{vt} }} {name}");
                }
                // What C holds as the thing itself: `&[]T`, `&str`, a reference to one.
                let is_ref = matches!(t, Ty::Ref { .. });
                let itself = matches!(
                    **inner,
                    Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr
                );
                if (is_ref && itself) || self.ref_to_ref(t) {
                    let inner = inner.clone();
                    return self.declared(h, &inner, name);
                }
                let mutable = matches!(
                    t,
                    Ty::Ptr { mutable: true, .. }
                        | Ty::OwnPtr { mutable: true, .. }
                        | Ty::Ref { mutable: true, .. }
                );
                let to = self.pointee(h, inner).unwrap_or_else(|| "void".to_owned());
                format!("{} {name}", pointer(&to, mutable))
            }
            Ty::Fn { view: true, .. } => {
                format!("struct {{ void (*code)(void); void* env; }} {name}")
            }
            Ty::Fn { params, ret, .. } => {
                let ps: Vec<String> =
                    params.iter().map(|p| self.declared(h, p, "").trim_end().to_owned()).collect();
                let ps = if ps.is_empty() { "void".to_owned() } else { ps.join(", ") };
                let head = format!("(*{name})({ps})");
                match &**ret {
                    Ty::Void | Ty::Never => format!("void {head}"),
                    ret => self.declared(h, ret, &head),
                }
            }
            Ty::Optional(inner) if self.niche(inner) => self.declared(h, inner, name),
            Ty::Optional(inner) => {
                let value = self.declared(h, inner, "value");
                format!("struct {{ bool has; {value}; }} {name}")
            }
            Ty::Array { len, elem } => {
                self.declared(h, elem, &format!("{name}[{}]", (*len).max(1)))
            }
            Ty::Tuple(ts) => {
                let mut fields = String::new();
                for (i, t) in ts.iter().enumerate() {
                    let _ = write!(fields, " {};", self.declared(h, t, &format!("v{i}")));
                }
                if ts.is_empty() {
                    fields.push_str(" char unused;");
                }
                format!("struct {{{fields} }} {name}")
            }
            Ty::Range(inner) => {
                let start = self.declared(h, inner, "start");
                let end = self.declared(h, inner, "end");
                format!("struct {{ {start}; {end}; bool inclusive; }} {name}")
            }
            // A `SourceLocation`: its constant's address.
            Ty::Builtin(_) => format!("const void* {name}"),
            Ty::Named { sym, args } => {
                if self.header_enum(h, *sym) {
                    return format!("{} {name}", self.mangle(t));
                }
                if self.header_names(*sym, args) {
                    if !h.structs.contains(sym) {
                        h.structs.push(*sym);
                    }
                    self.define_struct(h, *sym);
                    return format!("{} {name}", self.mangle(t));
                }
                let body = self.body_of(h, *sym, args, " ");
                format!("struct {{ {body}}} {name}")
            }
            // The checker lets nothing else cross (`DZ0713`).
            _ => {
                self.unsupported(format!("the type {t:?} in a C header"));
                format!("int {name}")
            }
        }
    }

    fn slice(&mut self, h: &mut Header, elem: &Ty, mutable: bool, name: &str) -> String {
        let to = self.pointee(h, elem).unwrap_or_else(|| "void".to_owned());
        format!("struct {{ {} ptr; size_t len; }} {name}", pointer(&to, mutable))
    }

    /// The definition of a struct the header names, once, after those it holds.
    fn define_struct(&mut self, h: &mut Header, sym: SymbolId) {
        if h.defined.contains(&sym) {
            return;
        }
        h.defined.push(sym);
        let c = self.mangle(&Ty::plain(sym));
        let body = self.body_of(h, sym, &[], "\n    ");
        let text = format!("struct {c} {{\n    {}\n}};\n", body.trim_end());
        if self.res.symbol(sym).module == self.ws.root {
            let _ = write!(h.defs, "\n{text}");
        } else {
            let _ = write!(
                h.defs,
                "\n#ifndef DAZZLE_TYPE_{c}\n#define DAZZLE_TYPE_{c}\n{text}#endif\n"
            );
        }
    }

    /// The members of `sym` at `args`, as `Gen::define_named` lays them out, with `after`
    /// after each.
    fn body_of(&mut self, h: &mut Header, sym: SymbolId, args: &[Ty], after: &str) -> String {
        let mut out = String::new();
        let mut line = |text: String| {
            out.push_str(&text);
            out.push(';');
            out.push_str(after);
        };
        match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let tys = self.table.field_types(sym, args, &s.fields);
                let names: Vec<String> = s.fields.iter().map(|f| free_name(&f.name)).collect();
                if self.is_thin_impl(sym) {
                    line("const void* dz_vt".to_owned());
                }
                let vt_at = self.table_field_at(sym);
                let arenas = self.arena_fields(sym);
                for (i, (f, t)) in names.iter().zip(&tys).enumerate() {
                    if vt_at == Some(i) {
                        line("const void* dz_vt".to_owned());
                    }
                    if let Some((_, slot)) = arenas.iter().find(|(k, _)| *k == i) {
                        line(format!("void* {}", crate::arena_slot(slot)));
                    }
                    line(self.declared(h, t, f));
                }
                if vt_at.is_some_and(|i| i >= tys.len()) {
                    line("const void* dz_vt".to_owned());
                }
                if tys.is_empty() {
                    line("char unused".to_owned());
                }
            }
            Some(ItemSig::Union { variants, .. }) => {
                line("uint32_t tag".to_owned());
                let mut held = String::new();
                for (i, v) in variants.iter().enumerate() {
                    let tys = self.table.payload_types(sym, args, v);
                    if tys.is_empty() {
                        continue;
                    }
                    let text = match v.carries {
                        Some(c) => self.declared(h, &Ty::plain(c), &format!("v{i}")),
                        None => {
                            let mut fields = String::new();
                            for (f, t) in v.fields.iter().zip(&tys) {
                                let d = self.declared(h, t, &free_name(&f.name));
                                let _ = write!(fields, " {d};");
                            }
                            format!("struct {{{fields} }} v{i}")
                        }
                    };
                    let _ = write!(held, " {text};");
                }
                line(format!("union {{{held} char unused; }} u"));
            }
            _ => line("char unused".to_owned()),
        }
        out
    }
}

/// `const T*` or `T*`, a pointer to a pointer written after it.
fn pointer(to: &str, mutable: bool) -> String {
    match (mutable, to.ends_with('*')) {
        (true, _) => format!("{to}*"),
        (false, false) => format!("const {to}*"),
        (false, true) => format!("{to} const*"),
    }
}

/// A documentation comment as C's line comments.
fn comment(text: &str) -> String {
    text.lines()
        .map(|l| {
            // A line ending in `\` would carry the comment on to the next in C.
            let l = l.trim_end().trim_end_matches('\\').trim_end();
            if l.is_empty() {
                "//\n".to_owned()
            } else {
                format!("// {l}\n")
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_fit_the_type_c_gives_them() {
        assert_eq!(constant(3), "3");
        assert_eq!(constant(-1), "-1");
        assert_eq!(constant(1 << 40), "1099511627776LL");
        assert_eq!(constant(u64::MAX as i128), "18446744073709551615ULL");
        assert_eq!(constant(i64::MIN as i128), "(-9223372036854775807LL - 1)");
    }

    #[test]
    fn a_pointer_says_what_may_be_written_through_it() {
        assert_eq!(pointer("engine_World", true), "engine_World*");
        assert_eq!(pointer("engine_World", false), "const engine_World*");
        assert_eq!(pointer("const char*", false), "const char* const*");
    }

    #[test]
    fn a_comment_never_runs_on() {
        assert_eq!(comment("a\\\n\nb"), "// a\n//\n// b\n");
    }
}
