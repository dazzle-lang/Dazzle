//! Name resolution and visibility (spec §3, §4).
//!
//! What this phase decides:
//!
//! * which declaration every `::` path refers to,
//! * whether that declaration is visible from where it is named,
//! * that no module declares the same name twice,
//! * that every local binding exists before it is used.
//!
//! What it deliberately does **not** do: resolve `.field` and `.method()`. Those need the
//! type of the receiver, which is M3's job. `::` is the compile-time operator and `.` is
//! the runtime one (spec §3.3), and that split falls out exactly along the M2/M3 line.

use std::collections::{HashMap, HashSet};

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::{Foreign, ModuleId, Workspace};
use dz_span::{FileId, Span};

mod methods;
mod walk;

pub use methods::join_methods;

/// A parsed source file belonging to some module.
pub struct ParsedFile {
    pub file: FileId,
    /// Shared, since a tree holds byte offsets and no file ids: `std`'s are parsed once per
    /// process and an unchanged file's once per editing session, and each analysis that
    /// reads them shares them rather than copying them. A phase that rewrites a file
    /// (`#if`, macros, `impl` blocks) copies it first, if anything else holds it
    /// (`Arc::make_mut`), and only when it has something to rewrite (T-0023, T-0025).
    pub ast: std::sync::Arc<SourceFileAst>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug)]
pub struct SymbolId(pub u32);

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum SymbolKind {
    Struct,
    Union,
    Enum,
    Trait,
    Fn,
    Const,
    /// A `static`: one variable for the program, or per thread (spec §7.7).
    Static,
    Macro,
    /// A C++ namespace, which holds the declarations written inside it: Dazzle reaches
    /// them through it, `eng::ui::draw` (spec §15.2). A submodule of `std` is one too, `io`
    /// of `io::read_line` (spec §14.4).
    Namespace,
    /// A header's name for a function type, `c::AddProc` (spec §15.2; T-0094).
    TypeAlias,
}

