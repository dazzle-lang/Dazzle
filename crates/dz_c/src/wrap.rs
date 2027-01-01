//! C++ libraries through C wrappers the compiler writes (T-0352, D-0145).
//!
//! C cannot include a C++ header, nor call what one declares: a namespace's functions, an
//! overload and a class's methods have mangled names, and a class is made and destroyed by
//! code. So for each C++ header a program imports, `dz` writes `extern "C"` functions that
//! call what the header declares, which a C++ compiler builds and the C output calls as it
//! calls any C function. The whole header is wrapped, one translation unit to each
//! declaration ([`units`]), built the first time a program imports it and kept in the project,
//! so calling a function for the first time compiles nothing; a link takes the objects whose
//! functions the C names. A declaration that several imports read, one's header including
//! another's, is wrapped for one of them ([`wrapped_elsewhere`]).
//!
//! **What crosses.** Only what C and C++ agree on: numbers, `bool`, an enum as its integer,
//! and pointers. A class goes by pointer both ways: a parameter by value is a pointer to the
//! bytes the C built or moved there, which the wrapper moves into the call and then destroys,
//! and a result by value is built where the C's pointer says. A reference is a pointer. So
//! neither side needs to know how the other passes a struct, and the C's own struct for a
//! class only needs its size, its alignment and its public fields where C++ put them.
//!
//! **A class in C** is a struct of the same size and alignment, its public fields at their
//! offsets and the rest bytes of padding (`Gen::define_mirror`). A class C++ does not say is
//! trivially copyable cannot be moved as bytes, which is how C moves everything: it is kept
//! on the heap, and the C struct, its box, holds the pointer to it ([`Layout::boxed`]). Its
//! drop is its destructor, through a wrapper. One C++ hands out by reference or pointer is
//! reached through a box the runtime keeps for its address, `dz_cpp_anchor` (T-0377).

use std::collections::{HashMap, HashSet};
use std::fmt::Write;
use std::path::Path;

use dz_check::ItemSig;
use dz_cppimport::{CType, Decl, DeclKind, Header, Layout, Method, Param, Receiver};
use dz_hir::ty::Ty;
use dz_project::ModuleId;
use dz_resolve::SymbolId;

use crate::ir::Expr;
use crate::names;
use crate::Gen;

/// What a wrapper calls: a free function, or a member of a class, both by their index in
/// the header ([`Header::decls`], a class's `methods`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Target {
    Fn(usize),
    Method(usize, usize),
}

/// A header's wrappers: what every unit of them includes first, the library's headers and the
/// helpers the wrappers use, which `dz` compiles once for them all (T-0765), and the units.
pub struct Units {
    pub prelude: String,
    pub units: Vec<Unit>,
}

/// One translation unit of wrappers: its file's stem, the functions it defines, and its text
/// after the prelude ([`Units::prelude`]). A unit that defines none checks the layouts the C
/// output was given, and is compiled but never linked.
pub struct Unit {
    pub name: String,
    pub symbols: Vec<String>,
    pub text: String,
}

fn prefix(module: &str) -> String {
    format!("dzw_{}_", names::module(module))
}

/// The wrapper of `target` called with its first `arity` parameters: the rest are defaults,
/// which C++ supplies, so each count a call may stop at is a function of its own.
pub fn symbol(module: &str, header: &Header, target: Target, arity: usize) -> String {
    let p = prefix(module);
    let (base, all) = match target {
        Target::Fn(i) => {
            let d = &header.decls[i];
            let n = match &d.kind {
                DeclKind::Fn { params, .. } => params.len(),
                _ => 0,
            };
            (format!("{p}_{}__{i}", names::item(&d.name)), n)
        }
        Target::Method(i, k) => {
            let d = &header.decls[i];
            let m = &methods(d)[k];
            let name = if m.is_ctor { "new".to_owned() } else { names::item(&m.name) };
            (format!("{p}_{}__{name}__{i}_{k}", names::item(&d.name)), m.params.len())
        }
    };
    if arity < all {
        format!("{base}_a{arity}")
    } else {
        base
    }
}

/// The wrapper that destroys a class `decl` (its destructor, or its heap box's `delete`).
pub fn drop_symbol(module: &str, header: &Header, decl: usize) -> String {
    format!("{}_{}__drop_{decl}", prefix(module), names::item(&header.decls[decl].name))
}

/// The wrapper that makes a moved-from class `decl` again with its default constructor.
pub fn reset_symbol(module: &str, header: &Header, decl: usize) -> String {
    format!("{}_{}__reset_{decl}", prefix(module), names::item(&header.decls[decl].name))
}

/// The wrapper that makes a class `decl` at its default, by its default constructor
/// (T-0368), given where for a panic.
pub fn default_symbol(module: &str, header: &Header, decl: usize) -> String {
    format!("{}_{}__default_{decl}", prefix(module), names::item(&header.decls[decl].name))
}

/// A class's destructor as C++ names it, for a panic: `hz::Owner::~Owner`.
fn dtor_name(cpp: &str) -> String {
    let class = cpp.trim_start_matches("::");
    let plain = class.split('<').next().unwrap_or(class);
    let last = plain.rsplit("::").next().unwrap_or(plain);
    format!("{class}::~{last}")
}

/// The wrapper that gives the address of global variable `decl` (T-0364).
pub fn static_symbol(module: &str, header: &Header, decl: usize) -> String {
    format!("{}_{}__at_{decl}", prefix(module), names::item(&header.decls[decl].name))
}

/// The wrapper that turns a pointer to class `decl` into one to its `base`th base (T-0018).
pub fn up_symbol(module: &str, header: &Header, decl: usize, base: usize) -> String {
    format!("{}_{}__up{base}_{decl}", prefix(module), names::item(&header.decls[decl].name))
}

fn methods(d: &Decl) -> &[Method] {
    match &d.kind {
        DeclKind::Struct { methods, .. } => methods,
        _ => &[],
    }
}

/// How few arguments a call of these parameters may give: up to the last without a default.
fn least(params: &[Param]) -> usize {
    params.iter().rposition(|p| !p.has_default).map_or(0, |i| i + 1)
}

/// The wrapper of `target` at `arity`, if the header's types let it be written: its symbol.
/// The C output asks this before calling one, so it never names a wrapper [`units`] did
/// not write.
pub fn wrapper(module: &str, header: &Header, target: Target, arity: usize) -> Option<String> {
    let lib = Lib { header };
    let sym = symbol(module, header, target, arity);
    lib.callable(target, arity, &sym).map(|_| sym)
}

