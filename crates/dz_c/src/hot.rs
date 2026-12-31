//! A program whose code can be swapped while it runs (`dz dev`, T-1580).
//!
//! Its own code is a library, loaded by a small program that keeps what must outlive it: the
//! runtime (`dz_rt.c`, a library of its own, built with `DZ_SWAP`), the C libraries it uses, and
//! its state. New code is a second library; the old one stays loaded, so that whatever still
//! points into it, a literal's text or the function a thread is in, stays good. What the two have
//! to share is reached through a pointer the runtime sets (`runtime/hot.c`):
//!
//! - **a static** is one, the first library's: each library has storage for it, `<name>__own`,
//!   and names it through `<name>__at`, which the runtime points at the first one's. A static of
//!   each thread's own is reached through a function that gives the address on this thread.
//! - **a function used as a value** is a small function that calls through `<f>__slot`, which the
//!   runtime sets to the newest code's `f` in every library loaded: a function kept in the
//!   program's state is the new one after a swap.
//! - **a trait's table** is written over with the new code's.
//!
//! The runtime does all that only if the values the old code made are what the new code takes
//! them for: each library says what its types are ([`Gen::hot_tail`]), as the checker knows them
//! and not as C does, which has no names for an enum's variants. A type both libraries have and
//! say differently has its values in the state written anew (`shape.rs`), or is a program that has to
//! start again.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fmt::Write as _;

use crate::events::Events;
use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_resolve::{SymbolId, SymbolKind};

use crate::shape::Shapes;
use crate::Gen;

/// A static, as the library tells the runtime of it.
pub struct HotStatic {
    /// `game::SCORE`, or `game::SCORE#state` for the byte that says whether it is built.
    shown: String,
    /// Its C type's name, which says enough of a type described apart.
    ty: String,
    /// The pointer it is reached through.
    at: String,
}

/// A table of functions, of a trait's methods or of a struct's `virtual` ones.
pub struct HotTable {
    pub name: String,
    /// The C type it is of, which has a member for each method.
    pub layout: String,
    /// The trait, or the struct, it is the table of.
    pub of: SymbolId,
    pub concrete: Ty,
}

/// The pointer a function used as a value is called through.
pub(crate) fn slot_of(f: &str) -> String {
    format!("{f}__slot")
}

impl<'a> Gen<'a> {
    /// The global `name` of the C type `c`, which each library has room for and one library's is
    /// used: the C that reaches it.
    pub(crate) fn hot_static(
        &mut self,
        name: &str,
        shown: &str,
        c: &str,
        tls: &str,
        init: &str,
    ) -> String {
        let at = format!("{name}__at");
        let _ = writeln!(self.static_globals, "static {tls}{c} {name}__own{init};");
        let place = if tls.is_empty() {
            let _ = writeln!(self.static_globals, "{c}* {at} = &{name}__own;");
            self.static_externs.push(format!("extern {c}* {at};"));
            format!("(*{at})")
        } else {
            let _ = writeln!(
                self.static_globals,
                "static void* {name}__mine(void) {{ return &{name}__own; }}\n\
                 dz_hot_here {at} = {name}__mine;"
            );
            self.static_externs.push(format!("extern dz_hot_here {at};"));
            format!("(*({c}*){at}())")
        };
        self.hot_statics.push(HotStatic { shown: shown.to_owned(), ty: c.to_owned(), at });
        place
    }

    /// `f`, a C function that is a value of the plain function type `ty`, as the value: `f`
    /// itself, or what calls the newest code's `f` in a build whose code can be swapped.
    pub(crate) fn hot_fn(&mut self, f: String, ty: &Ty) -> String {
        let Ty::Fn { params, ret, .. } = ty else { return f };
        if !self.ws.hot {
            return f;
        }
        let name = format!("{f}__hot");
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let slot = slot_of(&f);
        let fn_c = self.c_ty(ty);
        // One line of the glue's, declared in each file, as a trait's table is.
        let _ = writeln!(self.vtable_defs, "static {fn_c} {slot} = {f};");
        let ret_c = self.c_ty(ret);
        let mut list: Vec<String> =
            params.iter().enumerate().map(|(i, p)| format!("{} a{i}", self.c_ty(p))).collect();
        if self.passes_result(ret) {
            let a = self.allocator_ptr();
            list.push(format!("{} a{}", self.c_ty(&a), list.len()));
        }
        let args: Vec<String> = (0..list.len()).map(|i| format!("a{i}")).collect();
        let list = if list.is_empty() { "void".to_owned() } else { list.join(", ") };
        let ret_kw = if ret_c == "void" { "" } else { "return " };
        let _ = writeln!(self.helper_protos, "static {ret_c} {name}({list});");
        // `static` inside: one function, in the glue, whose address is the value (`split_helpers`).
        let _ = write!(
            self.helper_defs,
            "static {ret_c} {name}({list}) {{\n    static char one;\n    (void)one;\n    \
             {ret_kw}{slot}({});\n}}\n\n",
            args.join(", ")
        );
        self.hot_fns.push((f, ty.clone()));
        name
    }