impl SymbolKind {
    pub fn describe(&self) -> &'static str {
        match self {
            SymbolKind::Struct => "struct",
            SymbolKind::Union => "union",
            SymbolKind::Enum => "enum",
            SymbolKind::Trait => "trait",
            SymbolKind::Fn => "function",
            SymbolKind::Const => "constant",
            SymbolKind::Static => "static",
            SymbolKind::Macro => "macro",
            SymbolKind::Namespace => "namespace",
            SymbolKind::TypeAlias => "type",
        }
    }

    /// [`SymbolKind::describe`] with its article, for a message that reads as English.
    /// `enum` is the only one said with a vowel first; `union` is written with one.
    pub fn describe_a(&self) -> String {
        let word = self.describe();
        let article = if *self == SymbolKind::Enum { "an" } else { "a" };
        format!("{article} {word}")
    }

    /// Whether it names a value: a function, a static or a constant.
    pub fn is_value(&self) -> bool {
        matches!(self, SymbolKind::Fn | SymbolKind::Static | SymbolKind::Const)
    }

    /// Can this be named on the left of `::`?
    pub fn has_members(&self) -> bool {
        matches!(
            self,
            SymbolKind::Struct
                | SymbolKind::Union
                | SymbolKind::Enum
                | SymbolKind::Trait
                | SymbolKind::Namespace
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum MemberSort {
    Field,
    Method,
    Ctor,
    Variant,
    AssocType,
    /// `const Global` inside a type (spec §7.3).
    Const,
}

impl MemberSort {
    fn describe(&self) -> &'static str {
        match self {
            MemberSort::Field => "field",
            MemberSort::Method => "method",
            MemberSort::Ctor => "constructor",
            MemberSort::Variant => "variant",
            MemberSort::AssocType => "associated type",
            MemberSort::Const => "constant",
        }
    }
}

#[derive(Clone, Debug)]
pub struct MemberSymbol {
    pub name: String,
    pub sort: MemberSort,
    pub vis: Vis,
    pub span: Span,
    /// A method with a receiver, which a bare call in another method means on `self`
    /// (T-0305): kept here so a method in an `impl World { … }` block knows its struct's.
    pub takes_self: bool,
}

#[derive(Clone, Debug)]
pub struct Symbol {
    pub name: String,
    pub kind: SymbolKind,
    pub vis: Vis,
    pub module: ModuleId,
    pub file: FileId,
    /// Span of the declared name, which is what diagnostics point at.
    pub span: Span,
    pub members: Vec<MemberSymbol>,
    /// `struct Button : UiElement` — filled in between the two passes, because the base is
    /// a path and paths are not resolvable until every declaration exists. The resolver
    /// needs it so a derived type's methods see the base's fields unqualified, and the
    /// editor needs it for the same reason (spec §7.3, 18.32).
    pub base: Option<SymbolId>,
    /// Its last type parameter is a pack, `struct Query<..C>` (spec §8.7): its last type
    /// argument is then the tuple of the pack's types, which is printed as they were
    /// written, `Query<i32, f64>`.
    pub packed: bool,
}

/// Whether a declaration's own name (a [`Symbol`]'s, never a path) is one lifted out of a
/// function body: `main::Parsed`, which no program can write as one name (D-0172).
pub fn is_lifted(name: &str) -> bool {
    name.contains("::")
}

/// A declaration's own name as the program wrote it: `Parsed` for a lifted `main::Parsed`,
/// any other name itself. Given a symbol's name, not a qualified path, which it would cut.
pub fn shown(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

impl Symbol {
    /// The member `Type::name` names: any but a field, which only a value has.
    pub fn path_member(&self, name: &str) -> Option<&MemberSymbol> {
        self.members.iter().find(|m| m.name == name && m.sort != MemberSort::Field)
    }

    pub fn member(&self, name: &str) -> Option<&MemberSymbol> {
        self.members.iter().find(|m| m.name == name)
    }
}

impl Resolution {
    /// A struct's own members and every base's, nearest declaration last so a walk that
    /// takes the first match gets the most-derived one. Cycle-safe: a chain that comes
    /// back round stops, and `dz_check` is what reports it (spec §7.3).
    pub fn members_with_bases(&self, sym: SymbolId) -> Vec<&MemberSymbol> {
        let mut chain = Vec::new();
        let mut at = Some(sym);
        while let Some(s) = at {
            if chain.contains(&s) {
                break;
            }
            chain.push(s);
            at = self.symbol(s).base;
        }
        // Bases first, so a derived declaration of the same name comes later and wins.
        chain.iter().rev().flat_map(|s| self.symbol(*s).members.iter()).collect()
    }
}

/// Everything declared at module scope, for one module.
#[derive(Default, Debug)]
pub struct ModuleScope {
    pub items: HashMap<String, SymbolId>,
}

/// What one file's `import` lines brought into scope.
///
/// Recorded so the type checker resolves a leading path segment exactly the way name
/// resolution did, instead of reimplementing the rules and drifting from them.
#[derive(Default, Debug, Clone)]
pub struct FileImports {
    /// `import engine::render as gfx` → "gfx".
    pub module_aliases: HashMap<String, ModuleId>,
    /// `import math::{ pow }` → "pow".
    pub unqualified: HashMap<String, SymbolId>,
}

/// What a module's `dazzle.toml` lets every one of its files name (spec §3.2).
#[derive(Default, Debug)]
pub struct ModuleNames {
    /// Each nameable dependency by its key: `path`, `cpp` and `via` ones, and `std` when
    /// listed.
    pub deps: HashMap<String, ModuleId>,
    /// The dependencies with `open = true`, whose exports are also written bare.
    pub opened: Vec<ModuleId>,
    /// `[names]`: a bare name, and the declaration it was chosen to mean.
    pub picks: HashMap<String, SymbolId>,
    /// The dependencies with `pub = true`: what a dependent reaches as `key::name`.
    pub public: HashMap<String, ModuleId>,
    /// `export = ["Color"]` on a dependency: its declarations this module exports, which a
    /// dependent reaches under this module's name as if it were declared here (D-0174). An
    /// export by path, `"JPH::EMotionType"`, puts a namespace of this module's own here,
    /// `JPH`, which holds only what was exported through it.
    pub exported: HashMap<String, SymbolId>,
    /// Each export by path, `"JPH::EMotionType"`, and the declaration it names.
    pub exported_paths: HashMap<String, SymbolId>,
    /// Where the module is for an older Dazzle, what `std` had then (spec §3.1).
    pub older_std: Option<&'static dz_project::compat::StdNames>,
}

impl ModuleNames {
    /// Whether this module exports `sym`, by name or by path (D-0174).
    pub fn exports(&self, sym: SymbolId) -> bool {
        self.exported.values().chain(self.exported_paths.values()).any(|s| *s == sym)
    }
}

/// What a bare name finds among a file's opened modules.
pub enum Opened {
    None,
    One(SymbolId),
    /// Two or more different declarations: the name has to be written with its module.
    Ambiguous(Vec<SymbolId>),
}

/// Where an imported header's left-out declaration would have been found (T-0015).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum LeftOutIn {
    /// At the header's own scope: `lib::greet`.
    Module(ModuleId),
    /// In a C++ namespace: `lib::pr::ramp`.
    Namespace(SymbolId),
    /// A member of a class, by the class's C++ path, which every import of it shares:
    /// `Buffer::live`, `named.numbers`.
    Class(String),
}

pub struct Resolution {
    pub symbols: Vec<Symbol>,
    pub scopes: HashMap<ModuleId, ModuleScope>,
    pub imports: HashMap<FileId, FileImports>,
    pub names: HashMap<ModuleId, ModuleNames>,
    /// Each dependency key some part of its module went through — a path, an import, an
    /// opened name, `[names]`, a `via` — so one nothing uses can be reported (spec §3.2).
    pub used_deps: HashSet<(ModuleId, String)>,
    /// Which module each source file belongs to. Needed to answer "how would this type be
    /// written *here*", which is what an editor has to show: an imported header's type is
    /// `rl::Vector2` in the file that imported it and has no other spelling (§3.3).
    pub file_module: HashMap<FileId, ModuleId>,
    /// What each C++ namespace symbol holds, by name — `eng::ui::draw` walks one link of
    /// this per segment (spec §15.2) — and each submodule of `std` (spec §14.4).
    pub inner: HashMap<(SymbolId, String), SymbolId>,
    /// The submodule of `std` each of its files declares into, for a file of one (spec §14.4).
    pub submodules: HashMap<FileId, SymbolId>,
    /// Every imported declaration by the C++ path it was imported under, so a type named
    /// in a signature — `::JPH::Body` — finds the symbol it belongs to wherever the
    /// namespaces put it (spec §15.2).
    pub foreign_cpp: HashMap<(ModuleId, String), SymbolId>,
    /// The same in reverse: what the generated C++ writes for an imported symbol.
    pub foreign_path: HashMap<SymbolId, String>,
    /// The symbol each of an imported header's declarations became, by its index in
    /// `Header::decls`. A type another import also declares is that import's symbol, when
    /// it is the canonical one (see [`unify_foreign_types`]); an alias has no entry.
    pub foreign_decl: HashMap<(ModuleId, usize), SymbolId>,
    /// The functions under `#[review("…")]`, with what is to be decided (D-0173).
    pub reviews: HashMap<SymbolId, String>,
    /// An imported C++ overload set: the symbol its name resolves to, and every overload
    /// in the header's order, that one first. A call chooses among them (spec §15.3).
    pub overloads: HashMap<SymbolId, Vec<SymbolId>>,
    /// The function, global or constant of a header whose name is a type's too, `stat` beside
    /// `struct stat`, by that type: the name is the type's (spec §15.2, T-1191).
    pub behind_type: HashMap<SymbolId, SymbolId>,
    /// What an imported header left out, by where a program would look for it and its
    /// name, with the reason: a lookup that fails there says why rather than only that the
    /// name does not exist (T-0015). With the help, where there is one: for a standard
    /// library type, the shim to write (D-0147).
    pub left_out: HashMap<(LeftOutIn, String), (String, Option<String>)>,
    /// The prelude (spec §3.2, §18.23), so an unqualified lookup can fall back to it.
    pub prelude: ModuleId,
    /// Each `DZ0313` warning in [`Self::diagnostics`], with the module it is about and the
    /// module its key names. Resolution sees only `::`; a dependency used solely through a
    /// `.method()` is found by the checker, and the driver withdraws the warning then (T-0026).
    pub unused_deps: Vec<UnusedDep>,
    /// The symbols whose name another declaration of their module took again (DZ0302). Which of
    /// the two a use means is not known, so nothing more is said of one (T-1102).
    pub redefined: HashSet<SymbolId>,
    /// What is still to be said of the module being walked: empty between modules.
    leaks: Vec<walk::Leak>,
    pub diagnostics: Diagnostics,
}

/// A dependency nothing in its module names by `::`, as resolution reports it.
#[derive(Clone, Debug)]
pub struct UnusedDep {
    pub module: ModuleId,
    /// The module the key names.
    pub target: ModuleId,
    /// The warning's primary label: the key in the manifest.
    pub manifest: FileId,
    pub span: Span,
}

impl Resolution {
    pub fn symbol(&self, id: SymbolId) -> &Symbol {
        &self.symbols[id.0 as usize]
    }

    /// Does any trait in the program declare a function or method named `name`? Then
    /// `Type::name` may be a trait's function with no receiver, which only the checker can
    /// tell, by the type's implementations; resolution leaves such a path to it, and the
    /// checker reports one that is not (spec §7.6, D-0123).
    ///
    /// Only the traits of modules below `end`, the asking module's layer end
    /// (`Workspace::layer_end`), are asked: a body is checked before any later layer's
    /// `impl` is known, so a later trait could never give it the function, and asking it
    /// would make a kept layer depend on modules after it (T-0429).
    pub fn some_trait_declares(&self, name: &str, end: u32) -> bool {
        self.symbols.iter().any(|s| {
            s.kind == SymbolKind::Trait
                && s.module.0 < end
                && s.members.iter().any(|m| m.name == name && m.sort == MemberSort::Method)
        })
    }

    /// Every name a dependent may write after `module::`: what it declares, and what it
    /// exports from a dependency (D-0174). The order is the maps', so sort what is shown.
    pub fn module_items(&self, module: ModuleId) -> Vec<(&str, SymbolId)> {
        let own = self.scopes.get(&module).into_iter().flat_map(|s| s.items.iter());
        let exported = self.names.get(&module).into_iter().flat_map(|n| n.exported.iter());
        own.chain(exported).map(|(n, s)| (n.as_str(), *s)).collect()
    }

    /// A name `module` declares, or one it exports from a dependency (D-0174).
    pub fn lookup(&self, module: ModuleId, name: &str) -> Option<SymbolId> {
        if let Some(sym) = self.scopes.get(&module)?.items.get(name) {
            return Some(*sym);
        }
        self.names.get(&module)?.exported.get(name).copied()
    }

    /// A name as `file` of `module` declares it or reaches it bare in its own module: of a
    /// submodule of `std` first, for a file of one (spec §14.4).
    pub fn lookup_own(&self, module: ModuleId, file: FileId, name: &str) -> Option<SymbolId> {
        let nearer = self.submodules.get(&file).and_then(|m| self.inner(*m, name));
        nearer.or_else(|| self.lookup(module, name))
    }

    /// The submodule of `std` that declares `sym`, if one does (spec §14.4).
    pub fn submodule_of(&self, sym: SymbolId) -> Option<SymbolId> {
        let s = self.symbol(sym);
        self.submodules.get(&s.file).copied().filter(|m| *m != sym)
    }

    /// What `sym` is, for a message: a submodule of `std` is a module, though it is held as a C++
    /// namespace is.
    pub fn describe(&self, sym: SymbolId) -> &'static str {
        if self.submodules.values().any(|m| *m == sym) {
            return "module";
        }
        self.symbol(sym).kind.describe()
    }

    /// `sym`'s name under its module's: `List`, `io::read_line`.
    pub fn name_in_module(&self, sym: SymbolId) -> String {
        let name = &self.symbol(sym).name;
        match self.submodule_of(sym) {
            Some(m) => format!("{}::{name}", self.symbol(m).name),
            None => name.clone(),
        }
    }

    /// A name declared inside a C++ namespace (spec §15.2) or a submodule of `std`.
    pub fn inner(&self, ns: SymbolId, name: &str) -> Option<SymbolId> {
        self.inner.get(&(ns, name.to_owned())).copied()
    }

    /// The symbol an imported header gave the C++ path `cpp` (spec §15.2).
    pub fn foreign(&self, module: ModuleId, cpp: &str) -> Option<SymbolId> {
        self.foreign_cpp.get(&(module, cpp.to_owned())).copied()
    }

    /// Why an imported header left `name` out of `at`, if it did, and what to do about it
    /// where there is something (T-0015).
    pub fn left_out(&self, at: LeftOutIn, name: &str) -> Option<(&str, Option<&str>)> {
        self.left_out.get(&(at, name.to_owned())).map(|(why, help)| (why.as_str(), help.as_deref()))
    }

    /// Why an imported class's member `name` was left out, if it was: a field, a method, an
    /// operator (T-0015). `None` for a class that is not imported.
    pub fn left_out_member(&self, class: SymbolId, name: &str) -> Option<(&str, Option<&str>)> {
        let cpp = self.cpp_path(class)?.to_owned();
        self.left_out(LeftOutIn::Class(cpp), name)
    }

    /// What the generated C++ writes for an imported symbol: `::InitWindow`, `::JPH::Body`,
    /// and for a macro its bare name, which cannot take a `::` (spec §15.2).
    pub fn cpp_path(&self, sym: SymbolId) -> Option<&str> {
        self.foreign_path.get(&sym).map(String::as_str)
    }

    /// Resolve a bare name the way [`walk`] does, for later phases (spec §3.2): the module's
    /// own declarations, the file's `{ … }` imports, the manifest's `[names]`, then the
    /// opened dependencies. The two must agree, or the checker would type a name that
    /// resolution pointed elsewhere.
    pub fn lookup_in_file(&self, module: ModuleId, file: FileId, name: &str) -> Option<SymbolId> {
        if let Some(id) = self.lookup_own(module, file, name) {
            return Some(id);
        }
        if let Some(id) = self.imports.get(&file).and_then(|i| i.unqualified.get(name)) {
            return Some(*id);
        }
        let names = self.names.get(&module)?;
        if let Some(id) = names.picks.get(name) {
            return Some(*id);
        }
        match self.find_opened(module, &names.opened, name) {
            Opened::One(id) => Some(id),
            // Resolution reported it; typing it as nothing keeps that the only error.
            Opened::Ambiguous(_) | Opened::None => None,
        }
    }

    /// The module a dependency key names from `file`: an `import … as` of that file first,
    /// then the module's manifest (spec §3.2).
    pub fn module_alias(&self, file: FileId, name: &str) -> Option<ModuleId> {
        if let Some(m) = self.imports.get(&file).and_then(|i| i.module_aliases.get(name)) {
            return Some(*m);
        }
        let module = self.file_module.get(&file)?;
        self.names.get(module)?.deps.get(name).copied()
    }

    /// How many leading segments of a path name modules, and the last module they reach:
    /// `rl::shapes::Rectangle` walks `rl`, then its public dependency `shapes` (spec §3.2).
    /// A declaration of the module wins over a public dependency of the same name.
    pub fn module_prefix(&self, file: FileId, segments: &[&str]) -> Option<(ModuleId, usize)> {
        let mut m = self.module_alias(file, segments.first()?)?;
        let mut used = 1;
        while let Some(seg) = segments.get(used) {
            if self.lookup(m, seg).is_some() {
                break;
            }
            match self.names.get(&m).and_then(|n| n.public.get(*seg)) {
                Some(next) => {
                    m = *next;
                    used += 1;
                }
                None => break,
            }
        }
        Some((m, used))
    }

    /// The declaration a path names before its members, and how many segments that took:
    /// a bare name in scope, or modules then a declaration, then a C++ namespace or class
    /// per segment (spec §3.2, §15.2). `None` when it names no declaration.
    pub fn path_item(
        &self,
        module: ModuleId,
        file: FileId,
        segments: &[&str],
    ) -> Option<(SymbolId, usize)> {
        let (mut sym, mut used) = match self.module_prefix(file, segments) {
            Some((m, n)) if segments.len() > n => (self.lookup(m, segments[n])?, n + 1),
            _ => (self.lookup_in_file(module, file, segments.first()?)?, 1),
        };
        // Through each namespace, and each C++ class a type is nested in (T-0360): `inner`
        // holds only those, so a Dazzle type's members stop the walk as they always did.
        while let Some(next) = segments.get(used).and_then(|seg| self.inner(sym, seg)) {
            sym = next;
            used += 1;
        }
        Some((sym, used))
    }

    /// The module `file` belongs to.
    pub fn module_of_file(&self, file: FileId) -> Option<ModuleId> {
        self.file_module.get(&file).copied()
    }

    /// How `file` names `sym`: bare when that reaches it, else through the module's key,
    /// `world::SCORES` (spec §3.2).
    pub fn spelling_in_file(&self, file: FileId, sym: SymbolId) -> Vec<String> {
        let s = self.symbol(sym);
        let module = self.module_of_file(file);
        if module.and_then(|m| self.lookup_in_file(m, file, &s.name)) == Some(sym) {
            return vec![s.name.clone()];
        }
        let mut path: Vec<String> = Vec::new();
        // A submodule of `std` is written before it, and `std` before that where it is closed.
        let first = self.submodule_of(sym).unwrap_or(sym);
        let bare = first != sym
            && module.and_then(|m| self.lookup_in_file(m, file, &self.symbol(first).name))
                == Some(first);
        path.extend(self.module_spelling(file, s.module).filter(|_| !bare));
        if first != sym {
            path.push(self.symbol(first).name.clone());
        }
        path.push(s.name.clone());
        path
    }

    /// How `file` writes a module: the key or file alias it goes by, or failing that its
    /// declared name.
    pub fn module_spelling(&self, file: FileId, m: ModuleId) -> Option<String> {
        if let Some((k, _)) =
            self.imports.get(&file).and_then(|i| i.module_aliases.iter().find(|(_, v)| **v == m))
        {
            return Some(k.clone());
        }
        let module = self.file_module.get(&file)?;
        let names = self.names.get(module)?;
        let mut keys: Vec<&String> =
            names.deps.iter().filter(|(_, v)| **v == m).map(|(k, _)| k).collect();
        keys.sort();
        keys.first().map(|k| (*k).clone())
    }

    /// What `std` had in the older Dazzle that `module` is for, when it is for one.
    pub fn older_std(&self, module: ModuleId) -> Option<&'static dz_project::compat::StdNames> {
        self.names.get(&module)?.older_std
    }

    /// A bare name in the modules a file opened with `::*`, seen from `viewer`: only what
    /// each exports, and never a name the language itself provides (spec §3.2). The one
    /// rule both [`walk`] and the checker use, so they cannot disagree.
    pub fn find_opened(&self, viewer: ModuleId, opened: &[ModuleId], name: &str) -> Opened {
        if BUILTIN_TYPES.contains(&name) || BUILTIN_FNS.contains(&name) {
            return Opened::None;
        }
        let mut found: Vec<SymbolId> = Vec::new();
        for &m in opened {
            if m == viewer {
                continue;
            }
            let Some(id) = self.lookup(m, name) else { continue };
            let s = self.symbol(id);
            // A typedef is a second name for the same symbol, so two paths to one
            // declaration are not a conflict.
            if visible_from(s.vis, s.module, viewer) && !found.contains(&id) {
                found.push(id);
            }
        }
        // What `std` gained since the Dazzle the module is for gives way to a library's (§3.1).
        if found.len() > 1 && self.older_std(viewer).is_some_and(|had| !had.has(name)) {
            found.retain(|id| self.symbol(*id).module != self.prelude);
        }
        match found.len() {
            0 => Opened::None,
            1 => Opened::One(found[0]),
            _ => Opened::Ambiguous(found),
        }
    }
}