/// A declaration of an imported header: its module, and its index in [`Header::decls`].
type DeclId = (ModuleId, usize);

/// Where one is written: its C++ path, its file and its place there.
type Written<'h> = (&'h str, &'h Path, u32);

/// The functions and variables of C++ headers that another module's wrappers reach, each with
/// that module's declaration of it (T-0922).
///
/// An import reads what its headers include too, so ImGui's backend headers, which include
/// `imgui.h`, declare all of ImGui, and each of them wrapped all of it again. As a type is one
/// import's (spec §15.2, `unify_foreign_types`), a function is wrapped for the import whose
/// own header, one its recipe names, declares it, else for the first that reads it. It must be
/// one declaration, at one place of one file, read under the same defines, of those the headers
/// mention: they are what an inline function's body, compiled in its wrapper, may depend on.
fn same_elsewhere(ws: &dz_project::Workspace) -> HashMap<DeclId, DeclId> {
    let mut by_place: HashMap<Written, Vec<(DeclId, bool)>> = HashMap::new();
    for module in ws.modules() {
        let Some(f) = module.foreign.as_ref().filter(|f| f.header.cpp) else { continue };
        for (i, d) in f.header.decls.iter().enumerate() {
            if !matches!(d.kind, DeclKind::Fn { .. } | DeclKind::Static { .. }) {
                continue;
            }
            let Some(file) = f.header.files.get(d.loc.file as usize) else { continue };
            let own = f.header.paths.contains(file);
            let place = (d.cpp.as_str(), file.as_path(), d.loc.start);
            by_place.entry(place).or_default().push(((module.id, i), own));
        }
    }
    let foreign = |m: ModuleId| ws.module(m).foreign.as_ref().expect("it is of an import");
    let mut out = HashMap::new();
    for decls in by_place.into_values() {
        let (of, _) = *decls.iter().find(|(_, own)| *own).unwrap_or(&decls[0]);
        let owner = foreign(of.0);
        for (id, _) in decls {
            let f = foreign(id.0);
            let same = f.header.decls[id.1].kind == owner.header.decls[of.1].kind
                && f.header.defines == owner.header.defines;
            if id != of && same {
                out.insert(id, of);
            }
        }
    }
    out
}

/// The declarations whose wrappers are another module's, so are not written again for their
/// own: see [`same_elsewhere`], and a class, whose one symbol is one import's.
pub fn wrapped_elsewhere(
    ws: &dz_project::Workspace,
    res: &dz_resolve::Resolution,
) -> HashSet<DeclId> {
    let classes = res.foreign_decl.iter().filter(|(&(m, _), &sym)| res.symbol(sym).module != m);
    same_elsewhere(ws).into_keys().chain(classes.map(|(&id, _)| id)).collect()
}

/// Every wrapper of a header, a translation unit to each declaration (see [`Unit`]) that is
/// not `elsewhere` ([`wrapped_elsewhere`]), by its index in the header.
pub fn units(module: &str, header: &Header, elsewhere: impl Fn(usize) -> bool) -> Units {
    let lib = Lib { header };
    let mut out = Vec::new();
    let mut asserts = String::new();
    for (i, d) in header.decls.iter().enumerate() {
        match &d.kind {
            DeclKind::Fn { .. } | DeclKind::Static { .. } if elsewhere(i) => {}
            DeclKind::Fn { params, .. } => {
                let (mut text, mut symbols) = (String::new(), Vec::new());
                for arity in least(params)..=params.len() {
                    let sym = symbol(module, header, Target::Fn(i), arity);
                    if let Some(w) = lib.callable(Target::Fn(i), arity, &sym) {
                        text.push_str(&w);
                        symbols.push(sym);
                    }
                }
                if !symbols.is_empty() {
                    out.push(Unit { name: format!("f{i}"), symbols, text });
                }
            }
            // A global variable's address: C cannot name it, C++ may have mangled it, and
            // the program reads and writes it there (spec §7.7, T-0364).
            DeclKind::Static { ty } => {
                let sym = static_symbol(module, header, i);
                // A class kept on the heap is reached through its box (T-0377).
                let at = if lib.class(ty).is_some_and(|(_, boxed)| boxed) {
                    format!("dz_cpp_anchor((void*)&{VALUE}{})", d.cpp)
                } else {
                    format!("(void*)&{VALUE}{}", d.cpp)
                };
                let text = format!("extern \"C\" void* {sym}(void) {{ return {at}; }}\n");
                out.push(Unit { name: format!("s{i}"), symbols: vec![sym], text });
            }
            DeclKind::Struct { opaque: false, methods, bases, .. } => {
                let Some(layout) = header.layouts.get(&d.cpp) else { continue };
                let t = &d.cpp;
                let _ = writeln!(
                    asserts,
                    "static_assert(sizeof({t}) == {} && alignof({t}) == {}, \"`{}` is laid out \
                     differently from how dz read it\");",
                    layout.size, layout.align, d.name
                );
                // Checked all the same: this header may lay it out differently.
                if elsewhere(i) {
                    continue;
                }
                for (k, m) in methods.iter().enumerate() {
                    let (mut text, mut symbols) = (String::new(), Vec::new());
                    for arity in least(&m.params)..=m.params.len() {
                        let sym = symbol(module, header, Target::Method(i, k), arity);
                        if let Some(w) = lib.callable(Target::Method(i, k), arity, &sym) {
                            text.push_str(&w);
                            symbols.push(sym);
                        }
                    }
                    if !symbols.is_empty() {
                        let name = format!("m{i}_{k}");
                        out.push(Unit { name, symbols, text });
                    }
                }
                let (mut text, mut symbols) = (String::new(), Vec::new());
                // A destructor or a default constructor that throws is a panic, as any
                // wrapped call's exception is (D-0149, T-0385): the drop's names the
                // destructor, and the default's the class, as a constructor's does.
                let dtor = dtor_name(t);
                let class = t.trim_start_matches("::");
                if layout.boxed {
                    let sym = drop_symbol(module, header, i);
                    let _ = writeln!(
                        text,
                        "extern \"C\" void {sym}(void* p) {{ dzw_guard(\"{dtor}\", nullptr, [p] {{ delete *static_cast<{t}**>(p); }}); }}"
                    );
                    symbols.push(sym);
                } else if layout.destructs {
                    let sym = drop_symbol(module, header, i);
                    let _ = writeln!(
                        text,
                        "extern \"C\" void {sym}(void* p) {{ dzw_guard(\"{dtor}\", nullptr, [p] {{ dzw_destroy(static_cast<{t}*>(p)); }}); }}"
                    );
                    symbols.push(sym);
                    if layout.default_ctor {
                        let sym = reset_symbol(module, header, i);
                        let _ = writeln!(
                            text,
                            "extern \"C\" void {sym}(void* p) {{ dzw_guard(\"{class}\", nullptr, [p] {{ ::new (p) {t}(); }}); }}"
                        );
                        symbols.push(sym);
                    }
                }
                // The value a declaration with no value holds, and a field or an element
                // built at its default: what the default constructor makes, over the zeroed
                // bytes, for a class C++ does not make by zeroing it (T-0368). A class kept
                // on the heap is made there. A unit of its own, so a default constructor
                // that does not compile costs only a program that builds one at its default.
                if layout.default_ctor && (layout.constructs || layout.boxed) {
                    let sym = default_symbol(module, header, i);
                    let make = if layout.boxed {
                        format!("*static_cast<{t}**>(p) = new {t}();")
                    } else {
                        format!("::new (p) {t}();")
                    };
                    let text = format!(
                        "extern \"C\" void {sym}(void* p, const void* where) {{ dzw_guard(\"{class}\", where, [p] {{ {make} }}); }}\n"
                    );
                    out.push(Unit { name: format!("d{i}"), symbols: vec![sym], text });
                }
                // A pointer to it as a pointer to each base: C++ moves it by where the base
                // is, which only C++ knows under multiple or `virtual` inheritance (T-0018).
                // The pointer is the object's, so for a class kept on the heap the C passes
                // what its box holds, and makes a box of the base where that is kept so too.
                for (b, base) in bases.iter().enumerate() {
                    let sym = up_symbol(module, header, i, b);
                    let _ = writeln!(
                        text,
                        "extern \"C\" void* {sym}(void* p) {{ return static_cast<{base}*>(static_cast<{t}*>(p)); }}"
                    );
                    symbols.push(sym);
                }
                if !symbols.is_empty() {
                    out.push(Unit { name: format!("c{i}"), symbols, text });
                }
            }
            _ => {}
        }
    }
    if !asserts.is_empty() {
        out.push(Unit { name: "layout".to_owned(), symbols: Vec::new(), text: asserts });
    }
    let shared = shared_names(header);
    for unit in &mut out {
        unit.text = apart(&unit.text, &shared);
    }
    Units { prelude: lib.prelude(), units: out }
}