    /// Notes the table `name`, of `of`'s methods for a `concrete`.
    pub(crate) fn hot_table(&mut self, name: &str, layout: &str, of: SymbolId, concrete: &Ty) {
        if self.ws.hot {
            let (name, layout) = (name.to_owned(), layout.to_owned());
            self.hot_tables.push(HotTable { name, layout, of, concrete: concrete.clone() });
        }
    }

    /// The methods a table of the C type `layout` has, a line each: the name, and after a tab what C
    /// calls it as.
    fn hot_methods(&mut self, layout: &str) -> String {
        let mut is = String::new();
        for line in self.types.entry(layout).def.lines() {
            if let Some((name, _)) = line.split_once("(*").and_then(|(_, l)| l.split_once(')')) {
                let _ = writeln!(is, "fn {name}\t{}", line.trim());
            }
        }
        is
    }

    /// `t` and every type it is made of, in one number: two versions of the code that have the
    /// same one can use each other's. Of a type the state does not reach, which a thread may have
    /// all the same.
    pub(crate) fn hot_digest(&mut self, t: &Ty) -> u64 {
        let mut out = BTreeMap::new();
        self.hot_type(t, &mut out, &mut HashSet::new());
        out.iter().fold(0, |h, (name, (_, is))| fnv1a(&format!("{h:x} {name} {is}")))
    }

    /// What the library is asked for by name, `dz_hot_code_here`: everything the runtime needs to
    /// run it and to put it in another's place.
    pub(crate) fn hot_tail(&mut self, events: &Events, shapes: Shapes) -> String {
        let Events { text, state, c, tick, run, drop } = events;
        let mut out = text.clone();
        // The statics first, which the state's may use.
        let mut reload = String::new();
        if !self.static_reloads.is_empty() {
            reload.push_str("\n    dz_statics_reload();");
        }
        match self.reload_glue(state) {
            Some(g) => reload.push_str(&format!("\n    {g}(({c}*)state);")),
            None if reload.is_empty() => {}
            None => reload.push_str("\n    (void)state;"),
        }
        // None where nothing has a `reload`, so that the runtime can say that nothing was done.
        let on_reload = if reload.is_empty() { "NULL" } else { "dz_on_reload" };
        if !reload.is_empty() {
            let _ = write!(out, "\nstatic void dz_on_reload(void* state) {{{reload}\n}}\n");
        }
        let types = self.hot_types(state);
        let held = shapes.statics.clone();
        // By name: a build that keeps some from the last one meets them in another order.
        self.hot_fns.sort_by(|a, b| a.0.cmp(&b.0));
        self.hot_tables.sort_by(|a, b| a.name.cmp(&b.name));
        let fns: Vec<(String, String, u64)> = (self.hot_fns.clone().into_iter())
            .map(|(f, ty)| (f, self.c_ty(&ty), self.hot_digest(&ty)))
            .collect();
        let tables: Vec<(String, u64)> = (0..self.hot_tables.len())
            .map(|i| {
                let t = &self.hot_tables[i];
                let (name, layout, concrete) =
                    (t.name.clone(), t.layout.clone(), t.concrete.clone());
                let of = self.hot_digest(&concrete);
                (name, fnv1a(&format!("{of:x} {}", self.hot_methods(&layout))))
            })
            .collect();
        let mut list = |ty: &str, name: &str, rows: Vec<String>| {
            if rows.is_empty() {
                return "NULL, 0".to_owned();
            }
            let n = rows.len();
            let _ = write!(out, "\nstatic {ty} {name}[] = {{\n    {}\n}};\n", rows.join(",\n    "));
            format!("{name}, {n}")
        };
        let q = crate::c_string_text;
        let fns: Vec<String> = fns
            .iter()
            .map(|(f, ty, digest)| {
                format!(
                    "{{\"{f}\", \"{ty} {digest:x}\", (dz_hot_any*)&{f}__slot, (dz_hot_any){f}__hot}}"
                )
            })
            .collect();
        let tables: Vec<String> = tables
            .iter()
            .map(|(name, digest)| format!("{{\"{name}\", \"{digest:x}\", &{name}, sizeof {name}}}"))
            .collect();
        let types = types
            .iter()
            .map(|(name, (shown, is))| {
                format!("{{\"{}\", \"{}\", {}}}", q(name), q(shown), long_literal(is))
            })
            .collect();
        let statics = (self.hot_statics.iter())
            .map(|s| {
                let (held, ends) = held.get(&s.shown).copied().unwrap_or_default();
                let (shown, ty) = (q(&s.shown), q(&s.ty));
                format!("{{\"{shown}\", \"{ty}\", (void**)&{}, {}, {ends}}}", s.at, held as u8)
            })
            .collect();
        let types = list("const dz_hot_type", "dz_hot_types", types);
        let statics = list("const dz_hot_static", "dz_hot_statics", statics);
        let fns = list("const dz_hot_fn", "dz_hot_fns", fns);
        let tables = list("const dz_hot_table", "dz_hot_tables", tables);
        let (text, shapes) = self.hot_shape_rows(shapes);
        out.push_str(&text);
        let _ = write!(
            out,
            "\n#if defined(_WIN32)\n#define DZ_HOT_EXPORT __declspec(dllexport)\n#else\n\
             #define DZ_HOT_EXPORT __attribute__((visibility(\"default\")))\n#endif\n\
             static const void* dz_tt_row(uint32_t id);\n\
             DZ_HOT_EXPORT const dz_hot_code* dz_hot_code_here(void);\n\
             DZ_HOT_EXPORT const dz_hot_code* dz_hot_code_here(void) {{\n    \
             static const dz_hot_code code = {{\n        \"{}\", sizeof({c}), _Alignof({c}),\n        \
             {types},\n        {statics},\n        {fns},\n        {tables},\n        {shapes},\n        \
             dz_statics_init, dz_statics_drop, dz_thread_statics_drop,\n        \
             dz_on_start, {tick}, {run}, {drop}, {on_reload}, dz_tt_row\n    }};\n    return &code;\n}}\n",
            q(c),
        );
        out
    }