/// Names the language provides without declaration.
///
/// Each is grounded in a specific part of the spec rather than invented here: the
/// primitives are §5.1, `str`/`cstr` are §5.3, `sizeof`/`alignof` are §5.5, `error` is
/// §9.1, `panic` is §9.8, the formatting calls are §12.9, the reflection calls are §13.1,
/// and `construct`/`destroy` are §14.3.
pub const BUILTIN_TYPES: &[&str] = &[
    "i8",
    "i16",
    "i32",
    "i64",
    "u8",
    "u16",
    "u32",
    "u64",
    "isize",
    "usize",
    "f32",
    "f64",
    "bool",
    "char",
    "str",
    "cstr",
    "void",
    "Self",
    // Provided by the language rather than the stdlib (spec §9.2, §12.7).
    "Error",
    "SourceLocation",
];

pub const BUILTIN_FNS: &[&str] = &[
    // No `alloc` or `free`: memory comes from an `Allocator`, and the C heap underneath
    // `Allocators::Global` is `std`'s own import of `stdlib.h` (spec §14.2, r74).
    "sizeof",
    "alignof",
    "countof",
    "construct",
    "destroy",
    "move_out",
    "error",
    // `typeof<T>()`, `T`'s entry in the type table (spec §13.1).
    "typeof",
    "memcpy",
    "memmove",
    // `static_slice(p, n)`, inside `unsafe`: C memory kept for good, viewed as a
    // `const &[]T` (spec §5.3, D-0176).
    "static_slice",
    // Stops the optimiser deleting work whose result nothing reads, which is every
    // benchmark (spec §19 M15).
    "blackbox",
];