/// Before the name of a function or a variable in a wrapper's text, for [`apart`] alone.
const VALUE: char = '\u{1}';

/// The types whose name a function or a variable of the same scope has too, each with the word
/// that says the type is meant, `struct` (T-1191).
fn shared_names(header: &Header) -> Vec<(&str, &'static str)> {
    let values: HashSet<&str> =
        header.decls.iter().filter(|d| !d.kind.is_type()).map(|d| d.cpp.as_str()).collect();
    let tagged = |d: &Decl| d.kind.tag().filter(|_| values.contains(d.cpp.as_str()));
    let decls = header.decls.iter();
    decls.filter_map(|d| Some((d.cpp.as_str(), tagged(d)?))).collect()
}

/// `text` with each type of `shared` written `struct ::q::info`, since to C++ the name alone is
/// the function's, and with [`VALUE`]'s marks gone. A member's, `::q::info::get`, is found in the
/// type as it is.
fn apart(text: &str, shared: &[(&str, &'static str)]) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut out = text.to_owned();
    for (cpp, tag) in shared {
        let mut done = String::with_capacity(out.len());
        let mut rest = out.as_str();
        while let Some(at) = rest.find(cpp) {
            let (before, after) = (&rest[..at], &rest[at + cpp.len()..]);
            done.push_str(before);
            let longer = after.starts_with(word)
                || after.starts_with("::")
                || before.ends_with(|c: char| word(c) || c == VALUE);
            if !longer {
                done.push_str(tag);
                done.push(' ');
            }
            done.push_str(cpp);
            rest = after;
        }
        done.push_str(rest);
        out = done;
    }
    out.replace(VALUE, "")
}

/// What a named type of the header is, to a wrapper.
enum Named<'h> {
    /// A class it defines, by its C++ spelling, and whether the C keeps it on the heap.
    Class(&'h str, bool),
    /// A struct it only declares, which goes only by pointer.
    Handle(&'h str),
    Enum(&'h str),
}

struct Lib<'h> {
    header: &'h Header,
}

impl<'h> Lib<'h> {
    fn prelude(&self) -> String {
        let mut s = String::from(
            "// Generated by the Dazzle compiler: C functions over a C++ library's headers, which\n\
             // the C output calls (T-0352). Do not edit.\n\
             #ifndef DZW_PRELUDE\n#define DZW_PRELUDE\n\
             #include <cstddef>\n#include <cstdint>\n#include <exception>\n#include <memory>\n\
             #include <new>\n#include <utility>\n",
        );
        for h in &self.header.requested {
            let _ = writeln!(s, "#include <{h}>");
        }
        s.push_str(
            "// The C runtime's panic for an exception that reached a wrapper (D-0149).\n\
             extern \"C\" [[noreturn]] void dz_panic_cpp(const char* function, const char* what, const void* where);\n\
             // The box of an object of a class kept on the heap that C++ hands out by reference\n\
             // or pointer, made once for its address and kept (T-0377).\n\
             extern \"C\" void* dz_cpp_anchor(void* obj);\n\
             // `f` run with an exception that leaves it a panic naming `function`: what a\n\
             // destructor or a default constructor run outside a wrapper's own `try` is\n\
             // put in, as a destructor is implicitly `noexcept` and would end the program.\n\
             template <class F> inline void dzw_guard(const char* function, const void* where, F f) {\n\
             #if defined(__cpp_exceptions) || defined(_CPPUNWIND)\n\
             \x20   try { f(); }\n\
             \x20   catch (const std::exception& e) { dz_panic_cpp(function, e.what(), where); }\n\
             \x20   catch (...) { dz_panic_cpp(function, nullptr, where); }\n\
             #else\n\
             \x20   (void)function; (void)where; f();\n\
             #endif\n\
             }\n\
             template <class T> inline void dzw_destroy(T* p) { p->~T(); }\n\
             // A class passed by value: the bytes the C moved there, destroyed once the call\n\
             // has moved them on. Its destructor is named for a panic (T-0385).\n\
             template <class T> struct dzw_sink { void* p; const char* dtor; const void* where; ~dzw_sink() { dzw_guard(dtor, where, [this] { dzw_destroy(static_cast<T*>(p)); }); } };\n\
             template <class T> struct dzw_box_sink { void* p; const char* dtor; const void* where; ~dzw_box_sink() { dzw_guard(dtor, where, [this] { delete *static_cast<T**>(p); }); } };\n\
             // A `str` or a slice, as the C passes one: a pointer and a length, which a\n\
             // `std::string_view` or a `std::span` parameter views without a copy (D-0147).\n\
             struct dzw_view { void* ptr; std::size_t len; };\n\
             #endif\n",
        );
        s
    }

    fn named(&self, cpp: &str) -> Option<Named<'h>> {
        let mut cpp = cpp;
        for _ in 0..8 {
            let d = self
                .header
                .decls
                .iter()
                .find(|d| d.cpp == cpp && !matches!(d.kind, DeclKind::Fn { .. }))?;
            match &d.kind {
                DeclKind::Struct { opaque: true, .. } => return Some(Named::Handle(&d.cpp)),
                DeclKind::Struct { .. } => {
                    let boxed = self.header.layouts.get(&d.cpp).is_some_and(|l| l.boxed);
                    return Some(Named::Class(&d.cpp, boxed));
                }
                DeclKind::Enum { .. } => return Some(Named::Enum(&d.cpp)),
                DeclKind::Alias { target } => cpp = target,
                _ => return None,
            }
        }
        None
    }

    fn class(&self, ty: &CType) -> Option<(&'h str, bool)> {
        match ty {
            CType::Named(n) => match self.named(n)? {
                Named::Class(cpp, boxed) => Some((cpp, boxed)),
                _ => None,
            },
            _ => None,
        }
    }

    /// `ty` as C++ spells it, for a cast: a fixed-width integer for an integer, whose
    /// pointers the header's own spelling replaces where the two differ (`Param::c_cast`).
    fn spell(&self, ty: &CType) -> Option<String> {
        Some(match ty {
            CType::Void => "void".into(),
            CType::Bool => "bool".into(),
            CType::Int(i) if matches!(i.bits, 8 | 16 | 32 | 64) => {
                format!("std::{}int{}_t", if i.signed { "" } else { "u" }, i.bits)
            }
            CType::Int(_) => return None,
            CType::Size { signed: true } => "std::ptrdiff_t".into(),
            CType::Size { signed: false } => "std::size_t".into(),
            CType::Float { bits: 32 } => "float".into(),
            CType::Float { bits: 64 } => "double".into(),
            CType::Float { .. } => "long double".into(),
            CType::CStr => "const char*".into(),
            CType::Ptr { pointee, .. } if matches!(**pointee, CType::Fn { .. }) => return None,
            CType::Ptr { pointee, .. } if self.class(pointee).is_some_and(|(_, boxed)| boxed) => {
                return None;
            }
            CType::Ptr { mutable, pointee } => {
                format!("{}{} *", self.spell(pointee)?, if *mutable { "" } else { " const" })
            }
            CType::Named(n) => match self.named(n)? {
                Named::Class(cpp, _) | Named::Handle(cpp) | Named::Enum(cpp) => cpp.to_owned(),
            },
            // A standard library instance, as C++ spells it in full (D-0150).
            CType::Instance { cpp, .. } => cpp.clone(),
            CType::Fn { params, ret } => {
                let ps: Option<Vec<String>> = params.iter().map(|p| self.spell(p)).collect();
                format!("{} (*)({})", self.spell(ret)?, ps?.join(", "))
            }
            CType::Ref { .. }
            | CType::Array { .. }
            | CType::Unsupported(_)
            | CType::StrView
            | CType::Span { .. }
            | CType::Std(_) => return None,
        })
    }

    /// Parameter `k`: how the wrapper declares it, the argument it passes, and a guard
    /// destroying what was moved in, once the call is done.
    fn param(&self, k: usize, p: &Param) -> Option<(String, String, Option<String>)> {
        let a = format!("a{k}");
        let void = format!("void* {a}");
        Some(match &p.ty {
            CType::Named(n) => match self.named(n)? {
                Named::Class(t, true) => (
                    void,
                    format!("std::move(**static_cast<{t}**>({a}))"),
                    Some(format!(
                        "    dzw_box_sink<{t}> g{k}{{{a}, \"{}\", dzw_where}};\n",
                        dtor_name(t)
                    )),
                ),
                Named::Class(t, false) => (
                    void,
                    format!("std::move(*static_cast<{t}*>({a}))"),
                    Some(format!(
                        "    dzw_sink<{t}> g{k}{{{a}, \"{}\", dzw_where}};\n",
                        dtor_name(t)
                    )),
                ),
                Named::Enum(t) => (format!("{t} {a}"), a, None),
                Named::Handle(_) => return None,
            },
            CType::Ref { referent, .. } => match self.class(referent) {
                Some((t, true)) => (void, format!("**static_cast<{t}**>({a})"), None),
                Some((t, false)) => (void, format!("*static_cast<{t}*>({a})"), None),
                None => match &p.c_cast {
                    // `long &` and `int (&)[4]`: through a pointer to it, in C++'s own words.
                    Some(c) if c.contains('&') => {
                        (void, format!("*({}){a}", c.replacen('&', "*", 1)), None)
                    }
                    Some(c) => (void, format!("({c}){a}"), None),
                    None => (void, format!("*static_cast<{}*>({a})", self.spell(referent)?), None),
                },
            },
            CType::Ptr { pointee, .. } => match (self.class(pointee), &p.c_cast) {
                (Some((t, true)), _) => (void, format!("*static_cast<{t}**>({a})"), None),
                (_, Some(c)) => (void, format!("({c}){a}"), None),
                _ => (void, format!("({}){a}", self.spell(&p.ty)?), None),
            },
            CType::Fn { .. } => (void, format!("({}){a}", self.spell(&p.ty)?), None),
            // A view of what the C passed, which C++ reads without a copy (D-0147).
            CType::StrView => (
                format!("dzw_view {a}"),
                format!("std::string_view(static_cast<const char*>({a}.ptr), {a}.len)"),
                None,
            ),
            CType::Span { mutable, elem } => {
                // A slice of a class kept on the heap holds pointers, not the classes.
                if self.class(elem).is_some_and(|(_, boxed)| boxed) {
                    return None;
                }
                let t = format!("{}{}", if *mutable { "" } else { "const " }, self.spell(elem)?);
                (
                    format!("dzw_view {a}"),
                    format!("std::span<{t}>(static_cast<{t}*>({a}.ptr), {a}.len)"),
                    None,
                )
            }
            CType::Array { .. }
            | CType::Void
            | CType::Unsupported(_)
            | CType::Std(_)
            | CType::Instance { .. } => return None,
            scalar => (format!("{} {a}", self.spell(scalar)?), a, None),
        })
    }

    /// The wrapper of `target` at `arity`, named `sym`, or `None` where a type in it does
    /// not cross (see the module's comment).
    fn callable(&self, target: Target, arity: usize, sym: &str) -> Option<String> {
        let (params, ret, printf, class, method): (&[Param], &CType, bool, _, _) = match target {
            Target::Fn(i) => match &self.header.decls.get(i)?.kind {
                DeclKind::Fn { params, ret, printf, .. } => (params, ret, *printf, None, None),
                _ => return None,
            },
            Target::Method(i, k) => {
                let d = self.header.decls.get(i)?;
                let m = methods(d).get(k)?;
                let boxed = self.header.layouts.get(&d.cpp).is_some_and(|l| l.boxed);
                (&m.params, &m.ret, false, Some((d.cpp.as_str(), boxed)), Some(m))
            }
        };
        let params = params.get(..arity)?;
        let mut decls: Vec<String> = Vec::new();
        let mut guards = String::new();
        let mut args: Vec<String> = Vec::new();
        let ctor = method.is_some_and(|m| m.is_ctor);
        let made = if ctor { class } else { self.class(ret) };
        if made.is_some() {
            decls.push("void* dzw_out".into());
        }
        if method.is_some_and(|m| m.receiver.is_some()) {
            decls.push("void* dzw_self".into());
        }
        for (k, p) in params.iter().enumerate() {
            let (decl, arg, guard) = self.param(k, p)?;
            decls.push(decl);
            args.push(arg);
            guards.extend(guard);
        }
        // `printf`'s kind: the text is printed, never read as a format (spec §15.2, T-0008).
        if printf {
            let text = args.pop()?;
            args.push("\"%s\"".into());
            args.push(text);
        }
        let args = args.join(", ");
        let call = match (target, method, class) {
            (Target::Fn(i), ..) => format!("{VALUE}{}({args})", self.header.decls[i].cpp),
            // A `static` member function, called through its class with no object.
            (_, Some(m), Some((t, _))) if !m.is_ctor && m.receiver.is_none() => {
                format!("{t}::{}({args})", m.cpp_name.as_deref().unwrap_or(&m.name))
            }
            (_, Some(m), Some((t, boxed))) if !m.is_ctor => {
                // A `const` method's object is `const`, so that where the class has
                // `face()` and `face() const` C++ calls the one the checker chose
                // (spec §15.3).
                let c = if m.receiver == Some(Receiver::Ref) { "const " } else { "" };
                let object = if boxed {
                    format!("static_cast<{c}{t}*>(*static_cast<{t}**>(dzw_self))")
                } else {
                    format!("static_cast<{c}{t}*>(dzw_self)")
                };
                match m.op {
                    // Written as C++ writes the operator, so a free one and a member one
                    // are called alike (T-0358).
                    Some(op) => op.cpp(&format!("*{object}"), &args),
                    None => {
                        format!("{object}->{}({args})", m.cpp_name.as_deref().unwrap_or(&m.name))
                    }
                }
            }
            (_, Some(_), Some((t, _))) => format!("{t}({args})"),
            _ => return None,
        };
        // A constructor's call is the class's own, `T(args)`; anything else's result is
        // moved into one.
        let (ret_c, body) = match (made, ret) {
            (Some((t, boxed)), _) => {
                let made = if ctor { call } else { format!("{t}({call})") };
                let body = if boxed {
                    format!("*static_cast<{t}**>(dzw_out) = new {made};")
                } else {
                    format!("::new (dzw_out) {made};")
                };
                ("void".to_owned(), body)
            }
            (None, CType::Void) => ("void".to_owned(), format!("{call};")),
            // An object of a class kept on the heap is reached through a box, which the
            // runtime keeps for it (T-0377).
            (None, CType::Ref { referent, .. }) => {
                let at = format!("(void*)std::addressof({call})");
                if self.class(referent).is_some_and(|(_, boxed)| boxed) {
                    ("void*".to_owned(), format!("return dz_cpp_anchor({at});"))
                } else {
                    ("void*".to_owned(), format!("return {at};"))
                }
            }
            (None, CType::Ptr { pointee, .. }) => {
                if self.class(pointee).is_some_and(|(_, boxed)| boxed) {
                    ("void*".to_owned(), format!("return dz_cpp_anchor((void*)({call}));"))
                } else {
                    ("void*".to_owned(), format!("return (void*)({call});"))
                }
            }
            (None, CType::Fn { .. }) => ("void*".to_owned(), format!("return (void*)({call});")),
            (None, CType::Named(n)) => match self.named(n)? {
                Named::Enum(t) => (t.to_owned(), format!("return {call};")),
                _ => return None,
            },
            (
                None,
                CType::Array { .. }
                | CType::Unsupported(_)
                | CType::StrView
                | CType::Span { .. }
                | CType::Std(_)
                | CType::Instance { .. },
            ) => return None,
            (None, scalar) => (self.spell(scalar)?, format!("return {call};")),
        };
        // What the panic names: the C++ function, as the header spells it.
        let what = match (target, method, class) {
            (Target::Fn(i), ..) => self.header.decls[i].cpp.trim_start_matches("::").to_owned(),
            (_, Some(m), Some((t, _))) if m.is_ctor => t.trim_start_matches("::").to_owned(),
            (_, Some(m), Some((t, _))) => {
                let t = t.trim_start_matches("::");
                format!("{t}::{}", m.cpp_name.as_deref().unwrap_or(&m.name))
            }
            _ => return None,
        };
        // An exception that reaches the wrapper is a panic at the Dazzle call, which C++
        // would otherwise end with `std::terminate` at the `extern "C"` boundary (D-0149).
        // A library built without exceptions has no `try` to write.
        decls.push("const void* dzw_where".into());
        let decls = decls.join(", ");
        Some(format!(
            "extern \"C\" {ret_c} {sym}({decls}) {{\n{guards}\
             #if defined(__cpp_exceptions) || defined(_CPPUNWIND)\n\
             \x20   try {{\n\
             \x20       {body}\n\
             \x20   }} catch (const std::exception& e) {{\n\
             \x20       dz_panic_cpp(\"{what}\", e.what(), dzw_where);\n\
             \x20   }} catch (...) {{\n\
             \x20       dz_panic_cpp(\"{what}\", nullptr, dzw_where);\n\
             \x20   }}\n\
             #else\n\
             \x20   {body}\n\
             #endif\n\
             }}\n"
        ))
    }
}

impl Gen<'_> {
    /// `sym`'s module and declaration, where it is declared by a C++ header the C output
    /// reaches through wrappers (T-0352).
    pub(crate) fn wrapped(&self, sym: SymbolId) -> Option<(ModuleId, usize)> {
        self.wrapped.get(&sym).copied()
    }

    fn wrapped_decl(&self, sym: SymbolId) -> Option<(&str, &Header, usize)> {
        let (m, i) = self.wrapped(sym)?;
        let module = self.ws.module(m);
        Some((module.name.as_str(), &module.foreign.as_ref()?.header, i))
    }

    /// The C++ class `sym` is, if it is one: its layout, `None` for a class only declared.
    pub(crate) fn wrapped_class(&self, sym: SymbolId) -> Option<Option<&Layout>> {
        let (_, header, i) = self.wrapped_decl(sym)?;
        let d = &header.decls[i];
        match &d.kind {
            DeclKind::Struct { opaque: true, .. } => Some(None),
            DeclKind::Struct { .. } => Some(header.layouts.get(&d.cpp)),
            _ => None,
        }
    }

    /// Whether a `ty` crosses into a wrapper by pointer: a C++ class by value.
    pub(crate) fn is_class_value(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named { sym, .. } if matches!(self.wrapped_class(*sym), Some(Some(_))))
    }

    /// The name C uses for a C++ class: its module and its C++ path, unlike its Dazzle name,
    /// which two namespaces may both use.
    pub(crate) fn wrapped_mangle(&self, sym: SymbolId) -> Option<String> {
        let (m, i) = self.wrapped(sym)?;
        let d = &self.ws.module(m).foreign.as_ref()?.header.decls[i];
        let path = d.cpp.trim_start_matches("::");
        Some(format!("cpp__{}_{}", self.module_c(m), names::type_part(path)))
    }

    /// A C++ class as C holds it (see the module's comment): a struct of its size and
    /// alignment with its public fields at their offsets, or the pointer to it on the heap.
    /// `false` where `sym` is none.
    pub(crate) fn define_mirror(
        &mut self,
        sym: SymbolId,
        args: &[Ty],
        name: &str,
        def: &mut String,
    ) -> bool {
        let Some(class) = self.wrapped_class(sym) else { return false };
        let Some(layout) = class.cloned() else {
            // Only declared: C points at one and never holds it.
            return true;
        };
        if layout.boxed {
            let _ = writeln!(def, "struct {name} {{ void* dzw_obj; }};");
            return true;
        }
        let fields = match self.table.get(sym) {
            Some(ItemSig::Struct(s)) => {
                let tys = self.table.field_types(sym, args, &s.fields);
                s.fields.iter().map(|f| f.header_name().to_owned()).zip(tys).collect::<Vec<_>>()
            }
            _ => Vec::new(),
        };
        let names: Vec<String> = fields.iter().map(|(f, _)| f.clone()).collect();
        let lines = arrange(&layout, &names);
        let ctys: Vec<String> = fields.iter().map(|(_, t)| self.c_ty(t)).collect();
        // `_Alignas` goes on the first member, and a bit-field cannot take it: a mirror that
        // starts with one puts its body in a union with a member that can.
        // A packed class is packed to one byte (the importer leaves out any other packing),
        // which `#pragma pack` says to GCC, Clang, MSVC and TCC alike; its alignment is a
        // byte's, which needs no `_Alignas` (T-0383).
        let wrap_body =
            !layout.packed && matches!(lines.first(), Some(Line::Bits(..) | Line::Fill(..)));
        let align = format!("_Alignas({}) ", layout.align);
        let align = if wrap_body || layout.packed { "" } else { align.as_str() };
        let field = |i: usize| format!("{} {}", ctys[i], names::foreign_field(&names[i]));
        let mut body = String::new();
        for (n, line) in lines.iter().enumerate() {
            let first = if n == 0 { align } else { "" };
            let _ = match line {
                Line::Pad(bytes) => writeln!(body, "    {first}unsigned char dzw_pad{n}[{bytes}];"),
                Line::Fields(members) if members.len() == 1 => {
                    writeln!(body, "    {first}{};", field(members[0]))
                }
                Line::Fields(members) => {
                    let inner: Vec<String> = members
                        .iter()
                        .enumerate()
                        .map(|(k, i)| format!("{}{};", if k == 0 { first } else { "" }, field(*i)))
                        .collect();
                    writeln!(body, "    union {{ {} }};", inner.join(" "))
                }
                Line::Bits(i, width) => writeln!(body, "    {} : {width};", field(*i)),
                // C's `bool` is one bit wide, so a `bool`'s padding is a byte's.
                Line::Fill(i, bits) => {
                    let t = if ctys[*i] == "bool" { "unsigned char" } else { ctys[*i].as_str() };
                    writeln!(body, "    {t} : {bits};")
                }
            };
        }
        if body.is_empty() {
            let _ = writeln!(body, "    {align}unsigned char dzw_bytes[{}];", layout.size.max(1));
        }
        if wrap_body {
            let _ = writeln!(
                def,
                "struct {name} {{\n    union {{\n        _Alignas({}) unsigned char dzw_align;\n        struct {{\n{body}        }};\n    }};\n}};",
                layout.align
            );
        } else if layout.packed {
            let _ = writeln!(
                def,
                "#pragma pack(push, 1)\nstruct {name} {{\n{body}}};\n#pragma pack(pop)"
            );
        } else {
            let _ = writeln!(def, "struct {name} {{\n{body}}};");
        }
        let _ = writeln!(
            def,
            "_Static_assert(sizeof(struct {name}) == {}, \"the C++ class's size\");",
            layout.size
        );
        true
    }

    /// Whether the mirror of the C++ class `sym` has its field `index`: one that starts
    /// inside another field has no place in a C struct, and reading it is refused rather
    /// than written as C that names what is not there.
    pub(crate) fn mirror_has(&self, sym: SymbolId, index: usize) -> bool {
        let Some(Some(layout)) = self.wrapped_class(sym) else { return true };
        if layout.boxed {
            return true;
        }
        let Some(s) = self.table.struct_sig(sym) else { return true };
        let names: Vec<String> = s.fields.iter().map(|f| f.header_name().to_owned()).collect();
        arrange(layout, &names).iter().any(|line| match line {
            Line::Fields(members) => members.contains(&index),
            Line::Bits(i, _) => *i == index,
            Line::Pad(_) | Line::Fill(..) => false,
        })
    }

    /// For a C++ class kept on the heap, where its field `index` is in the object: its byte,
    /// or `None` for a bit-field, which no byte holds. `None` for any other type.
    pub(crate) fn boxed_field(&self, sym: SymbolId, index: usize) -> Option<Option<u64>> {
        let Some(Some(layout)) = self.wrapped_class(sym) else { return None };
        if !layout.boxed {
            return None;
        }
        let name = &self.table.struct_sig(sym)?.fields.get(index)?.name;
        let place = layout.fields.iter().find(|x| &x.name == name);
        Some(place.filter(|p| p.bits == 0 && p.offset_bits % 8 == 0).map(|p| p.offset_bits / 8))
    }

    /// A pointer to imported global variable `sym`, as C text (T-0364): the address C++
    /// gives through its wrapper, or a C header's variable by its own name.
    pub(crate) fn foreign_static(&mut self, sym: SymbolId) -> Option<Expr> {
        if let Some((module, header, i)) = self.wrapped_decl(sym) {
            let name = static_symbol(module, header, i);
            self.declare_wrapper(&name, "void*", &[]);
            return Some(Expr::call(name, vec![]));
        }
        let path = self.res.cpp_path(sym)?;
        // `DZ_VAR`: it may be in a DLL (`dz`'s `dlls.rs`).
        Some(Expr::constant(format!("&DZ_VAR({})", path.trim_start_matches("::"))))
    }

    /// The wrapper that turns a pointer to C++ class `derived` into one to its base `base`
    /// (T-0018), or `None` where there is none: a class the C keeps on the heap, whose C
    /// value is the box and not the object.
    ///
    /// The wrapper takes and gives the objects' own pointers: a class kept on the heap is
    /// reached through its box first, and a base kept so is boxed after ([`Gen::is_boxed`]).
    pub(crate) fn upcast(&mut self, derived: SymbolId, base: SymbolId) -> Option<String> {
        let (_, base_header, j) = self.wrapped_decl(base)?;
        let base_cpp = base_header.decls[j].cpp.clone();
        let (module, header, i) = self.wrapped_decl(derived)?;
        let d = &header.decls[i];
        let DeclKind::Struct { bases, .. } = &d.kind else { return None };
        let b = bases.iter().position(|x| *x == base_cpp)?;
        let name = up_symbol(module, header, i, b);
        self.declare_wrapper(&name, "void*", &["void*".to_owned()]);
        Some(name)
    }

    /// Whether imported class `sym` is kept on the heap, its C value a box holding the
    /// object's pointer (`Layout::boxed`).
    pub(crate) fn is_boxed(&self, sym: SymbolId) -> bool {
        matches!(self.wrapped_class(sym), Some(Some(layout)) if layout.boxed)
    }

    /// Declares a wrapper the C calls, `ret name(params)`.
    pub(crate) fn declare_wrapper(&mut self, name: &str, ret: &str, params: &[String]) {
        if self.helpers.insert(name.to_owned()) {
            let ps = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
            let _ = writeln!(self.helper_protos, "{ret} {name}({ps});");
        }
    }

    /// The wrapper of `target` of `sym`'s header at `arity`, if one was written.
    pub(crate) fn wrapper_of(&self, sym: SymbolId, target: Target, arity: usize) -> Option<String> {
        let (module, header, _) = self.wrapped_decl(sym)?;
        wrapper(module, header, target, arity)
    }

    /// The method `name`'s `nth` overload of class `sym`, or its `nth` constructor, as its
    /// index in the class's declaration.
    pub(crate) fn wrapped_method(
        &self,
        sym: SymbolId,
        name: Option<&str>,
        nth: usize,
    ) -> Option<Target> {
        let (_, header, i) = self.wrapped_decl(sym)?;
        let k = methods(&header.decls[i])
            .iter()
            .enumerate()
            .filter(|(_, m)| match name {
                Some(n) => !m.is_ctor && m.name == n,
                None => m.is_ctor,
            })
            .nth(nth)?
            .0;
        Some(Target::Method(i, k))
    }

    /// The wrapper that destroys a C++ class `sym`, declared, where C++ runs code when one dies.
    pub(crate) fn wrapper_drop(&mut self, sym: SymbolId) -> Option<String> {
        let layout = self.wrapped_class(sym)??;
        if !layout.destructs && !layout.boxed {
            return None;
        }
        let (module, header, i) = self.wrapped_decl(sym)?;
        let name = drop_symbol(module, header, i);
        self.declare_wrapper(&name, "void", &["void*".to_owned()]);
        Some(name)
    }

    /// The reset of a moved-from C++ class `sym` (spec §6.4): its default constructor, run
    /// over it, where it destroys itself and has one. `None` leaves it zero.
    pub(crate) fn wrapper_reset(&mut self, sym: SymbolId) -> Option<String> {
        let layout = self.wrapped_class(sym)??;
        if layout.boxed || !layout.destructs || !layout.default_ctor {
            return None;
        }
        let (module, header, i) = self.wrapped_decl(sym)?;
        let name = reset_symbol(module, header, i);
        self.declare_wrapper(&name, "void", &["void*".to_owned()]);
        Some(name)
    }

    /// The wrapper that makes C++ class `sym` at its default over zeroed bytes, `void
    /// f(void* p, const void* where)`, where C++ does not make it by zeroing it and it has a
    /// default constructor (T-0368). `None` leaves it zero, as a C header's struct is.
    pub(crate) fn wrapper_default(&mut self, sym: SymbolId) -> Option<String> {
        let layout = self.wrapped_class(sym)??;
        if !layout.default_ctor || !(layout.constructs || layout.boxed) {
            return None;
        }
        let (module, header, i) = self.wrapped_decl(sym)?;
        let name = default_symbol(module, header, i);
        self.declare_wrapper(&name, "void", &["void*".to_owned(), "const void*".to_owned()]);
        Some(name)
    }

    /// A C++ header's constant, as its value: C has no header to name it from.
    pub(crate) fn wrapped_const(&self, sym: SymbolId) -> Option<String> {
        let (_, header, i) = self.wrapped_decl(sym)?;
        match &header.decls[i].kind {
            DeclKind::Const { value, .. } => value.c_literal(),
            _ => None,
        }
    }
}