    /// Every type a value kept from one version of the code to the next may be of, by its C name:
    /// how it is shown, and what it is, a field or a variant to a line. The state's, the statics',
    /// and what those hold or point at; and, where they hold a trait's object or a base's, every
    /// type of this program that may be behind it.
    fn hot_types(&mut self, state: &Ty) -> BTreeMap<String, (String, String)> {
        let mut out = BTreeMap::new();
        let mut open: HashSet<SymbolId> = HashSet::new();
        let statics: Vec<Ty> = (self.hir.bodies())
            .filter_map(|(_, b)| match b.owner {
                dz_hir::BodyOwner::Static(sym) => match self.table.get(sym) {
                    Some(ItemSig::Static(t)) => Some(t.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        self.hot_type(state, &mut out, &mut open);
        for t in &statics {
            self.hot_type(t, &mut out, &mut open);
        }
        let tables: Vec<(SymbolId, Ty, String)> = (self.hot_tables.iter())
            .map(|t| (t.of, t.concrete.clone(), t.layout.clone()))
            .collect();
        let mut done: BTreeSet<usize> = BTreeSet::new();
        loop {
            let mut more = false;
            for (i, (of, concrete, layout)) in tables.iter().enumerate() {
                let reached = open.contains(of)
                    || self.table.with_bases(*of).iter().any(|b| open.contains(b));
                if reached && done.insert(i) {
                    more = true;
                    // An object made before is called through the table it was made with.
                    let methods = self.hot_methods(layout);
                    out.insert(layout.clone(), (self.res.symbol(*of).name.clone(), methods));
                    self.hot_type(concrete, &mut out, &mut open);
                }
            }
            if !more {
                return out;
            }
        }
    }

    /// `t` and all it holds, into `out`; `open` is every trait and struct met.
    fn hot_type(
        &mut self,
        t: &Ty,
        out: &mut BTreeMap<String, (String, String)>,
        open: &mut HashSet<SymbolId>,
    ) {
        let mut todo = vec![t.clone()];
        while let Some(t) = todo.pop() {
            match &t {
                Ty::Ptr { inner, .. }
                | Ty::OwnPtr { inner, .. }
                | Ty::Ref { inner, .. }
                | Ty::Optional(inner)
                | Ty::Fallible(inner)
                | Ty::Range(inner)
                | Ty::ConstSlice(inner) => todo.push((**inner).clone()),
                Ty::Array { elem, .. } | Ty::Slice { elem, .. } => todo.push((**elem).clone()),
                Ty::Tuple(ts) => todo.extend(ts.iter().cloned()),
                // One the new code does not have goes on as it was, and is given these.
                Ty::Fn { params, ret, .. } => {
                    todo.extend(params.iter().cloned());
                    todo.push((**ret).clone());
                }
                Ty::Variant(sym, _, args) => {
                    todo.push(Ty::Named { sym: *sym, args: args.clone() });
                }
                Ty::Named { sym, args } => {
                    open.insert(*sym);
                    if self.res.symbol(*sym).kind == SymbolKind::Trait {
                        continue;
                    }
                    let name = self.mangle(&t);
                    if out.contains_key(&name) {
                        continue;
                    }
                    let shown = dz_check::type_name(self.res, &t);
                    out.insert(name.clone(), (shown, String::new()));
                    let is = self.hot_named(*sym, args, &mut todo);
                    out.insert(name.clone(), (out[&name].0.clone(), is));
                }
                _ => {}
            }
        }
    }

    /// What the named type `sym` at `args` is, and what it holds, into `todo`.
    pub(crate) fn hot_named(&mut self, sym: SymbolId, args: &[Ty], todo: &mut Vec<Ty>) -> String {
        let mut is = String::new();
        // As the program writes the type, then by the name C has for it, which says its module.
        let line = |g: &Self, is: &mut String, name: &str, t: &Ty| {
            let _ = writeln!(is, "{name}: {}\t{}", dz_check::type_name(g.res, t), g.mangle(t));
        };
        match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let fields = self.table.field_types(sym, args, &s.fields);
                // An arena the compiler keeps for a field, which follows from what the program's
                // functions do with it (T-0120), so that an edit of one can add it.
                let arenas = self.arena_fields(sym);
                if s.packed {
                    is.push_str("#[packed]\n");
                }
                if s.polymorphic || self.is_thin_impl(sym) {
                    is.push_str("a table of its methods\n");
                }
                for (i, (f, t)) in s.fields.iter().zip(&fields).enumerate() {
                    if arenas.iter().any(|(k, _)| *k == i) {
                        let _ = writeln!(is, "{}'s memory", f.name);
                    }
                    line(self, &mut is, &f.name, t);
                }
                todo.extend(fields);
            }
            Some(ItemSig::Enum { backing, variants, values, .. }) => {
                let _ = writeln!(is, "its numbers: {}", format!("{backing:?}").to_lowercase());
                let mut next = 0i128;
                for (i, v) in variants.iter().enumerate() {
                    let n = values.get(i).copied().flatten().unwrap_or(next);
                    next = n.wrapping_add(1);
                    let _ = writeln!(is, "{} = {n}", v.name);
                }
            }
            Some(ItemSig::Union { variants, .. }) => {
                for v in variants {
                    let _ = writeln!(is, "{}", v.name);
                    let types = self.table.payload_types(sym, args, v);
                    for (i, t) in types.iter().enumerate() {
                        let name = v.fields.get(i).map_or("", |f| f.name.as_str());
                        line(self, &mut is, &format!("{}.{name}", v.name), t);
                    }
                    todo.extend(types);
                }
            }
            _ => {}
        }
        // A map's places and a heap's order are what these said when a key was put in.
        let how: Vec<String> = (self.table.impls().iter())
            .filter(|i| i.foreign.is_none() && i.module != self.res.prelude)
            .filter(|i| matches!(&i.self_ty, Ty::Named { sym: s, .. } if *s == sym))
            .filter(|i| {
                matches!(&*self.res.symbol(i.trait_ref.trait_sym).name, "Hash" | "Eq" | "Ord")
            })
            .filter_map(|i| {
                let text = self.map.try_get(i.file)?.text().get(i.block_span.range())?.to_owned();
                Some(text.split_whitespace().collect::<Vec<_>>().join(" "))
            })
            .collect();
        if !how.is_empty() {
            let _ = writeln!(is, "its hash or order\t{:x}", fnv1a(&how.join(" ")));
        }
        is
    }
}

/// `text` as a C string literal, a part to a line: `cl.exe` takes no part past 16 KiB.
fn long_literal(text: &str) -> String {
    let parts: Vec<String> =
        text.lines().map(|l| format!("\"{}\\n\"", crate::c_string_text(l))).collect();
    if parts.is_empty() {
        return "\"\"".to_owned();
    }
    parts.join(" ")
}

pub(crate) fn fnv1a(text: &str) -> u64 {
    text.bytes()
        .fold(0xcbf2_9ce4_8422_2325, |h, b| (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3))
}