/// Builtins only `std` may call: the size and alignment of what `p` points at, as the type
/// it was made as, read through the vtable when that type has one, so a `Box<UiElement>`
/// holding a `Button` frees a whole `Button` (spec §14.5, T-0229). Not the language's: a
/// program asks `T::size`. `dz_type_row` is the type table's entry for an index, which only
/// `Type`'s own functions read (spec §13.5).
/// `counted_across_threads(T)` is whether `Rc<T>` counts with atomics (spec §22.4), which
/// depends on the whole program, so a library that branched on it could behave differently
/// in each program using it: `std`'s counts only change speed. `compared_by_bytes(T)` is
/// whether equal values are equal bytes (T-1536), which `std` asks for speed too.
/// `reload_value(p)` runs what is to run at `p` after new code came in, `Reload` for all that is
/// there (spec §17.6, T-1582).
pub const STD_BUILTIN_FNS: &[&str] = &[
    "dyn_sizeof",
    "dyn_alignof",
    "dz_type_row",
    "counted_across_threads",
    "compared_by_bytes",
    "reload_value",
];

/// The compile-time queries every type answers through `::` (spec §5.5), so resolution can
/// accept `T::size` and `Vec3::is_copyable` without mistaking them for members.
/// `dz_hir::TypeQuery::from_name` is the authority on what each one means, and a test there
/// keeps the two lists in step. `T::fields` is absent: it is no value, and is written only
/// after a `#for`'s `in` (spec §13.6), which the parser reads itself.
pub const TYPE_QUERIES: &[&str] = &[
    "size",
    "align",
    "name",
    "is_trivially_copyable",
    "is_relocatable",
    "is_copyable",
    "has_drop",
];

/// Resolve every module in the workspace.
pub fn resolve(ws: &Workspace, files: &HashMap<ModuleId, Vec<ParsedFile>>) -> Resolution {
    resolve_from(ws, files, None, None)
}

/// What resolving the uses in the modules below one of the workspace's layer ends found
/// (pass 2, the walk over every body), when it found no mistake: the dependencies each
/// module named, and each file's imports (T-0023).
///
/// A module's uses resolve against its own declarations and its dependencies', and a layer
/// holds every module its modules depend on (`Workspace::layer_ends`), so this is the same
/// in every analysis whose modules below the end are the same: the same text, `#if` flags
/// and imported headers. That is what the type checker's kept layers rest on too; whether a
/// trait declares a name (D-0123) asks only the traits below the layer's end too (T-0429).
/// Only a walk that said nothing is kept.
#[derive(Clone)]
pub struct WalkedLayer {
    end: u32,
    used_deps: Vec<(ModuleId, String)>,
    imports: Vec<(FileId, FileImports)>,
}

impl WalkedLayer {
    /// How many modules are below it.
    pub fn end(&self) -> u32 {
        self.end
    }
}

/// [`resolve`], starting from a layer whose uses were resolved before, when `start` is given:
/// its modules' bodies are not walked again. The caller vouches that `start` was made from
/// the same modules below its end; one that ends at none of the workspace's layer ends is
/// not used. Each layer walked past `start` is handed to `keep`, if given, with everything
/// below it.
pub fn resolve_from(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    start: Option<&WalkedLayer>,
    mut keep: Option<&mut dyn FnMut(WalkedLayer)>,
) -> Resolution {
    let mut r = Resolution {
        symbols: Vec::new(),
        scopes: HashMap::new(),
        imports: HashMap::new(),
        file_module: HashMap::new(),
        inner: HashMap::new(),
        submodules: HashMap::new(),
        foreign_cpp: HashMap::new(),
        foreign_path: HashMap::new(),
        foreign_decl: HashMap::new(),
        reviews: HashMap::new(),
        overloads: HashMap::new(),
        behind_type: HashMap::new(),
        left_out: HashMap::new(),
        names: HashMap::new(),
        used_deps: HashSet::new(),
        prelude: ws.prelude,
        unused_deps: Vec::new(),
        redefined: HashSet::new(),
        leaks: Vec::new(),
        diagnostics: Diagnostics::new(),
    };

    // Pass 1: every module's declarations, so order never matters within a module
    // and cross-module references can be checked in pass 2 (spec §3.2).
    for module in ws.modules() {
        let mut scope = ModuleScope::default();
        if let Some(f) = &module.foreign {
            collect_foreign(&mut r, &mut scope, module.id, f);
        }
        if let Some(module_files) = files.get(&module.id) {
            for pf in module_files {
                let of = (module.id == ws.prelude).then(|| std_submodule(ws, pf.file)).flatten();
                collect_file(&mut r, &mut scope, module.id, pf, of);
            }
        }
        r.scopes.insert(module.id, scope);
    }
    unify_foreign_types(&mut r, ws);

    // Pass 1a: what each manifest lets its module name (spec §3.2). After pass 1 because
    // `[names]` names declarations.
    for module in ws.modules() {
        module_names(&mut r, ws, module.id);
    }

    // Pass 1b: link each `struct X : Base` to its base's symbol. Between the passes
    // because a base is a path — no path resolves until every declaration exists — and
    // before pass 2, which needs *every* link already made: a derived type's methods see
    // the base's fields unqualified, and the base may live in a file walked later, or be
    // itself derived (spec §7.3, 18.32).
    //
    // Resolving a path needs the file's imports, which is pass 2's own first step, so this
    // does that step and then discards what it reported — pass 2 reports it for real.
    let before = r.diagnostics.len();
    for module in ws.modules() {
        if let Some(module_files) = files.get(&module.id) {
            for pf in module_files {
                walk::link_bases(&mut r, ws, module.id, pf);
            }
        }
    }
    r.diagnostics.truncate(before);

    // Pass 2: resolve uses, layer by layer, from what `start` already found.
    let walked_from = r.diagnostics.len();
    let ends = ws.layer_ends();
    let mut at = 0;
    if let Some(s) = start.filter(|s| ends.contains(&s.end)) {
        r.used_deps.extend(s.used_deps.iter().cloned());
        r.imports.extend(s.imports.iter().map(|(f, i)| (*f, i.clone())));
        at = s.end;
    }
    let n = ws.len() as u32;
    for end in ends.iter().copied().chain([n]) {
        if end <= at {
            continue;
        }
        for module in ws.modules().filter(|m| (at..end).contains(&m.id.0)) {
            if let Some(module_files) = files.get(&module.id) {
                for pf in module_files {
                    walk::resolve_file(&mut r, ws, module.id, pf);
                }
                walk::report_leaks(&mut r);
            }
        }
        at = end;
        // A walk reads only its own layer and those below, the traits a `Type::name` may
        // be a function of included (T-0429); one that said something is not kept, as its
        // diagnostics are not.
        let silent = r.diagnostics.len() == walked_from;
        if let Some(keep) = keep.as_mut().filter(|_| end < n && silent) {
            let below = |m: &ModuleId| m.0 < end;
            keep(WalkedLayer {
                end,
                used_deps: r.used_deps.iter().filter(|(m, _)| below(m)).cloned().collect(),
                imports: r
                    .imports
                    .iter()
                    .filter(|(f, _)| r.file_module.get(f).is_some_and(below))
                    .map(|(f, i)| (*f, i.clone()))
                    .collect(),
            });
        }
    }

    report_unused_dependencies(&mut r, ws, files);

    r.diagnostics.sort_by_position();
    r
}

/// A `[dependencies]` entry that nothing in its module names: not a path through its key,
/// an import, an opened name, a `[names]` choice or a `via` (spec §3.2). A public one is
/// part of the module's interface whether or not the module itself uses it, and `std` is
/// what the language is written in, so neither is reported.
fn report_unused_dependencies(
    r: &mut Resolution,
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
) {
    for module in ws.modules() {
        if module.embedded || module.foreign.is_some() || !files.contains_key(&module.id) {
            continue;
        }
        let entries = module
            .deps
            .iter()
            .filter(|d| !d.implicit && !d.public && d.module != ws.prelude)
            .map(|d| (&d.alias, d.alias_span))
            .chain(module.via_deps.iter().filter(|v| !v.public).map(|v| (&v.alias, v.alias_span)));
        let mut unused: Vec<(String, Span)> = Vec::new();
        for (key, span) in entries {
            if !r.used_deps.contains(&(module.id, key.clone())) {
                unused.push((key.clone(), span));
            }
        }
        for (key, span) in unused {
            if let Some(&target) = r.names.get(&module.id).and_then(|n| n.deps.get(&key)) {
                r.unused_deps.push(UnusedDep {
                    module: module.id,
                    target,
                    manifest: module.manifest,
                    span,
                });
            }
            r.diagnostics.push(
                Diagnostic::warning(
                    codes::UNUSED_DEPENDENCY,
                    format!("dependency `{key}` is never used"),
                )
                .at(module.manifest, span, "nothing in this module names it")
                .with_help(format!(
                    "remove it from `[dependencies]`, or mark it `pub = true` if it is part of \
                     `{}`'s interface (spec §3.2)",
                    module.name
                )),
            );
        }
    }
}