/// Each symbol a wrapped header declares, by its module and index there: what
/// [`Gen::wrapped`] answers from.
pub(crate) fn wrapped_symbols(
    ws: &dz_project::Workspace,
    res: &dz_resolve::Resolution,
) -> HashMap<SymbolId, DeclId> {
    let elsewhere = same_elsewhere(ws);
    let mut out = HashMap::new();
    for (&(m, i), &sym) in &res.foreign_decl {
        let cpp = ws.module(m).foreign.as_ref().is_some_and(|f| f.header.cpp);
        // A type two imports declare is the one that defines it, which is the symbol's own.
        if cpp && res.symbol(sym).module == m {
            out.insert(sym, elsewhere.get(&(m, i)).copied().unwrap_or((m, i)));
        }
    }
    out
}

/// The tags the C output names of a C++ header's handles, which no C header declares for
/// it: `struct ImDrawListSharedData;`.
pub fn handle_tags(header: &Header) -> Vec<String> {
    header
        .decls
        .iter()
        .filter_map(|d| match &d.kind {
            DeclKind::Struct { opaque: true, is_union, .. }
                if d.scope.is_empty() && !d.cpp.contains('<') =>
            {
                let tag = d.cpp.trim_start_matches("::");
                Some(format!("{} {tag};", if *is_union { "union" } else { "struct" }))
            }
            _ => None,
        })
        .collect()
}