/// Build `module`'s [`ModuleNames`] from its manifest, and its dependencies' first, since a
/// `via` walks their public dependencies. Memoised: each module is built once.
fn module_names(r: &mut Resolution, ws: &Workspace, module: ModuleId) {
    if r.names.contains_key(&module) {
        return;
    }
    let m = ws.module(module);
    for d in &m.deps {
        module_names(r, ws, d.module);
    }
    let mut names = ModuleNames::default();
    for d in m.deps.iter().filter(|d| !d.implicit) {
        names.deps.insert(d.alias.clone(), d.module);
        if d.open && !names.opened.contains(&d.module) {
            names.opened.push(d.module);
        }
        if d.public {
            names.public.insert(d.alias.clone(), d.module);
        }
    }
    for v in &m.via_deps {
        // The dependency a `via` walks through is used by it.
        if let Some(first) = v.path.first() {
            r.used_deps.insert((module, first.clone()));
        }
        let target = walk_via(r, &names, &v.path);
        let Ok(target) = target else {
            let (seg, owner) = target.unwrap_err();
            let mut d = Diagnostic::error(
                codes::UNKNOWN_MODULE,
                format!("`{}` names no dependency", v.path.join("::")),
            )
            .at(m.manifest, v.path_span, format!("`{seg}` is not found here"));
            d = d.with_help(match owner {
                Some(o) => format!(
                    "`via` reaches only what `{o}` marks `pub = true` in its dazzle.toml (spec §3.2)"
                ),
                None => "the path starts at a dependency key of this module (spec §3.2)".to_owned(),
            });
            r.diagnostics.push(d);
            continue;
        };
        names.deps.insert(v.alias.clone(), target);
        if v.open && !names.opened.contains(&target) {
            names.opened.push(target);
        }
        if v.public {
            names.public.insert(v.alias.clone(), target);
        }
    }
    for pick in &m.names {
        let Some(&dep) = names.deps.get(&pick.dep) else { continue };
        let sym = r.lookup(dep, &pick.name).filter(|s| {
            let s = r.symbol(*s);
            visible_from(s.vis, s.module, module)
        });
        r.used_deps.insert((module, pick.dep.clone()));
        match sym {
            Some(s) => {
                names.picks.insert(pick.name.clone(), s);
            }
            None => r.diagnostics.push(
                Diagnostic::error(
                    codes::UNRESOLVED_NAME,
                    format!("`{}` exports no `{}`", pick.dep, pick.name),
                )
                .at(m.manifest, pick.name_span, "not a public declaration of that dependency")
                .with_help("`[names]` chooses a declaration a dependency exports (spec §3.2)"),
            ),
        }
    }
    export_names(r, m, &mut names);
    lift_namespaces(r, m, &mut names);
    names.older_std = m.older_std();
    r.names.insert(module, names);
}

/// `native = { cpp = "raylib", export = ["Color"] }`: each name is a public declaration of
/// the dependency, which this module's dependents reach under its name, `rl::Color`, though
/// the dependency is private (spec §3.2, D-0174). After the dependencies' own names, so what
/// a dependency exports may be exported again. A name in a C++ namespace is exported by its
/// path, `"JPH::EMotionType"`, and reached by it, `jolt::JPH::EMotionType`.
fn export_names(r: &mut Resolution, m: &dz_project::Module, names: &mut ModuleNames) {
    // The namespaces this module's exports by path made, by their path: `JPH`.
    let mut made: HashMap<Vec<String>, SymbolId> = HashMap::new();
    let lists = m
        .deps
        .iter()
        .filter(|d| !d.implicit)
        .map(|d| (&d.alias, &d.export))
        .chain(m.via_deps.iter().map(|v| (&v.alias, &v.export)));
    let lists: Vec<(String, Vec<(String, Span)>)> =
        lists.filter(|(_, e)| !e.is_empty()).map(|(k, e)| (k.clone(), e.clone())).collect();
    for (key, export) in lists {
        let Some(&dep) = names.deps.get(&key) else { continue };
        r.used_deps.insert((m.id, key.clone()));
        for (name, span) in export {
            let path: Vec<&str> = name.split("::").map(str::trim).collect();
            let found = (|| {
                let mut at = r.lookup(dep, path[0])?;
                for seg in &path[1..] {
                    at = r.inner(at, seg)?;
                }
                Some(at)
            })();
            let sym = found.filter(|s| {
                let s = r.symbol(*s);
                visible_from(s.vis, s.module, m.id)
            });
            let Some(sym) = sym else {
                r.diagnostics.push(
                    Diagnostic::error(
                        codes::UNRESOLVED_NAME,
                        format!("`{key}` exports no `{name}`"),
                    )
                    .at(m.manifest, span, "not a public declaration of that dependency")
                    .with_help(
                        "`export` names declarations of the dependency, a type, function, \
                         constant or static, which this module's dependents then reach under \
                         its name (spec §3.2)",
                    ),
                );
                continue;
            };
            if path.len() > 1 {
                export_path(r, m, names, &mut made, &path, sym, span);
                continue;
            }
            let own = r.scopes.get(&m.id).is_some_and(|s| s.items.contains_key(&name));
            let twice = names.exported.get(&name).is_some_and(|s| *s != sym);
            if own || twice {
                let why = if own {
                    format!("`{}` declares a `{name}` of its own", m.name)
                } else {
                    format!("another dependency's `{name}` is already exported")
                };
                r.diagnostics.push(
                    Diagnostic::error(
                        codes::DUPLICATE_DEFINITION,
                        format!("`{name}` is exported, and the name is taken"),
                    )
                    .at(m.manifest, span, why)
                    .with_help(
                        "a dependent reaches what a module exports under the module's name, \
                         beside what it declares, so each name is one declaration (spec §3.2)",
                    ),
                );
                continue;
            }
            names.exported.insert(name, sym);
        }
    }
}

/// `"JPH::EMotionType"`, found as `sym` in a dependency: this module's own namespace `JPH`,
/// made the first time, holds it, so a dependent writes `jolt::JPH::EMotionType` and reaches
/// nothing else of the dependency's `JPH` (D-0174).
fn export_path(
    r: &mut Resolution,
    m: &dz_project::Module,
    names: &mut ModuleNames,
    made: &mut HashMap<Vec<String>, SymbolId>,
    path: &[&str],
    sym: SymbolId,
    span: Span,
) {
    let full = path.join("::");
    let taken = |why: String, r: &mut Resolution| {
        r.diagnostics.push(
            Diagnostic::error(
                codes::DUPLICATE_DEFINITION,
                format!("`{full}` is exported, and the name is taken"),
            )
            .at(m.manifest, span, why)
            .with_help(
                "a dependent reaches what a module exports under the module's name, beside \
                 what it declares, so each name is one declaration (spec §3.2)",
            ),
        );
    };
    if names.exported_paths.get(&full).is_some_and(|s| *s != sym) {
        return taken(format!("another dependency's `{full}` is already exported"), r);
    }
    let first = path[0].to_owned();
    if r.scopes.get(&m.id).is_some_and(|s| s.items.contains_key(&first)) {
        return taken(format!("`{}` declares a `{first}` of its own", m.name), r);
    }
    if names.exported.get(&first).is_some_and(|s| !made.values().any(|n| n == s)) {
        return taken(format!("`{first}` is exported already, and is not a namespace"), r);
    }
    let mut parent: Option<SymbolId> = None;
    for depth in 1..path.len() {
        let key: Vec<String> = path[..depth].iter().map(|s| s.to_string()).collect();
        let seg = key[depth - 1].clone();
        let id = match made.get(&key) {
            Some(id) => *id,
            None => {
                let id = SymbolId(r.symbols.len() as u32);
                r.symbols.push(Symbol {
                    name: seg.clone(),
                    kind: SymbolKind::Namespace,
                    vis: Vis::Public,
                    module: m.id,
                    file: m.manifest,
                    span,
                    members: Vec::new(),
                    base: None,
                    packed: false,
                });
                made.insert(key, id);
                match parent {
                    Some(p) => add_inner(r, p, &seg, id, span),
                    None => {
                        names.exported.insert(seg, id);
                    }
                }
                id
            }
        };
        parent = Some(id);
    }
    let last = path[path.len() - 1];
    let ns = parent.expect("a path has a namespace");
    if r.inner(ns, last).is_none() {
        add_inner(r, ns, last, sym, span);
    }
    names.exported_paths.insert(full, sym);
}