/// A line of a C++ class's mirror, its fields by their index among the class's.
enum Line {
    /// Bytes no field Dazzle names uses.
    Pad(u64),
    /// Plain fields at one byte: one, or the members of an anonymous union.
    Fields(Vec<usize>),
    /// A bit-field and its width.
    Bits(usize, u32),
    /// Bits of a storage unit no field Dazzle names uses, as an unnamed bit-field of the
    /// type of the field given, which keeps them in that field's storage unit.
    Fill(usize, u64),
}

/// The lines of a C struct of `layout` holding `names`, the fields Dazzle sees: each at
/// the byte C++ put it, in order. A bit-field is written as the same declaration was: C
/// and C++ lay out bit-fields by one ABI's rules, so the same type and width at the same
/// bit of a storage unit of that type is the same bits. Gaps inside a storage unit are
/// unnamed bit-fields, so the next one is in the same unit under every ABI's rules; one
/// that ends before something starting past the unit is filled to its end, which every ABI
/// also does. A field that starts inside another has no line.
fn arrange(layout: &Layout, names: &[String]) -> Vec<Line> {
    enum Item {
        /// Plain fields at a byte, the largest one's size.
        Plain(u64, u64, Vec<usize>),
        /// A bit-field: its first bit, its type's size, its width.
        Bit(u64, u64, u32, usize),
    }
    let mut items: Vec<Item> = Vec::new();
    for (i, f) in names.iter().enumerate() {
        let Some(place) = layout.fields.iter().find(|x| &x.name == f) else { continue };
        if place.size == 0 {
            continue;
        }
        if place.bits > 0 {
            items.push(Item::Bit(place.offset_bits, place.size, place.bits, i));
            continue;
        }
        if place.offset_bits % 8 != 0 {
            continue;
        }
        let off = place.offset_bits / 8;
        match items.iter_mut().find(|x| matches!(x, Item::Plain(o, ..) if *o == off)) {
            Some(Item::Plain(_, size, members)) => {
                *size = (*size).max(place.size);
                members.push(i);
            }
            _ => items.push(Item::Plain(off, place.size, vec![i])),
        }
    }
    items.sort_by_key(|x| match x {
        Item::Plain(off, ..) => *off * 8,
        Item::Bit(bit, ..) => *bit,
    });
    let mut lines = Vec::new();
    // The next free bit, and the last bit-field's index and the end of its storage unit.
    let mut pos = 0u64;
    let mut unit: Option<(usize, u64)> = None;
    // Fills the storage unit of the last bit-field when what comes next starts past it.
    let close =
        |lines: &mut Vec<Line>, pos: &mut u64, unit: &mut Option<(usize, u64)>, next: u64| {
            if let Some((j, end)) = *unit {
                if next >= end {
                    if *pos < end {
                        lines.push(Line::Fill(j, end - *pos));
                        *pos = end;
                    }
                    *unit = None;
                }
            }
        };
    for item in items {
        match item {
            Item::Plain(off, size, members) => {
                close(&mut lines, &mut pos, &mut unit, off * 8);
                let byte = pos.div_ceil(8);
                if off < byte {
                    continue;
                }
                if off > byte {
                    lines.push(Line::Pad(off - byte));
                }
                lines.push(Line::Fields(members));
                pos = (off + size) * 8;
                unit = None;
            }
            Item::Bit(bit, size, width, i) => {
                if bit < pos {
                    continue;
                }
                close(&mut lines, &mut pos, &mut unit, bit);
                let start = bit / (size * 8) * (size * 8);
                // A storage unit of its own, past what is written: whole bytes up to it.
                let byte = pos.div_ceil(8) * 8;
                if start > byte {
                    lines.push(Line::Pad((start - byte) / 8));
                    pos = start;
                }
                if pos < start {
                    // Between `pos` and a byte boundary at `start`: the rest of a byte.
                    lines.push(Line::Fill(i, start - pos));
                    pos = start;
                }
                if bit > pos {
                    lines.push(Line::Fill(i, bit - pos));
                }
                lines.push(Line::Bits(i, width));
                pos = bit + u64::from(width);
                unit = Some((i, start + size * 8));
            }
        }
    }
    close(&mut lines, &mut pos, &mut unit, layout.size * 8);
    let byte = pos.div_ceil(8);
    if !lines.is_empty() && byte < layout.size {
        lines.push(Line::Pad(layout.size - byte));
    }
    lines
}