/// `name` inside the namespace `ns`, reached by a path through it and listed among its
/// members for the editor.
fn add_inner(r: &mut Resolution, ns: SymbolId, name: &str, id: SymbolId, span: Span) {
    r.inner.insert((ns, name.to_owned()), id);
    r.symbols[ns.0 as usize].members.push(MemberSymbol {
        name: name.to_owned(),
        sort: MemberSort::AssocType,
        vis: Vis::Public,
        span,
        takes_self: false,
    });
}

/// `imgui = { cpp = "imgui", namespaces = ["ImGui"] }`: each namespace becomes a bare name
/// of the module, as a `[names]` choice is, so `ImGui::Begin` walks it like
/// `imgui::ImGui::Begin` (spec §15.2). A name the module already uses is an error, never
/// shadowed, since `ImGui::` would then mean one thing in a file and another to a reader.
fn lift_namespaces(r: &mut Resolution, m: &dz_project::Module, names: &mut ModuleNames) {
    // Where each lifted name came from, to point at the first when a second takes it.
    let mut lifted: HashMap<String, Span> = HashMap::new();
    for ns in &m.namespaces {
        let Some(&dep) = names.deps.get(&ns.dep) else { continue };
        r.used_deps.insert((m.id, ns.dep.clone()));
        let found = ns.path.split_first().and_then(|(first, rest)| {
            let mut at = r.lookup(dep, first)?;
            for seg in rest {
                if r.symbol(at).kind != SymbolKind::Namespace {
                    return None;
                }
                at = r.inner(at, seg)?;
            }
            Some(at)
        });
        let Some(sym) = found.filter(|s| r.symbol(*s).kind == SymbolKind::Namespace) else {
            r.diagnostics.push(
                Diagnostic::error(
                    codes::UNRESOLVED_NAME,
                    format!("the header of `{}` has no namespace `{}`", ns.dep, ns.path.join("::")),
                )
                .at(m.manifest, ns.span, "no such C++ namespace")
                .with_help(
                    "`namespaces` names namespaces the dependency's header declares, written as \
                     C++ writes them: `\"ImGui\"`, `\"b2::detail\"` (spec §15.2)",
                ),
            );
            continue;
        };
        let name = ns.name().to_owned();
        let taken = if names.deps.contains_key(&name) {
            Some("a dependency key of this module".to_owned())
        } else if let Some(&own) = r.lookup(m.id, &name).as_ref() {
            Some(format!("a {} of this module", r.symbol(own).kind.describe()))
        } else if lifted.contains_key(&name) {
            Some("another namespace named in `namespaces`".to_owned())
        } else if names.picks.contains_key(&name) {
            Some("a `[names]` choice".to_owned())
        } else {
            None
        };
        if let Some(what) = taken {
            let mut d = Diagnostic::error(
                codes::NAMESPACE_NAME_TAKEN,
                format!(
                    "the namespace `{}` cannot be named `{name}`: that is already {what}",
                    ns.path.join("::")
                ),
            )
            .at(m.manifest, ns.span, format!("`{name}` is taken"))
            .with_help(format!(
                "rename what is called `{name}`, or write the namespace in full, `{}::{}::…` \
                 (spec §15.2)",
                ns.dep,
                ns.path.join("::")
            ));
            if let Some(first) = lifted.get(&name) {
                d = d.with_label(dz_diag::Label::secondary(m.manifest, *first, "named here first"));
            }
            r.diagnostics.push(d);
            continue;
        }
        lifted.insert(name.clone(), ns.span);
        names.picks.insert(name, sym);
    }
}

/// `["rl", "shapes"]` from a module whose keys are `names`: the first segment a key, each
/// further one a public dependency of the module before it. On failure, the segment not
/// found and the module it was looked for in.
fn walk_via(
    r: &Resolution,
    names: &ModuleNames,
    path: &[String],
) -> Result<ModuleId, (String, Option<String>)> {
    let first = path.first().ok_or((String::new(), None))?;
    let mut at = *names.deps.get(first).ok_or((first.clone(), None))?;
    let mut owner = first.clone();
    for seg in &path[1..] {
        at = *r
            .names
            .get(&at)
            .and_then(|n| n.public.get(seg))
            .ok_or((seg.clone(), Some(owner.clone())))?;
        owner = seg.clone();
    }
    Ok(at)
}

/// What a function's `#[review("…")]` says is to be decided, if it has one (D-0173). A
/// marker with no text still marks it; the attribute check reports the missing text.
fn review_text(item: &Item) -> Option<String> {
    if !matches!(item.kind, ItemKind::Fn(_)) {
        return None;
    }
    let a = item.attrs.iter().find(|a| a.name.name == "review")?;
    let text = a.args.iter().find_map(|arg| match arg {
        dz_ast::AttrArg::Literal(e) => match &e.kind {
            dz_ast::ExprKind::Str(s) => Some(s.trim_matches('"').to_owned()),
            _ => None,
        },
        _ => None,
    });
    Some(text.unwrap_or_default())
}

/// Whether a declaration's last type parameter is a pack (spec §8.7).
fn last_generic_is_pack(item: &Item) -> bool {
    let generics = match &item.kind {
        ItemKind::Struct(s) => &s.generics,
        ItemKind::Union(u) => &u.generics,
        ItemKind::Trait(t) => &t.generics,
        ItemKind::Fn(f) => &f.generics,
        _ => return false,
    };
    generics.params.last().is_some_and(|p| p.is_pack)
}

/// The submodule of `std` that `file` is in, by where the file is (spec §14.4).
fn std_submodule(ws: &Workspace, file: FileId) -> Option<&'static str> {
    let at = ws.module(ws.prelude).embedded_files.iter().position(|f| *f == file)?;
    dz_project::std_submodule(dz_project::STD_SOURCES.get(at)?.0)
}

/// The symbol of `std`'s submodule `name`, made by the first of its files. It holds what they
/// declare as a C++ namespace does, and is a public name of `std` (spec §14.4).
fn submodule(
    r: &mut Resolution,
    scope: &mut ModuleScope,
    module: ModuleId,
    file: FileId,
    name: &str,
) -> SymbolId {
    if let Some(id) = scope.items.get(name) {
        return *id;
    }
    let id = SymbolId(r.symbols.len() as u32);
    r.symbols.push(Symbol {
        name: name.to_owned(),
        kind: SymbolKind::Namespace,
        vis: Vis::Public,
        module,
        file,
        span: Span::new(0, 0),
        members: Vec::new(),
        base: None,
        packed: false,
    });
    scope.items.insert(name.to_owned(), id);
    id
}

fn collect_file(
    r: &mut Resolution,
    scope: &mut ModuleScope,
    module: ModuleId,
    pf: &ParsedFile,
    of: Option<&str>,
) {
    r.file_module.insert(pf.file, module);
    let of = of.map(|name| submodule(r, scope, module, pf.file, name));
    if let Some(of) = of {
        r.submodules.insert(pf.file, of);
    }
    for item in &pf.ast.items {
        let Some((name, kind, members)) = describe_item(item) else { continue };
        let id = SymbolId(r.symbols.len() as u32);
        let symbol = Symbol {
            name: name.name.clone(),
            kind,
            vis: item.vis,
            module,
            file: pf.file,
            span: name.span,
            members,
            base: None,
            packed: last_generic_is_pack(item),
        };
        if let Some(text) = review_text(item) {
            r.reviews.insert(id, text);
        }

        let previous = match of {
            Some(of) => r.inner(of, &symbol.name),
            None => scope.items.get(&symbol.name).copied(),
        };
        if let Some(previous) = previous {
            let prev = &r.symbols[previous.0 as usize];
            let prev_span = prev.span;
            let prev_file = prev.file;
            let prev_kind = prev.kind.describe();
            r.diagnostics.push(
                Diagnostic::error(
                    codes::DUPLICATE_DEFINITION,
                    format!("`{}` is defined more than once in this module", symbol.name),
                )
                .at(pf.file, symbol.span, format!("redefined as a {}", kind.describe()))
                .with_label(dz_diag::Label::secondary(
                    prev_file,
                    prev_span,
                    format!("first defined as a {prev_kind} here"),
                ))
                .with_help(
                    "a module is one namespace shared by all of its files (spec §3.1), so two \
                     files cannot declare the same name",
                ),
            );
            r.symbols.push(symbol);
            r.redefined.insert(previous);
            continue;
        }

        match of {
            Some(of) => {
                r.inner.insert((of, symbol.name.clone()), id);
                // What a dependent may name of it, which is what completion lists.
                if symbol.vis == Vis::Public {
                    r.symbols[of.0 as usize].members.push(MemberSymbol {
                        name: symbol.name.clone(),
                        sort: member_sort(kind),
                        vis: Vis::Public,
                        span: symbol.span,
                        takes_self: false,
                    });
                }
            }
            None => {
                scope.items.insert(symbol.name.clone(), id);
            }
        }
        r.symbols.push(symbol);
    }
}

/// An imported header's declarations (spec §15.1): symbols like any module's, except that
/// they come from libclang, point into the header, and are all public.
fn collect_foreign(r: &mut Resolution, scope: &mut ModuleScope, module: ModuleId, f: &Foreign) {
    use dz_project::cppimport::{DeclKind, Loc};
    let at = |l: Loc| (f.files[l.file as usize], Span::new(l.start as usize, l.end as usize));
    let mut aliases = Vec::new();
    // A C++ namespace becomes a symbol of its own holding what was written inside it, so
    // `eng::ui::draw` walks one per segment (spec §15.2). Built as declarations arrive, and
    // registered in whichever namespace encloses it.
    let mut namespaces: HashMap<Vec<String>, SymbolId> = HashMap::new();
    // A namespace holding only what was left out is made too, so a path into it reaches the
    // reason (T-0015).
    //
    // A type nested in a C++ class has the class as its last scope segments (T-0360). The
    // class is no namespace: it is the class's own symbol, which a path walks through as it
    // walks a namespace, so it is left out here and joins `namespaces` once it is made.
    let classes: HashSet<Vec<String>> = f
        .header
        .decls
        .iter()
        .filter(|d| matches!(d.kind, DeclKind::Struct { .. }))
        .map(|d| d.scope.iter().cloned().chain([d.name.clone()]).collect())
        .collect();
    let scopes = f.header.decls.iter().map(|d| (&d.scope, d.loc));
    let scopes = scopes.chain(f.header.skipped.iter().map(|s| (&s.scope, s.loc)));
    for (decl_scope, loc) in scopes {
        let (file, span) = at(loc);
        let mut path: Vec<String> = Vec::new();
        let mut parent: Option<SymbolId> = None;
        for segment in decl_scope {
            path.push(segment.clone());
            if classes.contains(&path) {
                break;
            }
            let id = match namespaces.get(&path) {
                Some(id) => *id,
                None => {
                    let id = SymbolId(r.symbols.len() as u32);
                    r.symbols.push(Symbol {
                        name: segment.clone(),
                        kind: SymbolKind::Namespace,
                        vis: Vis::Public,
                        module,
                        file,
                        span,
                        members: Vec::new(),
                        base: None,
                        packed: false,
                    });
                    namespaces.insert(path.clone(), id);
                    match parent {
                        Some(p) => {
                            r.inner.insert((p, segment.clone()), id);
                            r.symbols[p.0 as usize].members.push(MemberSymbol {
                                name: segment.clone(),
                                sort: MemberSort::AssocType,
                                vis: Vis::Public,
                                span,
                                takes_self: false,
                            });
                        }
                        None => {
                            scope.items.entry(segment.clone()).or_insert(id);
                        }
                    }
                    id
                }
            };
            parent = Some(id);
        }
    }

    // A class before what it nests, so the class's symbol is there to hold it; otherwise in
    // the header's order, which decides which of two same-named overloads comes first.
    let mut order: Vec<usize> = (0..f.header.decls.len()).collect();
    let nesting = |d: &dz_project::cppimport::Decl| {
        (1..=d.scope.len()).filter(|n| classes.contains(&d.scope[..*n])).count()
    };
    order.sort_by_key(|&i| nesting(&f.header.decls[i]));
    for index in order {
        let d = &f.header.decls[index];
        let member = |name: &str, sort: MemberSort, loc: Loc| MemberSymbol {
            name: name.to_owned(),
            sort,
            vis: Vis::Public,
            span: at(loc).1,
            takes_self: false,
        };
        let (kind, members) = match &d.kind {
            DeclKind::Fn { .. } => (SymbolKind::Fn, Vec::new()),
            DeclKind::Const { .. } => (SymbolKind::Const, Vec::new()),
            DeclKind::Static { .. } => (SymbolKind::Static, Vec::new()),
            DeclKind::TypeName { .. } => (SymbolKind::TypeAlias, Vec::new()),
            // A C++ class's `static` member functions and constants are named through it,
            // `Buffer::make`, `Buffer::MAX` (spec §15.2); its other members are reached by
            // `.`, which the checker resolves.
            DeclKind::Struct { fields, methods, consts, .. } => (
                SymbolKind::Struct,
                fields
                    .iter()
                    .map(|x| member(&x.name, MemberSort::Field, x.loc))
                    .chain(
                        methods
                            .iter()
                            .filter(|m| !m.is_ctor && m.receiver.is_none())
                            .map(|m| member(&m.name, MemberSort::Method, m.loc)),
                    )
                    .chain(consts.iter().map(|c| member(&c.name, MemberSort::Const, c.loc)))
                    .collect(),
            ),
            DeclKind::Enum { variants, .. } => (
                SymbolKind::Enum,
                variants.iter().map(|v| member(&v.name, MemberSort::Variant, v.loc)).collect(),
            ),
            DeclKind::Alias { target } => {
                aliases.push((d.name.clone(), d.scope.clone(), target.clone()));
                continue;
            }
        };
        let (file, span) = at(d.loc);
        let id = SymbolId(r.symbols.len() as u32);
        r.symbols.push(Symbol {
            name: d.name.clone(),
            kind,
            vis: Vis::Public,
            module,
            file,
            span,
            members,
            base: None,
            packed: false,
        });
        r.foreign_decl.insert((module, index), id);
        // A function whose name an earlier one holds is another overload of it: the name
        // stays the first's, and the call chooses among the set (spec §15.3).
        if kind == SymbolKind::Fn {
            let earlier = match namespaces.get(&d.scope) {
                Some(ns) => r.inner(*ns, &d.name),
                None => scope.items.get(&d.name).copied(),
            };
            let earlier = earlier.map(|e| r.behind_type.get(&e).copied().unwrap_or(e));
            if let Some(first) = earlier.filter(|e| r.symbol(*e).kind == SymbolKind::Fn) {
                r.overloads.entry(first).or_insert_with(|| vec![first]).push(id);
                r.foreign_path.insert(id, d.cpp.clone());
                continue;
            }
        }
        // Inside a namespace it is reached through it, and only through it; at the
        // header's own scope it is a name of the module (spec §15.2). A name C gives a type
        // and a value both is the type's, whichever the header has first.
        let is_type = d.kind.is_type();
        let first = match namespaces.get(&d.scope) {
            Some(ns) => r.inner(*ns, &d.name),
            None => scope.items.get(&d.name).copied(),
        };
        let mut names_it = first.is_none();
        if let Some(first) = first {
            let value = r.symbol(first).kind.is_value();
            if is_type && value {
                names_it = true;
                r.behind_type.insert(id, first);
            } else if !is_type && !value {
                r.behind_type.entry(first).or_insert(id);
            }
        }
        if names_it {
            match namespaces.get(&d.scope) {
                Some(ns) => r.inner.insert((*ns, d.name.clone()), id),
                None => scope.items.insert(d.name.clone(), id),
            };
        }
        if let Some(ns) = namespaces.get(&d.scope) {
            r.symbols[ns.0 as usize].members.push(MemberSymbol {
                name: d.name.clone(),
                sort: member_sort(kind),
                vis: Vis::Public,
                span,
                takes_self: false,
            });
        }
        // By its C++ path a type is looked for, never what else has the name.
        let known = *r.foreign_cpp.entry((module, d.cpp.clone())).or_insert(id);
        if is_type && r.symbol(known).kind.is_value() {
            r.foreign_cpp.insert((module, d.cpp.clone()), id);
        }
        r.foreign_path.insert(id, d.cpp.clone());
        // A class a type is nested in is the scope that type is reached through.
        let path: Vec<String> = d.scope.iter().cloned().chain([d.name.clone()]).collect();
        if kind == SymbolKind::Struct && classes.contains(&path) {
            namespaces.entry(path).or_insert(id);
        }
    }
    // `typedef Texture Texture2D`: a second name for the same symbol, so the two are one
    // type, as they are in C. The typedef names its target by the C++ path it has, which is
    // where namespaces put it rather than where the typedef was written.
    for (name, scope_of, target) in aliases {
        let Some(id) = r.foreign(module, &target) else { continue };
        match namespaces.get(&scope_of) {
            Some(ns) => {
                r.inner.entry((*ns, name)).or_insert(id);
            }
            None => {
                scope.items.entry(name).or_insert(id);
            }
        }
    }
    // What was left out, where a lookup of it will fail. A member is keyed by its class's
    // C++ path, the one every import of the class shares, since the checker meets the
    // class as whichever import's symbol stands for it.
    for s in &f.header.skipped {
        let (class, name) = s.split();
        let at = match class {
            Some(class) => {
                let Some(d) = f.header.decls.iter().find(|d| {
                    d.name == class
                        && d.scope == s.scope
                        && matches!(d.kind, DeclKind::Struct { .. })
                }) else {
                    continue;
                };
                LeftOutIn::Class(d.cpp.clone())
            }
            None => match namespaces.get(&s.scope) {
                Some(ns) => LeftOutIn::Namespace(*ns),
                None => LeftOutIn::Module(module),
            },
        };
        let found = || (s.reason.clone(), s.help.clone());
        r.left_out.entry((at, name.to_owned())).or_insert_with(found);
    }
}

/// One C++ type, one Dazzle type, whichever imports declare it (spec §15.2).
///
/// C++ has one type per qualified name in a program, so `::SDL_Window` is the same type in
/// SDL's own header and in ImGui's backend header, which only declares it to take a
/// pointer. Each import still reads it, and gets a symbol of its own; this makes every
/// one of them the **canonical** symbol: the import whose own header, one its recipe
/// names, defines the type; else the first import, in module order, that defines it rather
/// than only declaring it; else the first to declare it. raygui's header includes raylib's,
/// so both imports define `Matrix`, and it is raylib's import's, the module that carries its
/// recipe (spec §15.1), whichever of the two comes first: a binding over raylib's names it
/// as raylib's, and a `pub` function of raylib's binding that takes one is no other
/// module's (T-0754). A pointer from one library then passes to the other with no cast.
fn unify_foreign_types(r: &mut Resolution, ws: &Workspace) {
    use dz_project::cppimport::DeclKind;
    // Each C++ path's symbols, with whether the import defines it, and in its own header.
    let mut by_path: HashMap<String, Vec<(SymbolId, bool, bool)>> = HashMap::new();
    for module in ws.modules() {
        let Some(f) = &module.foreign else { continue };
        for (index, d) in f.header.decls.iter().enumerate() {
            let defines = match &d.kind {
                DeclKind::Struct { opaque, .. } => !opaque,
                DeclKind::Enum { .. } => true,
                _ => continue,
            };
            let own = f
                .header
                .files
                .get(d.loc.file as usize)
                .is_some_and(|file| f.header.paths.contains(file));
            let Some(id) = r.foreign_decl.get(&(module.id, index)).copied() else { continue };
            by_path.entry(d.cpp.clone()).or_default().push((id, defines, own));
        }
    }
    let mut to: HashMap<SymbolId, SymbolId> = HashMap::new();
    for syms in by_path.into_values() {
        if syms.len() < 2 {
            continue;
        }
        let canonical = syms
            .iter()
            .find(|(_, defines, own)| *defines && *own)
            .or_else(|| syms.iter().find(|(_, defines, _)| *defines))
            .unwrap_or(&syms[0])
            .0;
        for (id, _, _) in syms {
            if id != canonical {
                to.insert(id, canonical);
            }
        }
    }
    if to.is_empty() {
        return;
    }
    let map = |id: &mut SymbolId| {
        if let Some(c) = to.get(id) {
            *id = *c;
        }
    };
    for scope in r.scopes.values_mut() {
        scope.items.values_mut().for_each(map);
    }
    r.inner.values_mut().for_each(map);
    r.foreign_cpp.values_mut().for_each(map);
    r.foreign_decl.values_mut().for_each(map);
    for (from, canonical) in &to {
        if let Some(value) = r.behind_type.remove(from) {
            r.behind_type.entry(*canonical).or_insert(value);
        }
    }
}

/// How a namespace's member is described when a path names it wrongly.
fn member_sort(kind: SymbolKind) -> MemberSort {
    match kind {
        SymbolKind::Fn => MemberSort::Method,
        SymbolKind::Const => MemberSort::Variant,
        _ => MemberSort::AssocType,
    }
}

fn describe_item(item: &Item) -> Option<(&Ident, SymbolKind, Vec<MemberSymbol>)> {
    Some(match &item.kind {
        // Removed by the driver before resolution runs (spec §12.10).
        ItemKind::CfgIf(_) | ItemKind::Events(_) => return None,
        ItemKind::Fn(f) => (&f.name, SymbolKind::Fn, Vec::new()),
        ItemKind::Const(c) => (&c.name, SymbolKind::Const, Vec::new()),
        ItemKind::Static(s) => (&s.name, SymbolKind::Static, Vec::new()),
        ItemKind::Macro(m) => (&m.name, SymbolKind::Macro, Vec::new()),
        ItemKind::Struct(s) => (&s.name, SymbolKind::Struct, struct_members(&s.members)),
        ItemKind::Trait(t) => (&t.name, SymbolKind::Trait, struct_members(&t.items)),
        ItemKind::Union(u) => (
            &u.name,
            SymbolKind::Union,
            u.variants
                .iter()
                .map(|v| MemberSymbol {
                    name: v.name.name.clone(),
                    sort: MemberSort::Variant,
                    // Variants are always as visible as their type (spec §4).
                    vis: Vis::Public,
                    span: v.name.span,
                    takes_self: false,
                })
                // A union's methods are named through it too, `State::initial()` (§7.5).
                .chain(struct_members(&u.methods))
                .collect(),
        ),
        ItemKind::Enum(e) => (
            &e.name,
            SymbolKind::Enum,
            e.variants
                .iter()
                .map(|v| MemberSymbol {
                    name: v.name.name.clone(),
                    sort: MemberSort::Variant,
                    vis: Vis::Public,
                    span: v.name.span,
                    takes_self: false,
                })
                // Its methods too, `Dir::first()` (§7.4), as a union's are.
                .chain(struct_members(&e.methods))
                .collect(),
        ),
        // An `impl` declares nothing nameable: it attaches a trait to a type (spec §7.6).
        ItemKind::Impl(_) | ItemKind::MacroInvocation(_) | ItemKind::Error => return None,
    })
}

fn struct_members(members: &[Member]) -> Vec<MemberSymbol> {
    members
        .iter()
        .filter_map(|m| {
            let (name, sort) = match &m.kind {
                MemberKind::CfgIf(_) => return None,
                MemberKind::Field(f) => (&f.name, MemberSort::Field),
                MemberKind::Fn(f) => (&f.name, MemberSort::Method),
                MemberKind::Ctor(f) => (&f.name, MemberSort::Ctor),
                MemberKind::TypeAlias { name, .. } => (name, MemberSort::AssocType),
                MemberKind::Const(c) => (&c.name, MemberSort::Const),
                // A tie is named only in tie paths, never as a member.
                MemberKind::Tie(_) | MemberKind::Error => return None,
            };
            let takes_self = matches!(&m.kind, MemberKind::Fn(f) if f.self_param.is_some());
            Some(MemberSymbol {
                name: name.name.clone(),
                sort,
                vis: m.vis,
                span: name.span,
                takes_self,
            })
        })
        .collect()
}

/// The note a failed lookup of an imported name carries when the header has the name and
/// the import left it out (T-0015). The resolver and the checker both write it, so they say
/// it alike; a "did you mean" would point away from the cause, so neither adds one then.
pub fn left_out_note(name: &str, reason: &str) -> String {
    format!("`{name}` is in the header, but was left out of the import: {reason}")
}

/// A failed lookup's diagnostic with the note and help of a name the header has and the
/// import left out (T-0015).
pub fn explain_left_out(
    d: dz_diag::Diagnostic,
    name: &str,
    (why, help): (&str, Option<&str>),
) -> dz_diag::Diagnostic {
    let d = d.with_note(left_out_note(name, why));
    match help {
        Some(help) => d.with_help(help),
        None => d,
    }
}

pub use dz_diag::closest;

/// Is an item with visibility `vis`, declared in `owner`, visible from `viewer`?
pub fn visible_from(vis: Vis, owner: ModuleId, viewer: ModuleId) -> bool {
    if owner == viewer {
        // Within a module, `private` and `pub(module)` are the same thing at top level
        // (spec §4) — there is no file-level privacy.
        true
    } else {
        vis == Vis::Public
    }
}
