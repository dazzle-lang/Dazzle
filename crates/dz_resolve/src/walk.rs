//! The resolution walk: imports, then every type and expression in the file.

use std::collections::HashMap;

use dz_ast::*;
use dz_diag::{codes, Diagnostic};
use dz_project::{ModuleId, Workspace};
use dz_span::{FileId, Span};

use crate::{
    closest, visible_from, MemberSort, ParsedFile, Resolution, SymbolId, SymbolKind, BUILTIN_FNS,
    BUILTIN_TYPES, STD_BUILTIN_FNS,
};

/// What a leading path segment turned out to name.
enum Head {
    Local,
    Builtin,
    Module(ModuleId),
    Symbol(SymbolId),
    /// Already reported; stop looking at the rest of the path.
    Unresolved,
}

/// The name an unaliased `import cpp` goes by: its file name without the extension, so
/// `"Jolt/Physics/Body.h"` is `Body` — when that is an identifier.
fn cpp_alias(header: &str) -> Option<String> {
    let file = header.rsplit(['/', '\\']).next()?;
    let stem = file.split('.').next()?;
    let mut chars = stem.chars();
    let first = chars.next()?;
    let ok =
        (first.is_alphabetic() || first == '_') && chars.all(|c| c.is_alphanumeric() || c == '_');
    ok.then(|| stem.to_owned())
}

/// Pass 1b: record what each `struct X : Base` in this file inherits from.
///
/// A base is a path, so this needs the file's imports in scope — which is why it repeats
/// pass 2's first step. Whatever that reports is reported again, for real, by pass 2;
/// `resolve` discards this round's diagnostics.
pub(crate) fn link_bases(r: &mut Resolution, ws: &Workspace, module: ModuleId, pf: &ParsedFile) {
    if !pf.ast.items.iter().any(|i| matches!(&i.kind, ItemKind::Struct(s) if s.base.is_some())) {
        return;
    }
    let mut w = Walker {
        r: &mut *r,
        ws,
        module,
        file: pf.file,
        generic_spans: Vec::new(),
        module_aliases: HashMap::new(),
        unqualified: HashMap::new(),
        scopes: Vec::new(),
        used_imports: Vec::new(),
        imports: Vec::new(),
        exported: None,
        self_methods: Vec::new(),
        parallel_results: Vec::new(),
        assigned: None,
        undeclared: Vec::new(),
        in_a_type: false,
        self_sym: None,
        in_a_length: false,
    };
    w.imports(&pf.ast);
    let links: Vec<(SymbolId, SymbolId)> = pf
        .ast
        .items
        .iter()
        .filter_map(|item| {
            let ItemKind::Struct(s) = &item.kind else { return None };
            let base = s.base.as_ref()?;
            // The struct itself, and then the base: both by the same path rules the
            // checker will use, so the two phases cannot disagree about what `: X` names.
            let own = w.r.lookup_own(module, pf.file, &s.name.name)?;
            let target = w.struct_by_path(base)?;
            Some((own, target))
        })
        .collect();
    for (own, base) in links {
        // A base that is not a struct, or is the type itself, is `dz_check`'s to report
        // (DZ0541). Recording it here anyway would let `members_with_bases` walk into
        // something that is not a struct, so only a real struct is linked.
        if own != base {
            r.symbols[own.0 as usize].base = Some(base);
        }
    }
}

/// Resolve every use in `pf`.
pub(crate) fn resolve_file(r: &mut Resolution, ws: &Workspace, module: ModuleId, pf: &ParsedFile) {
    let mut w = Walker {
        r: &mut *r,
        ws,
        module,
        file: pf.file,
        generic_spans: Vec::new(),
        module_aliases: HashMap::new(),
        unqualified: HashMap::new(),
        scopes: Vec::new(),
        used_imports: Vec::new(),
        imports: Vec::new(),
        exported: None,
        self_methods: Vec::new(),
        parallel_results: Vec::new(),
        assigned: None,
        undeclared: Vec::new(),
        in_a_type: false,
        self_sym: None,
        in_a_length: false,
    };
    w.imports(&pf.ast);
    for item in &pf.ast.items {
        w.item(item);
    }
    w.report_unused_imports();

    let record = crate::FileImports {
        module_aliases: w.module_aliases.iter().map(|(k, (m, _))| (k.clone(), *m)).collect(),
        unqualified: w.unqualified.iter().map(|(k, (s, _))| (k.clone(), *s)).collect(),
    };
    r.imports.insert(pf.file, record);
}

/// The types of one private dependency in a module's public signatures (spec §3.2, DZ0311).
#[derive(Clone, Debug)]
pub(crate) struct Leak {
    /// The module, and the key of the dependency.
    at: (ModuleId, String),
    /// The first declaration with one, and the place in it.
    decl: String,
    file: FileId,
    span: Span,
    types: Vec<String>,
}

/// What `Walker::check_exported` found in a module, once all of its files are walked.
pub(crate) fn report_leaks(r: &mut Resolution) {
    for Leak { at: (_, key), decl, file, span, types } in std::mem::take(&mut r.leaks) {
        let ty = &types[0];
        let names: Vec<String> = types.iter().map(|t| format!("\"{t}\"")).collect();
        let them = if types.len() == 1 { format!("`{ty}`") } else { "them".to_owned() };
        r.diagnostics.push(
            Diagnostic::error(
                codes::PRIVATE_DEPENDENCY_IN_PUBLIC,
                format!("`{decl}` is public, but `{ty}` comes from the private dependency `{key}`"),
            )
            .at(file, span, "modules that use this one cannot name this type")
            .with_help(format!(
                "export it: `export = [{}]` on `{key}` in dazzle.toml makes {them} part of this \
                 module's interface and nothing else of `{key}`; or mark `{key}` `pub = true` to \
                 make all of it part, or use a type of the module's own here (spec §3.2)",
                names.join(", ")
            )),
        );
    }
}

struct Walker<'a, 'w> {
    r: &'a mut Resolution,
    ws: &'w Workspace,
    module: ModuleId,
    file: FileId,
    /// Spans of generic-parameter bindings, so a binding found in scope can be told apart
    /// from a local value of the same name.
    generic_spans: Vec<Span>,
    /// `import engine::render as gfx` → "gfx" → that module.
    module_aliases: HashMap<String, (ModuleId, usize)>,
    /// `import math::{ pow }` → "pow" → that symbol.
    unqualified: HashMap<String, (SymbolId, usize)>,
    /// Innermost scope last. Each holds local binding names.
    scopes: Vec<HashMap<String, Span>>,
    used_imports: Vec<bool>,
    imports: Vec<(String, Span)>,
    /// Set while walking the signature of a declaration other modules can use, to its name:
    /// a type named there must be one they can name too (spec §3.2, DZ0311).
    exported: Option<String>,
    /// The methods of the type whose method is being walked, which are not in scope bare as
    /// its fields are (spec §7.3): a bare call of one gets a hint that says `self.` (T-0305).
    self_methods: Vec<String>,
    /// While a `parallel { … }` block is walked: what each of its earlier lines' `let`s
    /// binds, with the binding's span, and how many scopes were open around the block. A
    /// line naming one is DZ0324, since its result is there only after the block.
    parallel_results: Vec<(String, Span, usize)>,
    /// While what an assignment writes is walked: how it is declared, `let line = …`, which is
    /// what to write where nothing has the name (T-1243).
    assigned: Option<String>,
    /// The names this function assigns with nothing declaring them, said where they are
    /// assigned: a later use is the same mistake.
    undeclared: Vec<String>,
    /// Inside a type, a trait or an `impl`, where `Self` names something (spec §7.3).
    in_a_type: bool,
    /// The struct, union or enum `Self` is there, whose members `Self::name` names. `None` in a
    /// trait, whose functions it names instead, and in an `impl` for a type with no members.
    self_sym: Option<SymbolId>,
    /// Inside the length of an array's type, which is worked out while compiling, so a local
    /// there has no value (spec §5.3, T-1218).
    in_a_length: bool,
}

impl<'a, 'w> Walker<'a, 'w> {
    fn error(&mut self, d: Diagnostic) {
        self.r.diagnostics.push(d);
    }

    // --- imports ----------------------------------------------------------

    /// A file's own imports: `import m::{ A, B }` and `import m as x`, the exceptions to
    /// what the manifest names for every file (spec §3.2).
    fn imports(&mut self, ast: &SourceFileAst) {
        for import in &ast.imports {
            let index = self.imports.len();
            match &import.kind {
                ImportKind::Module { path, alias: Some(alias) } => {
                    let Some(target) = self.find_module(path) else { continue };
                    self.use_key(&path.segments[0].name.name);
                    self.imports.push((alias.name.clone(), import.span));
                    self.used_imports.push(false);
                    self.module_aliases.insert(alias.name.clone(), (target, index));
                }
                ImportKind::Module { path, alias: None } => {
                    let text = path_text(path);
                    let file = self.file;
                    let mut d = Diagnostic::error(
                        codes::IMPORT_FORM_REMOVED,
                        format!("`import {text}` names nothing new"),
                    )
                    .at(file, import.span, "not an import form");
                    d = if self.find_module_quiet(path).is_some() {
                        d.with_help(format!(
                            "`{text}` is already reachable in every file of this module, through \
                             dazzle.toml; remove this line, or write `import {text}::{{ Name }}` \
                             or `import {text} as name` (spec §3.2)"
                        ))
                    } else {
                        d.with_help(format!(
                            "a module's dependencies are listed in its dazzle.toml: \
                             `{} = {{ path = \"…\" }}` under `[dependencies]` (spec §3.2)",
                            last_segment(&text)
                        ))
                    };
                    self.error(d);
                }
                ImportKind::Selective { path, names } => {
                    // `import std::io::{ read_line }`, of a submodule of `std` (spec §14.4).
                    let of = self.submodule_named(path);
                    let target = match of {
                        Some(of) => Some(self.r.symbol(of).module),
                        None => self.find_module(path),
                    };
                    let Some(target) = target else { continue };
                    self.use_key(&path.segments[0].name.name);
                    for n in names {
                        let found = match of {
                            Some(of) => self.r.inner(of, &n.name),
                            None => self.r.lookup(target, &n.name),
                        };
                        let Some(sym) = found else {
                            match of {
                                Some(of) => self.unknown_in_namespace(of, &n.name, n.span),
                                None => self.unknown_member_of_module(target, &n.name, n.span),
                            }
                            continue;
                        };
                        if !self.check_item_visible(sym, n.span) {
                            continue;
                        }
                        let index = self.imports.len();
                        self.imports.push((n.name.clone(), n.span));
                        self.used_imports.push(false);
                        if let Some((prev, _)) = self.unqualified.get(&n.name) {
                            let prev_name = self.r.symbol(*prev).name.clone();
                            let file = self.file;
                            self.error(
                                Diagnostic::error(
                                    codes::AMBIGUOUS_IMPORT,
                                    format!("`{}` is imported more than once", n.name),
                                )
                                .at(
                                    file,
                                    n.span,
                                    format!("`{prev_name}` is already in scope"),
                                ),
                            );
                            // Reported once, as a duplicate — not again as unused.
                            self.used_imports[index] = true;
                            continue;
                        }
                        self.unqualified.insert(n.name.clone(), (sym, index));
                    }
                }
                // A header is named once, in its recipe (spec §15.1).
                ImportKind::Cpp { name, alias, .. } => {
                    let key = alias
                        .as_ref()
                        .map(|a| a.name.clone())
                        .or_else(|| cpp_alias(name))
                        .unwrap_or_else(|| "lib".to_owned());
                    let recipe = cpp_alias(name).unwrap_or_else(|| key.clone());
                    let file = self.file;
                    self.error(
                        Diagnostic::error(
                            codes::IMPORT_FORM_REMOVED,
                            "a C or C++ header is imported in dazzle.toml, not in a source file",
                        )
                        .at(file, import.span, "`import cpp` is no longer the language")
                        .with_help(format!(
                            "name the header in its recipe, `import = [\"{name}\"]` under \
                             `[cpp.libs.{recipe}]`, and depend on it: `{key} = {{ cpp = \
                             \"{recipe}\" }}` under `[dependencies]` (spec §15.1)"
                        )),
                    );
                }
                ImportKind::Error => {}
            }
        }
    }

    /// The module an import's path names: a dependency key of this module (or an alias an
    /// earlier line of this file gave), then each further segment a public dependency of the
    /// one before (spec §3.2). Reported when it names nothing.
    fn find_module(&mut self, path: &Path) -> Option<ModuleId> {
        if let Some(m) = self.find_module_quiet(path) {
            return Some(m);
        }
        let names: Vec<&str> = path.segments.iter().map(|s| s.name.name.as_str()).collect();
        let text = names.join("::");
        let file = self.file;
        // Where the walk stopped, to say which segment is wrong.
        let head = names[0];
        let known: Vec<String> = self.dep_keys();
        let Some(mut at) = self.module_named(head) else {
            let mut d =
                Diagnostic::error(codes::UNKNOWN_MODULE, format!("no module `{head}` in scope"))
                    .at(file, path.segments[0].name.span, "not a dependency of this module");
            d = match closest(head, known.iter().map(String::as_str)) {
                Some(s) => d.did_you_mean(&s),
                None if head == dz_project::STD_MODULE => d.with_help(
                    "list the standard library in dazzle.toml: `std = { open = true }` under \
                     `[dependencies]` (spec §14.4)",
                ),
                None => d.with_help(format!(
                    "add it to `[dependencies]` in this module's dazzle.toml, as `{head} = {{ path \
                     = \"…\" }}` (spec §3.2)"
                )),
            };
            self.error(d);
            return None;
        };
        let mut owner = head.to_owned();
        for seg in &path.segments[1..] {
            let public = self.r.names.get(&at).map(|n| n.public.clone()).unwrap_or_default();
            match public.get(&seg.name.name) {
                Some(next) => {
                    at = *next;
                    owner = seg.name.name.clone();
                }
                None if self.submodule_named(path).is_some() => {
                    let last = &seg.name.name;
                    self.error(
                        Diagnostic::error(
                            codes::UNKNOWN_MODULE,
                            format!("`{text}` cannot be given another name"),
                        )
                        .at(file, seg.name.span, "a module inside the standard library")
                        .with_help(format!(
                            "write `{text}::name`, `{last}::name` where dazzle.toml opens \
                             `std`, or `import {text}::{{ name }}` (spec §14.4)"
                        )),
                    );
                    return None;
                }
                None => {
                    self.error(
                        Diagnostic::error(
                            codes::UNKNOWN_MODULE,
                            format!("no module `{text}` in scope"),
                        )
                        .at(file, seg.name.span, format!("not a public dependency of `{owner}`"))
                        .with_help(format!(
                            "a path reaches only the dependencies `{owner}` marks `pub = true` \
                             (spec §3.2)"
                        )),
                    );
                    return None;
                }
            }
        }
        None
    }

    /// Record that this module went through the dependency key `key`, when it is one — and
    /// not an alias an import line of this file made (spec §3.2).
    fn use_key(&mut self, key: &str) {
        if self.module_aliases.contains_key(key) {
            return;
        }
        if self.r.names.get(&self.module).is_some_and(|n| n.deps.contains_key(key)) {
            self.r.used_deps.insert((self.module, key.to_owned()));
        }
    }

    /// A bare name found in an opened dependency uses every key that opens its module.
    fn use_opened(&mut self, sym: SymbolId) {
        let owner = self.r.symbol(sym).module;
        let keys: Vec<String> = self
            .r
            .names
            .get(&self.module)
            .map(|n| n.deps.iter().filter(|(_, m)| **m == owner).map(|(k, _)| k.clone()).collect())
            .unwrap_or_default();
        for key in keys {
            self.r.used_deps.insert((self.module, key));
        }
    }

    /// The submodule of `std` an import's path names, `std::io` (spec §14.4).
    fn submodule_named(&self, path: &Path) -> Option<SymbolId> {
        let [first, second] = &path.segments[..] else { return None };
        let std = self.module_named(&first.name.name).filter(|m| *m == self.ws.prelude)?;
        let sym = self.r.lookup(std, &second.name.name)?;
        (self.r.symbol(sym).kind == crate::SymbolKind::Namespace).then_some(sym)
    }

    /// [`Walker::find_module`] without the report.
    fn find_module_quiet(&self, path: &Path) -> Option<ModuleId> {
        let first = path.segments.first()?;
        let mut at = self.module_named(&first.name.name)?;
        for seg in &path.segments[1..] {
            at = *self.r.names.get(&at)?.public.get(&seg.name.name)?;
        }
        Some(at)
    }

    /// A module by the name this file writes it with: an alias from an earlier import line,
    /// or a dependency key.
    fn module_named(&self, name: &str) -> Option<ModuleId> {
        if let Some((m, _)) = self.module_aliases.get(name) {
            return Some(*m);
        }
        self.r.names.get(&self.module)?.deps.get(name).copied()
    }

    fn dep_keys(&self) -> Vec<String> {
        let mut keys: Vec<String> = self
            .r
            .names
            .get(&self.module)
            .map(|n| n.deps.keys().cloned().collect())
            .unwrap_or_default();
        keys.extend(self.module_aliases.keys().cloned());
        keys.sort();
        keys
    }

    fn report_unused_imports(&mut self) {
        for (i, used) in self.used_imports.clone().iter().enumerate() {
            if *used {
                continue;
            }
            let (name, span) = self.imports[i].clone();
            let file = self.file;
            self.error(
                Diagnostic::warning(codes::UNUSED_IMPORT, format!("unused import `{name}`"))
                    .at(file, span, "never referred to in this file")
                    .with_help("imports are file-scoped (spec §3.2); remove it or use it"),
            );
        }
    }

    // --- scopes -----------------------------------------------------------

    fn push_scope(&mut self) {
        self.scopes.push(HashMap::new());
    }

    fn pop_scope(&mut self) {
        self.scopes.pop();
    }

    /// Introduce a binding, rejecting a duplicate in the *same* scope (spec §7.1).
    fn bind(&mut self, name: &str, span: Span) {
        if name == "_" {
            return;
        }
        if let Some(scope) = self.scopes.last() {
            if let Some(prev) = scope.get(name).copied() {
                let file = self.file;
                self.error(
                    Diagnostic::error(
                        codes::SHADOWED_BINDING,
                        format!("`{name}` is already bound in this scope"),
                    )
                    .at(file, span, "redeclared here")
                    .with_label(dz_diag::Label::secondary(file, prev, "first bound here"))
                    .with_help(
                        "shadowing is allowed in an inner scope but not in the same one \
                         (spec §7.1)",
                    ),
                );
                return;
            }
        }
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(name.to_owned(), span);
        }
    }

    fn bind_pattern(&mut self, p: &Pat) {
        // `pattern_names` reads the same shapes.
        match &p.kind {
            PatKind::Ident(i) => self.bind(&i.name, i.span),
            PatKind::Tuple(elems) => {
                for e in elems {
                    self.bind_pattern(e);
                }
            }
            PatKind::Wild | PatKind::Error => {}
        }
    }

    /// `imgui::ImGui::Begin` where the manifest's `namespaces` names `ImGui` bare: a hint,
    /// with the key dropped as its fix (spec §15.2, T-0243). Only where the bare name would
    /// reach the same namespace from here, and only for a key from the manifest, not an
    /// import's alias, which a file chose for itself.
    fn hint_lifted_namespace(&mut self, key: &PathSegment, ns: &PathSegment, sym: SymbolId) {
        let name = &ns.name.name;
        if self.r.symbol(sym).kind != crate::SymbolKind::Namespace
            || self.module_aliases.contains_key(&key.name.name)
            || self.is_local(name)
            || self.module_aliases.contains_key(name)
            || self.unqualified.contains_key(name)
            || self.r.lookup_own(self.module, self.file, name).is_some()
        {
            return;
        }
        let names = self.r.names.get(&self.module);
        if names.and_then(|n| n.picks.get(name)) != Some(&sym)
            || names.is_some_and(|n| n.deps.contains_key(name))
        {
            return;
        }
        // A path a macro wrote has its tokens at the invocation (§12), where no edit fits.
        let (k, n) = (key.name.span, ns.name.span);
        if k.end > n.start || !key.generics.is_empty() {
            return;
        }
        let file = self.file;
        let edit = dz_diag::Edit {
            file,
            span: Span::new(k.start as usize, n.start as usize),
            text: String::new(),
        };
        self.error(
            Diagnostic::hint(
                codes::NAMESPACE_WRITTEN_IN_FULL,
                format!("`{}::{name}` can be written `{name}`", key.name.name),
            )
            .at(file, k.to(n), format!("`{name}` is named bare by this module's `namespaces`"))
            .with_help(format!(
                "the manifest lifts the namespace, so `{name}::…` reaches the same declarations \
                 (spec §15.2)"
            ))
            .with_fix(format!("drop `{}::`", key.name.name), vec![edit]),
        );
    }

    fn is_local(&self, name: &str) -> bool {
        self.scopes.iter().rev().any(|s| s.contains_key(name))
    }

    // --- items ------------------------------------------------------------

    fn item(&mut self, item: &Item) {
        let outer = self.in_a_type;
        self.in_a_type |= matches!(
            item.kind,
            ItemKind::Struct(_)
                | ItemKind::Union(_)
                | ItemKind::Enum(_)
                | ItemKind::Trait(_)
                | ItemKind::Impl(_)
        );
        let outer_sym = self.self_sym;
        self.self_sym = match &item.kind {
            ItemKind::Struct(s) => self.r.lookup_own(self.module, self.file, &s.name.name),
            ItemKind::Union(u) => self.r.lookup_own(self.module, self.file, &u.name.name),
            ItemKind::Enum(e) => self.r.lookup_own(self.module, self.file, &e.name.name),
            ItemKind::Impl(i) => match &i.self_ty.kind {
                TypeKind::Path(p) => self.decl_by_path(p).filter(|s| {
                    use crate::SymbolKind::{Enum, Struct, Union};
                    matches!(self.r.symbol(*s).kind, Struct | Union | Enum)
                }),
                _ => None,
            },
            ItemKind::Trait(_) => None,
            _ => outer_sym,
        };
        self.item_inner(item);
        self.in_a_type = outer;
        self.self_sym = outer_sym;
    }

    /// `Self` in a function, a constant or a `static` of the module's own names no type, and was
    /// read as one nothing is known of, with no error (T-0989).
    fn self_type(&mut self, span: Span) {
        if self.in_a_type {
            return;
        }
        let file = self.file;
        self.error(
            Diagnostic::error(codes::UNRESOLVED_NAME, "there is no `Self` here")
                .at(file, span, "not in a type, a trait or an `impl`")
                .with_help("`Self` is the type it is written in (spec §7.3): name the type"),
        );
    }

    fn item_inner(&mut self, item: &Item) {
        // At module level when no scope is open: a declaration inside a body has one.
        let target = match &item.kind {
            ItemKind::Fn(_) if self.scopes.is_empty() => AttrTarget::ModuleFn,
            ItemKind::Fn(_) => AttrTarget::Other("a function inside a body"),
            ItemKind::Static(_) => AttrTarget::Static,
            ItemKind::Struct(_) => AttrTarget::Other("a struct"),
            ItemKind::Union(_) => AttrTarget::Other("a union"),
            ItemKind::Enum(_) => AttrTarget::Other("an enum"),
            ItemKind::Trait(_) => AttrTarget::Other("a trait"),
            ItemKind::Impl(_) => AttrTarget::Other("an implementation"),
            ItemKind::Const(_) => AttrTarget::Other("a constant"),
            _ => AttrTarget::Other("this declaration"),
        };
        if let (ItemKind::Fn(f), AttrTarget::ModuleFn) = (&item.kind, target) {
            self.inline_needs_body(&item.attrs, f);
            self.no_return_gives_nothing(&item.attrs, f);
        }
        self.attributes(&item.attrs, target);
        self.awaiting_review(item);
        match &item.kind {
            // Removed by the driver before resolution runs (spec §12.10).
            ItemKind::CfgIf(_) | ItemKind::Events(_) => {}
            ItemKind::Fn(f) => {
                // How the standard library reaches the operating system: the body is the
                // compiler's C++ (spec §7.2, 18.65). A program's own way out is `import cpp`.
                if f.is_extern && (self.module != self.ws.prelude || !self.scopes.is_empty()) {
                    let file = self.file;
                    let help = if self.module != self.ws.prelude {
                        "to call C or C++, name the library in `dazzle.toml` (spec §15.1)"
                    } else {
                        "an `extern fn` is declared at module level"
                    };
                    self.error(
                        Diagnostic::error(
                            codes::EXTERN_OUTSIDE_STD,
                            format!("`{}` cannot be `extern`", f.name.name),
                        )
                        .at(file, f.name.span, "`extern fn` is for the standard library")
                        .with_help(help),
                    );
                }
                self.exported = (item.vis == Vis::Public).then(|| f.name.name.clone());
                self.function(f, None)
            }
            ItemKind::Const(c) => {
                if let Some(t) = &c.ty {
                    self.exported = (item.vis == Vis::Public).then(|| c.name.name.clone());
                    self.ty(t);
                    self.exported = None;
                }
                self.push_scope();
                self.expr(&c.value);
                self.pop_scope();
            }
            ItemKind::Static(s) => {
                self.exported = (item.vis == Vis::Public).then(|| s.name.name.clone());
                self.ty(&s.ty);
                self.exported = None;
                self.push_scope();
                self.expr(&s.value);
                self.pop_scope();
            }
            ItemKind::Struct(s) => {
                // A type's generic parameters are in scope for its own members.
                self.push_scope();
                self.bind_generics(&s.generics);
                self.bind_assoc_types(&s.members);
                if let Some(b) = &s.base {
                    self.path(b, PathUse::Type);
                }
                let mut fields: Vec<String> = s
                    .members
                    .iter()
                    .filter_map(|m| match &m.kind {
                        MemberKind::Field(f) => Some(f.name.name.clone()),
                        _ => None,
                    })
                    .collect();
                // A base's fields are in scope in the derived type's methods exactly as
                // its own are (spec §7.3). Visibility is the checker's to enforce; the
                // resolver's job is only that the name is not "not found".
                if let Some(sym) = self.r.lookup_own(self.module, self.file, &s.name.name) {
                    if let Some(base) = self.r.symbol(sym).base {
                        for m in self.r.members_with_bases(base) {
                            if m.sort == crate::MemberSort::Field && !fields.contains(&m.name) {
                                fields.push(m.name.clone());
                            }
                        }
                    }
                }
                let owner = (item.vis == Vis::Public).then_some(&s.name.name);
                self.members(&s.members, Some(&fields), owner, &[]);
                self.pop_scope();
            }
            ItemKind::Trait(t) => {
                self.push_scope();
                self.bind_generics(&t.generics);
                self.bind_assoc_types(&t.items);
                // In the trait, an associated type is a parameter as its generic ones are, so
                // `Iter::Item` is a projection on it, as `C::Iter::Item` is on a `C` (§8.5).
                for m in &t.items {
                    if let MemberKind::TypeAlias { name, .. } = &m.kind {
                        self.generic_spans.push(name.span);
                    }
                }
                for b in &t.supertraits {
                    self.path(b, PathUse::Type);
                }
                // A trait has no fields, but its default methods do have a `self` (spec
                // §7.6) — the same scope that binds a struct's fields binds that.
                let owner = (item.vis == Vis::Public).then_some(&t.name.name);
                self.no_return_of_a_trait(&t.items);
                self.members(&t.items, Some(&[]), owner, &[]);
                self.pop_scope();
            }
            ItemKind::Impl(i) => {
                self.push_scope();
                self.bind_generics(&i.generics);
                self.bind_assoc_types(&i.items);
                if let Some(p) = &i.trait_path {
                    self.path(p, PathUse::Type);
                }
                // One that adds to a type nothing declares was told so as its methods were joined
                // to it (`join_methods`).
                if !i.inherent || self.self_sym.is_some() {
                    self.ty(&i.self_ty);
                }
                // An implementation's methods see the type's fields unqualified, as the
                // type's own do (spec §7.3) — all of them in the type's own module, and
                // only the `pub` ones from anywhere else (spec §4, §7.6).
                let fields = self.fields_of_type(&i.self_ty);
                // A struct's own methods, written in an `impl World { … }` block: a bare call
                // to any of the struct's methods means it on `self`, as in its body, and
                // each is as public as it says (spec §7.3, D-0139).
                let (also, owner) = if i.inherent {
                    let named = match &i.self_ty.kind {
                        TypeKind::Path(p) if p.segments.len() == 1 => {
                            self.r.lookup_own(self.module, self.file, &p.segments[0].name.name)
                        }
                        _ => None,
                    };
                    let also: Vec<String> = named
                        .map(|sym| {
                            self.r
                                .symbol(sym)
                                .members
                                .iter()
                                .filter(|m| m.takes_self)
                                .map(|m| m.name.clone())
                                .collect()
                        })
                        .unwrap_or_default();
                    let public = named.filter(|s| self.r.symbol(*s).vis == Vis::Public);
                    (also, public.map(|s| self.r.symbol(s).name.clone()))
                } else {
                    (Vec::new(), None)
                };
                if !i.inherent {
                    self.no_return_of_a_trait(&i.items);
                }
                self.members(&i.items, Some(&fields), owner.as_ref(), &also);
                self.pop_scope();
            }
            ItemKind::Union(u) => {
                self.push_scope();
                self.bind_generics(&u.generics);
                for v in &u.variants {
                    for f in &v.fields {
                        self.field(f);
                    }
                }
                // A union's methods have a `self` and no fields to see bare (spec §7.5).
                let owner = (item.vis == Vis::Public).then_some(&u.name.name);
                self.members(&u.methods, Some(&[]), owner, &[]);
                self.pop_scope();
            }
            ItemKind::Enum(e) => {
                if let Some(b) = &e.backing {
                    self.ty(b);
                }
                for v in &e.variants {
                    if let Some(val) = &v.value {
                        self.push_scope();
                        self.expr(val);
                        self.pop_scope();
                    }
                }
            }
            // A macro's body is tokens, and an invocation is expanded before resolution
            // (spec §12.11).
            ItemKind::Macro(_) | ItemKind::MacroInvocation(_) | ItemKind::Error => {}
        }
    }

    /// The struct an `impl`'s type names, if it names one. Resolution has already reported
    /// a name that does not resolve; this only looks.
    fn struct_of(&self, t: &Type) -> Option<SymbolId> {
        let TypeKind::Path(p) = &t.kind else { return None };
        self.struct_by_path(p)
    }

    /// The struct a type path names, by the same rules `struct_of` uses — the base of a
    /// `struct X : Base` is a bare path rather than a `Type` (spec §7.3).
    fn struct_by_path(&self, p: &Path) -> Option<SymbolId> {
        self.decl_by_path(p).filter(|s| self.r.symbol(*s).kind == crate::SymbolKind::Struct)
    }

    /// The declaration `p` names, quietly: modules, a declaration, then a C++ namespace or
    /// class per segment, `c::q::V`, as [`crate::Resolution::path_item`] walks it (T-1192).
    fn decl_by_path(&self, p: &Path) -> Option<SymbolId> {
        let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
        let first = *names.first()?;
        let module = if names.len() > 1 { self.module_named(first) } else { None };
        let (mut sym, mut used) = match module {
            Some(mut at) => {
                let mut used = 1;
                loop {
                    let name = *names.get(used)?;
                    used += 1;
                    match self.r.lookup(at, name) {
                        Some(sym) => break (sym, used),
                        None => at = *self.r.names.get(&at)?.public.get(name)?,
                    }
                }
            }
            None => (self.decl_by_name(first)?, 1),
        };
        while let Some(name) = names.get(used) {
            sym = self.r.inner(sym, name)?;
            used += 1;
        }
        Some(sym)
    }

    fn decl_by_name(&self, name: &str) -> Option<SymbolId> {
        self.r
            .lookup_own(self.module, self.file, name)
            .or_else(|| self.unqualified.get(name).map(|(s, _)| *s))
            .or_else(|| self.r.names.get(&self.module).and_then(|n| n.picks.get(name)).copied())
            .or_else(|| match self.r.find_opened(self.module, &self.opened_modules(), name) {
                crate::Opened::One(s) => Some(s),
                _ => None,
            })
    }

    fn fields_of_type(&self, t: &Type) -> Vec<String> {
        let Some(sym) = self.struct_of(t) else { return Vec::new() };
        let s = self.r.symbol(sym);
        let own_module = s.module == self.module;
        let mut fields: Vec<String> = s
            .members
            .iter()
            .filter(|m| m.sort == crate::MemberSort::Field)
            .filter(|m| own_module || m.vis == Vis::Public)
            .map(|m| m.name.clone())
            .collect();
        // A base's fields are in scope as the type's own are, in an `impl` block as in the
        // type's body (spec §7.3, T-0610); which of them a method may read is the checker's
        // to judge, as there.
        if let Some(base) = s.base {
            for m in self.r.members_with_bases(base) {
                let shown = own_module || m.vis == Vis::Public;
                if m.sort == crate::MemberSort::Field && shown && !fields.contains(&m.name) {
                    fields.push(m.name.clone());
                }
            }
        }
        fields
    }

    /// A type's members. `owner` is the type's name when other modules can use it, so the
    /// signatures of its public members are held to what they can name (spec §3.2).
    fn members(
        &mut self,
        members: &[Member],
        fields_in_scope: Option<&[String]>,
        owner: Option<&String>,
        also: &[String],
    ) {
        // A trait's items are as public as the trait (spec §4); a struct's are their own.
        let is_trait = fields_in_scope.is_some_and(|f| f.is_empty());
        let outer_methods = std::mem::replace(
            &mut self.self_methods,
            members
                .iter()
                .filter_map(|m| match &m.kind {
                    MemberKind::Fn(f) if f.self_param.is_some() => Some(f.name.name.clone()),
                    _ => None,
                })
                .chain(also.iter().cloned())
                .collect(),
        );
        for m in members {
            // A method copied in from an `impl World { … }` block is walked there, in its
            // own file and through that file's imports (spec §7.3, D-0139).
            if m.file.is_some() {
                continue;
            }
            let target = match &m.kind {
                MemberKind::Field(_) => AttrTarget::Other("a field"),
                MemberKind::Fn(f) => {
                    self.inline_needs_body(&m.attrs, f);
                    self.no_return_gives_nothing(&m.attrs, f);
                    AttrTarget::Method
                }
                MemberKind::Ctor(_) => AttrTarget::Other("a constructor"),
                MemberKind::Const(_) => AttrTarget::Other("an associated constant"),
                _ => AttrTarget::Other("a member"),
            };
            self.attributes(&m.attrs, target);
            let public = owner.is_some() && (is_trait || m.vis == Vis::Public);
            let exported = |name: &str| {
                public.then(|| format!("{}::{name}", owner.map(String::as_str).unwrap_or("")))
            };
            match &m.kind {
                MemberKind::CfgIf(_) => {}
                MemberKind::Field(f) => {
                    self.exported = exported(&f.name.name);
                    self.field(f)
                }
                // A function with no receiver has no `self` whose fields it could see; a
                // constructor is building one, so it does (spec §7.2, §7.3).
                MemberKind::Fn(f) if f.self_param.is_none() => {
                    self.exported = exported(&f.name.name);
                    self.function(f, None)
                }
                MemberKind::Fn(f) | MemberKind::Ctor(f) => {
                    self.exported = exported(&f.name.name);
                    self.function(f, fields_in_scope)
                }
                MemberKind::TypeAlias { ty, .. } => {
                    if let Some(t) = ty {
                        self.ty(t);
                    }
                }
                // Like a module's `const`: no `self`, so the type's fields are not in scope.
                MemberKind::Const(c) => {
                    if let Some(t) = &c.ty {
                        self.ty(t);
                    }
                    self.push_scope();
                    self.expr(&c.value);
                    self.pop_scope();
                }
                // A tie path goes through `.` and names fields, which is the checker's
                // (invariant 9).
                MemberKind::Tie(_) | MemberKind::Error => {}
            }
        }
        self.self_methods = outer_methods;
    }

    /// Bring a declaration's generic parameters into scope as type names.
    fn bind_generics(&mut self, g: &Generics) {
        for p in &g.params {
            self.bind(&p.name.name, p.name.span);
            // Remembered so `T::is_trivially_copyable` is recognised as a type query
            // rather than a path into a module named `T` (spec §5.5).
            self.generic_spans.push(p.name.span);
            for b in &p.bounds {
                self.path(b, PathUse::Type);
            }
            if let Some(d) = &p.default {
                self.ty(d);
            }
        }
    }

    /// Is `name` a generic parameter in scope, as opposed to a local value?
    fn is_type_param(&self, name: &str) -> bool {
        self.scopes
            .iter()
            .rev()
            .find_map(|s| s.get(name))
            .is_some_and(|span| self.generic_spans.contains(span))
    }

    /// An associated type is nameable inside the declaration that has it, whether that
    /// declaration is the trait naming it or the implementer choosing it (spec §8.5).
    fn bind_assoc_types(&mut self, members: &[Member]) {
        for m in members {
            if let MemberKind::TypeAlias { name, .. } = &m.kind {
                self.bind(&name.name, name.span);
            }
        }
    }

    fn field(&mut self, f: &Field) {
        self.ty(&f.ty);
        self.exported = None;
        if let Some(d) = &f.default {
            self.push_scope();
            self.expr(d);
            self.pop_scope();
        }
    }

    fn function(&mut self, f: &FnDecl, fields_in_scope: Option<&[String]>) {
        self.push_scope();
        self.undeclared.clear();

        self.bind_generics(&f.generics);

        // Inside a method, the struct's fields are in scope unqualified (spec §7.3).
        // They go in their own scope so a parameter of the same name shadows the field
        // rather than colliding with it.
        if let Some(fields) = fields_in_scope {
            self.push_scope();
            if let Some(scope) = self.scopes.last_mut() {
                scope.insert("self".to_owned(), Span::DUMMY);
                for field in fields {
                    scope.entry(field.clone()).or_insert(Span::DUMMY);
                }
            }
        }
        self.push_scope();

        // The signature, and only the signature, is what another module sees.
        let exported = self.exported.take();
        for p in &f.params {
            self.exported = exported.clone();
            self.ty(&p.ty);
            self.exported = None;
            if let Some(d) = &p.default {
                self.expr(d);
            }
            self.bind(&p.name.name, p.name.span);
        }
        if let Some(ret) = &f.ret {
            self.exported = exported;
            self.ty(ret);
            self.exported = None;
        }
        // What a constructor gives its base, written before the body (spec §7.3). Whether the path
        // names the base is the checker's to say.
        for a in f.base_init.iter().flat_map(|init| &init.args) {
            self.expr(a);
        }
        if let Some(body) = &f.body {
            self.block(body);
        }
        self.pop_scope(); // parameters
        if fields_in_scope.is_some() {
            self.pop_scope(); // fields
        }
        self.pop_scope(); // generics
    }

    // --- types ------------------------------------------------------------

    fn ty(&mut self, t: &Type) {
        match &t.kind {
            TypeKind::Path(p) => self.path(p, PathUse::Type),
            TypeKind::Optional(i) | TypeKind::Expand(i, None) => self.ty(i),
            TypeKind::Expand(i, Some(per)) => {
                self.ty(i);
                self.ty(per);
            }
            TypeKind::Ptr { inner, .. }
            | TypeKind::OwnPtr { inner, .. }
            | TypeKind::Ref { inner, .. } => self.ty(inner),
            TypeKind::Array { size, elem } => {
                let outer = std::mem::replace(&mut self.in_a_length, true);
                self.expr(size);
                self.in_a_length = outer;
                self.ty(elem);
            }
            TypeKind::Slice { elem, .. } => self.ty(elem),
            TypeKind::Group(inner) => self.ty(inner),
            TypeKind::Tuple(elems) => {
                for e in elems {
                    self.ty(e);
                }
            }
            TypeKind::Fn { params, ret, .. } => {
                for p in params {
                    self.ty(p);
                }
                if let Some(r) = ret {
                    self.ty(r);
                }
            }
            TypeKind::Const(inner) => self.ty(inner),
            TypeKind::SelfType => self.self_type(t.span),
            TypeKind::Error => {}
        }
    }

    // --- statements and expressions ---------------------------------------

    fn block(&mut self, b: &Block) {
        self.push_scope();
        for s in &b.stmts {
            self.stmt(s);
        }
        self.pop_scope();
    }

    /// `parallel { … }` opens no scope: its `let`s bind into the block around it, after the
    /// block, since every call starts before any has finished (spec §22.3, T-0267).
    fn parallel(&mut self, b: &Block) {
        let depth = self.scopes.len();
        let saved = std::mem::take(&mut self.parallel_results);
        let mut lets = Vec::new();
        for s in &b.stmts {
            match &s.kind {
                StmtKind::Let(l) => {
                    if let Some(t) = &l.ty {
                        self.ty(t);
                    }
                    if let Some(init) = &l.init {
                        self.expr(init);
                    }
                    let mut names = Vec::new();
                    pattern_names(&l.pat, &mut names);
                    for (name, span) in names {
                        self.parallel_results.push((name, span, depth));
                    }
                    lets.push(&l.pat);
                }
                _ => self.stmt(s),
            }
        }
        self.parallel_results = saved;
        for pat in lets {
            self.bind_pattern(pat);
        }
    }

    /// A line of a `parallel` block naming an earlier line's result, which no scope opened
    /// since the block binds again: DZ0324. True when reported.
    fn parallel_result_named(&mut self, name: &Ident) -> bool {
        let Some(&(_, bound, depth)) =
            self.parallel_results.iter().rev().find(|(n, ..)| *n == name.name)
        else {
            return false;
        };
        if self.scopes[depth.min(self.scopes.len())..].iter().any(|s| s.contains_key(&name.name)) {
            return false;
        }
        let file = self.file;
        self.error(
            Diagnostic::error(
                codes::PARALLEL_RESULT_USED,
                format!("`{}` is not there until the `parallel` block ends", name.name),
            )
            .at(file, name.span, "another call of the block makes this")
            .with_label(dz_diag::Label::secondary(file, bound, "bound here"))
            .with_help(
                "the calls of `parallel { … }` all start before any has finished, so a \
                 result is bound only after the block; make the call that needs it after \
                 the block (spec §22.3)",
            ),
        );
        true
    }

    fn stmt(&mut self, s: &Stmt) {
        match &s.kind {
            // Expanded or stripped before resolution (spec §12.5, §12.10).
            StmtKind::CfgIf(_) | StmtKind::Macro(_) => {}
            StmtKind::Let(l) => {
                if let Some(t) = &l.ty {
                    self.ty(t);
                }
                // The initialiser is resolved before the binding exists, so
                // `let x = x` refers to an outer `x` rather than to itself.
                if let Some(init) = &l.init {
                    self.expr(init);
                }
                self.bind_pattern(&l.pat);
            }
            StmtKind::Assign { target, value, op } => {
                self.assigned = declaration_of(target, *op);
                let before = self.r.diagnostics.len();
                self.expr(target);
                // `(from, to) = pair()` with no `let` is one mistake, not one for each name.
                if self.assigned.take().is_some() {
                    self.r.diagnostics.truncate(before + 1);
                }
                self.expr(value);
            }
            StmtKind::Expr(e) => self.expr(e),
            StmtKind::While(w) => {
                self.expr(&w.cond);
                self.block(&w.body);
            }
            StmtKind::For(f) => {
                if let Some(n) = &f.at_most {
                    self.expr(n);
                }
                self.expr(&f.iter);
                // The body's is another of the same name and type.
                self.push_scope();
                if let Some(all) = &f.into {
                    self.expr(all);
                    if let ExprKind::Path(name) = &all.kind {
                        name.segments.iter().for_each(|s| self.bind(&s.name.name, all.span));
                    }
                }
                self.push_scope();
                for b in &f.bindings {
                    self.bind_pattern(&b.pat);
                }
                self.block(&f.body);
                self.pop_scope();
                self.pop_scope();
            }
            StmtKind::FieldFor(f) => {
                for b in &f.bounds {
                    self.path(b, PathUse::Type);
                }
                self.ty(&f.ty);
                self.push_scope();
                self.bind(&f.name.name, f.name.span);
                // `f::Type` is a path into the field, not into a module named `f`, as
                // `T::name` is a query of the parameter (spec §13.6).
                self.generic_spans.push(f.name.span);
                self.block(&f.body);
                self.pop_scope();
            }
            StmtKind::Defer(inner) => self.stmt(inner),
            StmtKind::Parallel { at_most, body } => {
                if let Some(n) = at_most {
                    self.expr(n);
                }
                self.parallel(body);
            }
            StmtKind::Profile(p) => {
                self.expr(&p.name);
                self.block(&p.body);
            }
            StmtKind::Item(item) => self.item(item),
            StmtKind::Ignore | StmtKind::Error => {}
        }
    }

    fn expr(&mut self, e: &Expr) {
        match &e.kind {
            ExprKind::Path(p) => self.path(p, PathUse::Value),
            ExprKind::StructLit { path, fields } => {
                self.path(path, PathUse::Type);
                for f in fields {
                    self.expr(&f.value);
                }
            }
            // `.Transition{}` needs the expected type, so it waits for M3.
            ExprKind::DotInfer { init, .. } => {
                if let Some(fields) = init {
                    for f in fields {
                        self.expr(&f.value);
                    }
                }
            }
            // `.{…}`'s type is the one wanted, which the checker knows (D-0175).
            ExprKind::DotLit(fields) => {
                for f in fields {
                    self.expr(&f.value);
                }
            }
            ExprKind::ArrayLit(elems) => {
                for x in elems {
                    self.expr(x);
                }
            }
            ExprKind::Call { callee, args } => {
                self.expr(callee);
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Index { base, index } => {
                self.expr(base);
                self.expr(index);
            }
            // The field name needs the receiver's type (M3); the receiver resolves now.
            ExprKind::Field { base, generics, .. } => {
                self.expr(base);
                // `xs.map<Vec2>(f)` names `Vec2` (spec §8.1).
                for t in generics {
                    self.ty(t);
                }
            }
            ExprKind::Unary { operand, .. } => self.expr(operand),
            ExprKind::Binary { lhs, rhs, .. } => {
                self.expr(lhs);
                self.expr(rhs);
            }
            ExprKind::Type(ty) => self.ty(ty),
            ExprKind::Cast { expr, ty } => {
                self.expr(expr);
                self.ty(ty);
            }
            ExprKind::Range { start, end, .. } => {
                if let Some(s) = start {
                    self.expr(s);
                }
                if let Some(s) = end {
                    self.expr(s);
                }
            }
            ExprKind::Pair { key, value } => {
                self.expr(key);
                self.expr(value);
            }
            ExprKind::Ref { expr, .. }
            | ExprKind::Deref(expr)
            | ExprKind::Move(expr)
            | ExprKind::Named { value: expr, .. } => self.expr(expr),
            ExprKind::Or { expr, clause } => {
                self.expr(expr);
                match clause.as_ref() {
                    OrClause::Value(v) => self.expr(v),
                    OrClause::Block { binding, body } => {
                        self.push_scope();
                        // The error binding is named explicitly or not at all — there is
                        // no implicit `it` in an `or` clause (spec §9.4).
                        if let Some(b) = binding {
                            self.bind(&b.name, b.span);
                        }
                        self.block(body);
                        self.pop_scope();
                    }
                    OrClause::Ignore(_) | OrClause::Unreachable(_) => {}
                }
            }
            ExprKind::Block(b) | ExprKind::Unsafe(b) => self.block(b),
            // A closure's parameters are locals of its body, which also sees the locals
            // around it (spec §7.8).
            ExprKind::Closure(c) => {
                self.push_scope();
                for p in &c.params {
                    if let Some(t) = &p.ty {
                        self.ty(t);
                    }
                    self.bind(&p.name.name, p.name.span);
                }
                if let Some(r) = &c.ret {
                    self.ty(r);
                }
                self.block(&c.body);
                self.pop_scope();
            }
            ExprKind::If(i) => {
                self.expr(&i.cond);
                // `if let x = v`: `x` exists in the `then` block and nowhere else.
                match &i.binding {
                    Some(b) => {
                        self.push_scope();
                        match &b.pat {
                            Some(p) => self.bind_pattern(p),
                            None => self.bind(&b.name.name, b.name.span),
                        }
                        self.block(&i.then);
                        self.pop_scope();
                    }
                    None => self.block(&i.then),
                }
                if let Some(e) = &i.else_branch {
                    self.expr(e);
                }
            }
            ExprKind::Switch(s) => {
                self.expr(&s.subject);
                for arm in &s.arms {
                    self.push_scope();
                    for p in &arm.patterns {
                        match p {
                            CasePat::Variant(v) => {
                                // A second binding of a name in one arm is the checker's
                                // mistake to say: an arm for several variants binds nothing.
                                let bound =
                                    |n: &str| self.scopes.last().is_some_and(|s| s.contains_key(n));
                                match &v.binding {
                                    Some(b) if bound(&b.name) => {}
                                    Some(b) => self.bind(&b.name, b.span),
                                    None => self.use_case_constant(v),
                                }
                            }
                            // `case 1`, `case lib::MAX` — an ordinary expression. A bare
                            // name is a `Variant` whatever it turns out to be, and the
                            // checker resolves it once it knows the subject's type.
                            CasePat::Value(e) => self.expr(e),
                        }
                    }
                    self.block(&arm.body);
                    self.pop_scope();
                }
                for d in s.default.iter().chain(&s.again) {
                    self.block(&d.body);
                }
            }
            ExprKind::Return(v) => {
                if let Some(v) = v {
                    self.expr(v);
                }
            }
            ExprKind::Break { .. } => {}
            ExprKind::Intrinsic { args, .. } => {
                for a in args {
                    self.expr(a);
                }
            }
            ExprKind::Tuple(elems) => {
                for e in elems {
                    self.expr(e);
                }
            }
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Str(_)
            | ExprKind::RawStr(_)
            | ExprKind::Char(_)
            | ExprKind::Bool(_)
            | ExprKind::Null
            | ExprKind::None
            | ExprKind::Continue { .. }
            | ExprKind::MacroCall(_)
            | ExprKind::Error => {}
        }
    }

    // --- paths ------------------------------------------------------------

    fn path(&mut self, p: &Path, use_kind: PathUse) {
        for seg in &p.segments {
            for g in &seg.generics {
                self.ty(g);
            }
        }
        let Some(first) = p.segments.first() else { return };
        if first.name.name == "Self" {
            self.self_type(first.name.span);
            if let (Some(sym), true) = (self.self_sym, p.segments.len() > 1) {
                return self.check_members(sym, &p.segments, 1);
            }
        }

        let head = self.resolve_head(&first.name, use_kind, p.segments.len() > 1);
        match head {
            Head::Local | Head::Builtin | Head::Unresolved => {}
            Head::Module(mut target) => {
                // Further modules first: `rl::shapes::Rectangle` walks the public dependency
                // `shapes` of `rl` (spec §3.2). A declaration of the same name wins.
                let mut at = 1;
                while let Some(seg) = p.segments.get(at) {
                    if self.r.lookup(target, &seg.name.name).is_some() {
                        break;
                    }
                    match self.r.names.get(&target).and_then(|n| n.public.get(&seg.name.name)) {
                        Some(next) => {
                            target = *next;
                            at += 1;
                        }
                        None => break,
                    }
                }
                let Some(second) = p.segments.get(at) else {
                    // A bare module name is not a value; M3 reports the type error.
                    return;
                };
                let Some(sym) = self.r.lookup(target, &second.name.name) else {
                    self.unknown_member_of_module(target, &second.name.name, second.name.span);
                    return;
                };
                if !self.check_item_visible(sym, second.name.span) {
                    return;
                }
                self.check_review(sym, second.name.span);
                if at == 1 {
                    self.hint_lifted_namespace(first, second, sym);
                }
                if use_kind == PathUse::Type {
                    self.check_exported(sym, p.span);
                }
                self.check_members(sym, &p.segments, at + 1);
            }
            Head::Symbol(sym) => {
                self.check_review(sym, first.name.span);
                if use_kind == PathUse::Type {
                    self.check_exported(sym, p.span);
                }
                self.check_members(sym, &p.segments, 1)
            }
        }
    }

    /// Every attribute on a declaration must be one the language has, on a declaration it
    /// applies to, without arguments it does not take, and once (spec §12.8, 18.60).
    fn attributes(&mut self, attrs: &[Attr], target: AttrTarget) {
        /// Described by the specification, not implemented by the compiler: each with where.
        const LATER: &[(&str, &str)] = &[
            ("align", "§12.8"),
            ("packed", "§12.8"),
            ("deprecated", "§12.8"),
            ("derive", "§12"),
            ("raw", "§7.5"),
        ];
        const KNOWN: &[&str] = &[
            "test",
            "bench",
            "thread_local",
            "inline",
            "main_thread",
            "no_heap",
            "no_return",
            "not_inherited",
            "review",
            "flags",
            "export",
        ];
        let file = self.file;
        for (i, a) in attrs.iter().enumerate() {
            let name = a.name.name.as_str();
            if let Some((_, section)) = LATER.iter().find(|(n, _)| *n == name) {
                self.error(
                    Diagnostic::error(
                        codes::ATTRIBUTE_NOT_IMPLEMENTED,
                        format!("`#[{name}]` is not implemented yet"),
                    )
                    .at(file, a.span, "the compiler does not do what this asks")
                    .with_help(format!(
                        "spec {section} describes it, but the compiler does not build it yet; \
                         remove it rather than rely on it"
                    )),
                );
                continue;
            }
            if !KNOWN.contains(&name) {
                let mut d = Diagnostic::error(
                    codes::UNKNOWN_ATTRIBUTE,
                    format!("`#[{name}]` is not an attribute"),
                )
                .at(file, a.span, "unknown attribute");
                d = match (name, closest(name, KNOWN.iter().copied())) {
                    ("cfg", _) => {
                        d.with_help("conditional compilation is `#if FLAG { … }` (spec §12.10)")
                    }
                    (_, Some(s)) => d.with_help(format!("did you mean `#[{s}]`?")),
                    (_, None) => d.with_help(
                        "the attributes are `#[test]`, `#[bench]`, `#[thread_local]`, \
                         `#[inline]`, `#[main_thread]`, `#[no_heap]`, `#[no_return]`, \
                         `#[not_inherited]`, `#[review]`, `#[flags]` and `#[export]` (spec §12.8)",
                    ),
                };
                self.error(d);
                continue;
            }
            if attrs[..i].iter().any(|b| b.name.name == name) {
                self.error(
                    Diagnostic::error(
                        codes::MISPLACED_ATTRIBUTE,
                        format!("`#[{name}]` is written twice"),
                    )
                    .at(file, a.span, "again")
                    .with_help("once says it"),
                );
                continue;
            }
            let (fits, applies_to) = match name {
                "test" | "bench" | "review" | "export" => {
                    (matches!(target, AttrTarget::ModuleFn), "a function at module level")
                }
                "inline" | "no_heap" | "no_return" => (
                    matches!(target, AttrTarget::ModuleFn | AttrTarget::Method),
                    "a function or a method",
                ),
                // A constructor runs code too, and may touch a static (spec §22.5).
                "main_thread" => (
                    matches!(
                        target,
                        AttrTarget::ModuleFn
                            | AttrTarget::Method
                            | AttrTarget::Other("a constructor")
                    ),
                    "a function, a method or a constructor",
                ),
                "not_inherited" => (matches!(target, AttrTarget::Other("a trait")), "a trait"),
                // Any combination of the enum's variants is one of its values (D-0175).
                "flags" => (matches!(target, AttrTarget::Other("an enum")), "an enum"),
                _ => (matches!(target, AttrTarget::Static), "a `static`"),
            };
            if !fits {
                let on = match target {
                    AttrTarget::ModuleFn => "a function",
                    AttrTarget::Method => "a method",
                    AttrTarget::Static => "a static",
                    AttrTarget::Other(what) => what,
                };
                self.error(
                    Diagnostic::error(
                        codes::MISPLACED_ATTRIBUTE,
                        format!("`#[{name}]` does not apply to {on}"),
                    )
                    .at(file, a.span, format!("`#[{name}]` goes on {applies_to}"))
                    .with_help("see the attributes and what they apply to in spec §12.8"),
                );
                continue;
            }
            if name == "review" {
                self.review_marker(a);
                continue;
            }
            if name == "export" {
                self.export_marker(a);
                continue;
            }
            if !a.args.is_empty() {
                self.error(
                    Diagnostic::error(
                        codes::MISPLACED_ATTRIBUTE,
                        format!("`#[{name}]` takes no arguments"),
                    )
                    .at(file, a.span, "unexpected arguments")
                    .with_help(format!("write `#[{name}]` on its own")),
                );
            }
        }
    }

    /// `#[export]`, or `#[export(c)]`, which says the same (spec §15.5): only a library has a
    /// C surface for it to put the function on.
    fn export_marker(&mut self, a: &Attr) {
        let file = self.file;
        let says_c = match a.args.as_slice() {
            [] => true,
            [dz_ast::AttrArg::Ident(i)] => i.name == "c",
            _ => false,
        };
        if !says_c {
            self.error(
                Diagnostic::error(
                    codes::MISPLACED_ATTRIBUTE,
                    "`#[export]` takes nothing, or `c`",
                )
                .at(file, a.span, "unexpected arguments")
                .with_help("a function is exported to C, by its own name: write `#[export]` (spec §15.5)"),
            );
        } else if !self.ws.module(self.module).is_library() {
            self.error(
                Diagnostic::error(
                    codes::MISPLACED_ATTRIBUTE,
                    "`#[export]` is for a library, and this module builds a program",
                )
                .at(file, a.span, "nothing outside a program calls its functions")
                .with_help(
                    "set `output = \"static-lib\"` or `\"shared-lib\"` in `[build]` to build a \
                     library C can link, or remove the attribute (spec §15.5)",
                ),
            );
        }
    }

    /// `#[review("…")]` (D-0173) carries one text, what is to be decided.
    fn review_marker(&mut self, a: &Attr) {
        let file = self.file;
        let text = match a.args.as_slice() {
            [dz_ast::AttrArg::Literal(e)] => match &e.kind {
                dz_ast::ExprKind::Str(s) => Some(s.trim_matches('"').to_owned()),
                _ => None,
            },
            _ => None,
        };
        if text.is_some_and(|t| !t.trim().is_empty()) {
            return;
        }
        self.error(
            Diagnostic::error(codes::MISPLACED_ATTRIBUTE, "`#[review]` says what is to be decided")
                .at(file, a.span, "expected one text")
                .with_help(
                    "write what a reviewer must decide, `#[review(\"`LoadImage` returns an \
                     `Image` with a pointer inside: who frees it?\")]` (spec §12.8)",
                ),
        );
    }

    /// The warning that a function awaits review, at its name, so `dz check` on the module
    /// reads as the list of what is still to review (D-0173). Only to the module's own
    /// author: a program checked with it as a dependency is told at a call, and not of every
    /// function it never calls.
    fn awaiting_review(&mut self, item: &Item) {
        let ItemKind::Fn(f) = &item.kind else { return };
        if self.module != self.ws.root || !item.attrs.iter().any(|a| a.name.name == "review") {
            return;
        }
        let file = self.file;
        self.r.diagnostics.push(
            Diagnostic::warning(codes::AWAITING_REVIEW, format!("`{}` awaits review", f.name.name))
                .at(file, f.name.span, "a program cannot call this yet")
                .with_help(
                    "decide what its `#[review]` asks, make the function safe, and remove the \
                 marker (spec §15.2)",
                ),
        );
    }

    /// A use, from another module, of a function awaiting review (D-0173): refused, with what
    /// is still to be decided. Its own module may use it, as it is being reviewed there.
    fn check_review(&mut self, sym: SymbolId, span: Span) {
        let Some(text) = self.r.reviews.get(&sym) else { return };
        if self.r.symbol(sym).module == self.module {
            return;
        }
        let (name, owner) = {
            let s = self.r.symbol(sym);
            (s.name.clone(), self.ws.module(s.module).name.clone())
        };
        let text = text.clone();
        let file = self.file;
        self.error(
            Diagnostic::error(codes::UNREVIEWED, format!("`{name}` has not been reviewed yet"))
                .at(file, span, text)
                .with_help(format!(
                    "`{owner}` marks it `#[review]`: what makes it safe to call is not decided \
                     yet. Review it there and remove the marker, or call something else \
                     (spec §15.2)"
                )),
        );
    }

    /// `#[inline]` puts a body where every caller can see it (spec §12.8), so a function
    /// with none to put there — a trait method without a default, a body-less `virtual
    /// fn`, an `extern fn` — would take it and do nothing. That is refused, not ignored.
    /// `#[no_return]` promises that a call never comes back, so there is nothing for it to give
    /// (spec §12.8). And the promise is of one body: a `virtual` method's call may reach another.
    fn no_return_gives_nothing(&mut self, attrs: &[Attr], f: &FnDecl) {
        let Some(a) = attrs.iter().find(|a| a.name.name == "no_return") else { return };
        let name = &f.name.name;
        if f.dispatch != dz_ast::Dispatch::Static {
            self.no_return_of_several(a.span);
            return;
        }
        let gives = match &f.ret {
            Some(t) => Some((t.span, "what it would give")),
            None if f.fallible => Some((f.name.span, "it is written `!->`")),
            None => None,
        };
        let Some((span, label)) = gives else { return };
        let file = self.file;
        self.error(
            Diagnostic::error(
                codes::MISPLACED_ATTRIBUTE,
                format!("`{name}` is `#[no_return]`, so it gives nothing back"),
            )
            .at(file, span, label)
            .with_help(
                "leave the result out: a call to a `#[no_return]` function stands wherever a value \
                 is needed, whatever its type, since nothing runs after it (spec §12.8)",
            ),
        );
    }

    fn no_return_of_a_trait(&mut self, items: &[Member]) {
        for m in items.iter().filter(|m| matches!(m.kind, MemberKind::Fn(_))) {
            if let Some(a) = m.attrs.iter().find(|a| a.name.name == "no_return") {
                self.no_return_of_several(a.span);
            }
        }
    }

    fn no_return_of_several(&mut self, at: Span) {
        let file = self.file;
        self.error(
            Diagnostic::error(
                codes::MISPLACED_ATTRIBUTE,
                "`#[no_return]` is for a function that a call always reaches by its own name",
            )
            .at(file, at, "a call to this may run another type's body")
            .with_help(
                "a call through a trait or a base may reach a body that does return: put \
                 `#[no_return]` on a plain function or method, and call that (spec §12.8)",
            ),
        );
    }

    fn inline_needs_body(&mut self, attrs: &[Attr], f: &FnDecl) {
        let Some(a) = attrs.iter().find(|a| a.name.name == "inline") else { return };
        if f.body.is_some() && !f.is_extern {
            return;
        }
        let file = self.file;
        self.error(
            Diagnostic::error(
                codes::MISPLACED_ATTRIBUTE,
                format!("`{}` has no body for `#[inline]` to make visible", f.name.name),
            )
            .at(file, a.span, "`#[inline]` needs a function with a body")
            .with_help("put `#[inline]` on the functions that implement this one"),
        );
    }

    /// A type in the signature of something other modules can use must be one they can
    /// name: this module's own, the standard library's, or a public dependency's
    /// (spec §3.2, DZ0311).
    fn check_exported(&mut self, sym: SymbolId, span: Span) {
        let Some(decl) = self.exported.clone() else { return };
        // An executable has no dependents, so its `pub` is no interface to keep whole.
        if self.ws.module(self.module).build.output == dz_project::OutputKind::Executable {
            return;
        }
        let owner = self.r.symbol(sym).module;
        if owner == self.module || owner == self.ws.prelude {
            return;
        }
        // Everything a dependent can reach: the public dependencies, and theirs.
        let mut reachable: Vec<ModuleId> = Vec::new();
        let mut stack = vec![self.module];
        // What this module, or a public dependency of it, exports (D-0174).
        let exported = |m: ModuleId| self.r.names.get(&m).is_some_and(|n| n.exports(sym));
        if exported(self.module) {
            return;
        }
        while let Some(m) = stack.pop() {
            let public: Vec<ModuleId> = self
                .r
                .names
                .get(&m)
                .map(|n| n.public.values().copied().collect())
                .unwrap_or_default();
            for next in public {
                if !reachable.contains(&next) {
                    reachable.push(next);
                    stack.push(next);
                }
            }
        }
        if reachable.contains(&owner) || reachable.iter().any(|m| exported(*m)) {
            return;
        }
        let key = self
            .ws
            .module(self.module)
            .deps
            .iter()
            .find(|d| d.module == owner)
            .map(|d| d.alias.clone())
            .unwrap_or_else(|| self.ws.module(owner).name.clone());
        // One word in dazzle.toml mends them all, so they are one error, for the first (T-1243).
        let ty = self.r.symbol(sym).name.clone();
        let at = (self.module, key);
        if let Some(leak) = self.r.leaks.iter_mut().find(|l| l.at == at) {
            if !leak.types.contains(&ty) {
                leak.types.push(ty);
            }
            return;
        }
        self.r.leaks.push(Leak { at, decl, file: self.file, span, types: vec![ty] });
    }

    fn opened_modules(&self) -> Vec<ModuleId> {
        self.r.names.get(&self.module).map(|n| n.opened.clone()).unwrap_or_default()
    }

    /// A bare name two opened dependencies both export. Reported where it is used rather
    /// than in the manifest, so a library adding a name breaks only code that writes that
    /// name (spec §3.2).
    fn ambiguous_opened(&mut self, name: &Ident, found: &[SymbolId]) {
        // Each by the key this module reaches it under, so the help is code that works.
        let keys: Vec<String> = found
            .iter()
            .map(|s| {
                let m = self.r.symbol(*s).module;
                self.r
                    .module_spelling(self.file, m)
                    .unwrap_or_else(|| self.ws.module(m).name.clone())
            })
            .collect();
        let paths: Vec<String> = keys.iter().map(|k| format!("`{k}::{}`", name.name)).collect();
        let quoted: Vec<String> = keys.iter().map(|k| format!("`{k}`")).collect();
        let file = self.file;
        self.error(
            Diagnostic::error(
                codes::AMBIGUOUS_NAME,
                format!("`{}` is ambiguous: more than one opened dependency exports it", name.name),
            )
            .at(file, name.span, format!("could be from {}", quoted.join(" or ")))
            .with_help(format!(
                "write {}, or choose one for the module in dazzle.toml with `[names]` \
                 `{} = \"{}\"` (spec §3.2)",
                paths.join(" or "),
                name.name,
                keys[0]
            )),
        );
    }

    fn resolve_head(&mut self, name: &Ident, use_kind: PathUse, qualified: bool) -> Head {
        if !qualified && !self.parallel_results.is_empty() && self.parallel_result_named(name) {
            return Head::Local;
        }
        if !qualified && self.is_local(&name.name) {
            if self.in_a_length {
                self.local_in_a_length(name);
            }
            return Head::Local;
        }
        if let Some((m, idx)) = self.module_aliases.get(&name.name).copied() {
            self.used_imports[idx] = true;
            return Head::Module(m);
        }
        // A dependency key from the manifest (spec §3.2).
        if let Some(m) =
            self.r.names.get(&self.module).and_then(|n| n.deps.get(&name.name)).copied()
        {
            self.use_key(&name.name);
            return Head::Module(m);
        }
        // `T::is_trivially_copyable` — a compile-time query on a generic parameter
        // (spec §5.5). Which queries exist is the checker's business; resolution only has
        // to not mistake `T` for a module.
        if qualified && self.is_type_param(&name.name) {
            return Head::Local;
        }
        if let Some(sym) = self.r.lookup_own(self.module, self.file, &name.name) {
            return Head::Symbol(sym);
        }
        if let Some((sym, idx)) = self.unqualified.get(&name.name).copied() {
            self.used_imports[idx] = true;
            return Head::Symbol(sym);
        }
        if let Some(sym) = self.r.names.get(&self.module).and_then(|n| n.picks.get(&name.name)) {
            return Head::Symbol(*sym);
        }
        if BUILTIN_TYPES.contains(&name.name.as_str())
            || (use_kind == PathUse::Value && BUILTIN_FNS.contains(&name.name.as_str()))
            || (use_kind == PathUse::Value
                && self.module == self.ws.prelude
                && STD_BUILTIN_FNS.contains(&name.name.as_str()))
        {
            return Head::Builtin;
        }
        // Opened dependencies last: everything named explicitly wins, and among themselves
        // none does — two of them exporting the name is an error here (spec §3.2).
        match self.r.find_opened(self.module, &self.opened_modules(), &name.name) {
            crate::Opened::None => {}
            crate::Opened::One(sym) => {
                self.use_opened(sym);
                return Head::Symbol(sym);
            }
            crate::Opened::Ambiguous(found) => {
                self.ambiguous_opened(name, &found);
                return Head::Unresolved;
            }
        }
        // A single-segment name in value position may still be a local from an outer
        // construct the walker does not model yet; anything else is a real error.
        self.unresolved(name, use_kind);
        Head::Unresolved
    }

    /// A bare `case MAX` that may name a constant brought in from another module: the import is
    /// used, whatever the checker makes of the name. It was reported as unused, and taking it
    /// away, as the report says to, broke the program (T-1282).
    fn use_case_constant(&mut self, v: &VariantPat) {
        let is_const = |w: &Self, sym: SymbolId| w.r.symbol(sym).kind == crate::SymbolKind::Const;
        let name = &v.name;
        if let Some(p) = &v.constant {
            let names: Vec<&str> = p.segments.iter().map(|s| s.name.name.as_str()).collect();
            let found = self.r.path_item(self.module, self.file, &names);
            if found.is_some_and(|(sym, _)| is_const(self, sym)) {
                self.path(p, PathUse::Value);
            }
            return;
        }
        if self.is_local(&name.name)
            || self.r.lookup_own(self.module, self.file, &name.name).is_some()
        {
            return;
        }
        if let Some((sym, idx)) = self.unqualified.get(&name.name).copied() {
            self.used_imports[idx] |= is_const(self, sym);
            return;
        }
        let opened = self.opened_modules();
        if let crate::Opened::One(sym) = self.r.find_opened(self.module, &opened, &name.name) {
            if is_const(self, sym) {
                self.use_opened(sym);
            }
        }
    }

    /// `[N]i32` where `N` is a local that hides a constant `N`: the length is refused, as it is
    /// where no constant has the name, never the constant's (T-1218). The checker, which reads a
    /// length with no locals in scope, says the other, so one mistake is one error.
    fn local_in_a_length(&mut self, name: &Ident) {
        let hidden = self.r.path_item(self.module, self.file, &[&name.name]);
        let Some((sym, _)) = hidden else { return };
        if self.r.symbol(sym).kind != crate::SymbolKind::Const {
            return;
        }
        let at = self.scopes.iter().rev().find_map(|s| s.get(&name.name)).copied();
        let file = self.file;
        let mut d = Diagnostic::error(codes::TYPE_MISMATCH, "array length must be a constant").at(
            file,
            name.span,
            "a local, not known while compiling",
        );
        // A field has no place of its own here (`function`).
        if let Some(at) = at.filter(|s| *s != Span::DUMMY) {
            d = d.with_label(dz_diag::Label::secondary(file, at, "bound here"));
        }
        self.error(d.with_help(format!(
            "`{0}` here is what hides the constant `{0}`: give one of them another name \
             (spec §5.3, §7.1)",
            name.name
        )));
    }

    /// `path[from..]`, the members of `sym`, which the segment before them names.
    fn check_members(&mut self, sym: SymbolId, path: &[PathSegment], from: usize) {
        let mut current = sym;
        for seg in &path[from..] {
            let symbol = self.r.symbol(current);
            // A C++ namespace holds declarations, not members: the path goes on through it
            // for as many segments as it has (spec §15.2).
            if symbol.kind == crate::SymbolKind::Namespace {
                match self.r.inner(current, &seg.name.name) {
                    // A submodule of `std` has names of its own (spec §4).
                    Some(id) if !self.check_item_visible(id, seg.name.span) => return,
                    Some(id) => {
                        current = id;
                        continue;
                    }
                    None => {
                        self.unknown_in_namespace(current, &seg.name.name, seg.name.span);
                        return;
                    }
                }
            }
            // A type nested in a C++ class is reached through it, as a namespace's
            // declarations are (T-0360).
            if let Some(id) = self.r.inner(current, &seg.name.name) {
                current = id;
                continue;
            }
            // A header's name for a number answers what the number does, `c::GLint::MAX`, which
            // the checker knows (spec §15.2, D-0239).
            if symbol.kind == crate::SymbolKind::TypeAlias {
                return;
            }
            if !symbol.kind.has_members() {
                let kind = symbol.kind.describe();
                let owner = symbol.name.clone();
                let file = self.file;
                self.error(
                    Diagnostic::error(
                        codes::NO_SUCH_MEMBER,
                        format!("`{owner}` is a {kind} and has no members"),
                    )
                    .at(
                        file,
                        seg.name.span,
                        format!("`{owner}` cannot be used with `::`"),
                    ),
                );
                return;
            }
            // A field is a value's, and no path reaches it: `P::size` is the query whether or
            // not a `P` has a `size`, and `P::zero()` a trait's function.
            let Some(member) = symbol.path_member(&seg.name.name) else {
                // `Vec3::size` — a type answers the §5.5 queries as well as naming its
                // members. A member of the same name wins, which is why this comes second.
                let is_type = matches!(
                    symbol.kind,
                    crate::SymbolKind::Struct | crate::SymbolKind::Union | crate::SymbolKind::Enum
                );
                if is_type && crate::TYPE_QUERIES.contains(&seg.name.name.as_str()) {
                    return;
                }
                // `Small::zero()` may be a trait's function with no receiver, which only the
                // checker can find, by the type's implementations (spec §7.6, D-0123). It
                // reports the name when no trait gives the type one.
                let end = self.ws.layer_end(self.module);
                if is_type && self.r.some_trait_declares(&seg.name.name, end) {
                    return;
                }
                // `Base::method(self)`, which `Base` may have from a base of its own: the
                // checker calls it, or says whose it is (spec §7.3).
                let inherited = symbol.base.is_some_and(|b| {
                    self.r.members_with_bases(b).iter().any(|m| {
                        m.name == seg.name.name
                            && matches!(
                                m.sort,
                                crate::MemberSort::Method | crate::MemberSort::Const
                            )
                    })
                });
                if inherited {
                    return;
                }
                let owner = symbol.name.clone();
                let names: Vec<String> = symbol.members.iter().map(|m| m.name.clone()).collect();
                let suggestion = closest(&seg.name.name, names.iter().map(String::as_str));
                let file = self.file;
                if let Some(field) = symbol.member(&seg.name.name) {
                    if !visible_from(field.vis, symbol.module, self.module) {
                        let field = field.clone();
                        self.private_member(current, &field, seg.name.span);
                        return;
                    }
                    let name = &seg.name.name;
                    let d = Diagnostic::error(
                        codes::NO_SUCH_MEMBER,
                        format!("`{name}` is a field, which `{owner}` has no value of its own for"),
                    )
                    .at(file, seg.name.span, "a field")
                    .with_help(format!(
                        "each value of the type has one: write `x.{name}` for a value `x`, or \
                         `self.{name}` in a method (spec §7.3)"
                    ));
                    self.error(d);
                    return;
                }
                let d = Diagnostic::error(
                    codes::NO_SUCH_MEMBER,
                    format!("`{owner}` has no member `{}`", seg.name.name),
                )
                .at(file, seg.name.span, "not found");
                // As 0.6 had it (D-0283).
                let std = symbol.module == self.ws.prelude;
                if std && (owner.as_str(), seg.name.name.as_str()) == ("Process", "flush") {
                    // After `std::` it is std's `io`, and alone it is what the file calls `io`.
                    let taken = from == 1
                        && (self.is_local("io")
                            || self.module_named("io").is_some()
                            || self.r.lookup_own(self.module, self.file, "io").is_some());
                    let text = if taken { "std::io" } else { "io" }.to_owned();
                    let edit = dz_diag::Edit { file, span: path[from - 1].name.span, text };
                    self.error(
                        d.with_help(
                            "it is `io::flush()` now, or `std::io::flush()` where `std` is not \
                             opened (spec §14.4)",
                        )
                        .with_fix("write `io::flush`", vec![edit]),
                    );
                    return;
                }
                let d = match self.r.cpp_path(current) {
                    Some(cpp) => {
                        let at = crate::LeftOutIn::Class(cpp.to_owned());
                        self.left_out_or(d, at, &seg.name.name, suggestion)
                    }
                    // `Foo::new()`, Rust's and C++'s habit (T-0059).
                    None if seg.name.name == "new" && symbol.kind == crate::SymbolKind::Struct => d
                        .with_help(format!(
                            "Dazzle has no `new`: a struct is made by calling its type, \
                             `{owner}(…)`, which runs its constructor, or with a literal, \
                             `{owner}{{ … }}` (spec §7.3)"
                        )),
                    None => match suggestion {
                        Some(s) => d.did_you_mean(&s),
                        None => d,
                    },
                };
                self.error(d);
                return;
            };

            // A trait's methods are as visible as the trait: they are written without `pub`,
            // and a call `log.write(1)` reaches them wherever the trait is seen, so
            // `Writer::write(&mut log, 1)` must too.
            let member_vis =
                if symbol.kind == crate::SymbolKind::Trait { symbol.vis } else { member.vis };
            if !visible_from(member_vis, symbol.module, self.module) {
                let member = member.clone();
                self.private_member(current, &member, seg.name.span);
                return;
            }

            // Only a nested type could continue the path, and nothing nests yet.
            if member.sort != MemberSort::Variant {
                return;
            }
            current = sym;
        }
    }

    /// `Type::name`, a member of `owner` this module does not see (spec §4).
    fn private_member(&mut self, owner: SymbolId, member: &crate::MemberSymbol, at: Span) {
        let symbol = self.r.symbol(owner);
        let sort = member.sort.describe();
        let d = Diagnostic::error(
            codes::PRIVATE_ITEM,
            format!("{sort} `{}::{}` is private", symbol.name, member.name),
        )
        .at(self.file, at, format!("this {sort} is not public"))
        .with_label(dz_diag::Label::secondary(symbol.file, member.span, "declared here"))
        .with_help(format!(
            "mark it `pub` to export it from module `{}` (spec §4)",
            self.ws.module(symbol.module).name
        ));
        self.error(d);
    }

    /// `ns::nothing`: a C++ namespace, or a submodule of `std`, has no such name.
    fn unknown_in_namespace(&mut self, ns: SymbolId, name: &str, span: Span) {
        let what = self.r.describe(ns);
        let owner = &self.r.symbol(ns).name;
        let names = self.r.symbol(ns).members.iter().map(|m| m.name.as_str());
        let suggestion = closest(name, names);
        let d =
            Diagnostic::error(codes::NO_SUCH_MEMBER, format!("{what} `{owner}` has no `{name}`"))
                .at(self.file, span, format!("not found in this {what}"));
        let d = self.left_out_or(d, crate::LeftOutIn::Namespace(ns), name, suggestion);
        self.error(d);
    }

    fn unknown_member_of_module(&mut self, target: ModuleId, name: &str, span: Span) {
        let module_name = self.ws.module(target).name.clone();
        let candidates: Vec<String> =
            self.r.module_items(target).into_iter().map(|(n, _)| n.to_owned()).collect();
        let suggestion = closest(name, candidates.iter().map(String::as_str));
        let file = self.file;
        let mut d = Diagnostic::error(
            codes::UNRESOLVED_NAME,
            format!("module `{module_name}` has no `{name}`"),
        )
        .at(file, span, "not found in this module");
        // `std::vector<i32>`: C++'s standard library named in Dazzle's (T-0059).
        if let (true, Some(ours)) = (target == self.ws.prelude, cpp_std(name)) {
            d = d.with_help(format!(
                "`std::{name}` is C++'s; Dazzle's standard library has {ours} (spec §14)"
            ));
            self.error(d);
            return;
        }
        d = self.left_out_or(d, crate::LeftOutIn::Module(target), name, suggestion);
        self.error(d);
    }

    /// A failed lookup's note when an imported header has the name and left it out, with
    /// its reason; otherwise its "did you mean", which would point away from that (T-0015).
    fn left_out_or(
        &self,
        d: Diagnostic,
        at: crate::LeftOutIn,
        name: &str,
        suggestion: Option<String>,
    ) -> Diagnostic {
        match (self.r.left_out(at, name), suggestion) {
            (Some(found), _) => crate::explain_left_out(d, name, found),
            (None, Some(s)) => d.did_you_mean(&s),
            (None, None) => d,
        }
    }

    /// How this file writes the public `name` of a submodule of `std`, where one has it.
    fn in_submodule(&self, name: &str) -> Option<String> {
        let mut held: Vec<SymbolId> = self.r.submodules.values().copied().collect();
        held.sort();
        held.dedup();
        let ns = held.into_iter().find(|m| {
            self.r.symbol(*m).members.iter().any(|x| x.name == name && x.vis == Vis::Public)
        })?;
        let own = &self.r.symbol(ns).name;
        let std = self.ws.prelude;
        if self.opened_modules().contains(&std) {
            return Some(format!("{own}::{name}"));
        }
        let key = self.r.names.get(&self.module)?.deps.iter().find(|(_, m)| **m == std)?.0;
        Some(format!("{key}::{own}::{name}"))
    }

    /// Report a leading segment that resolves to nothing.
    fn unresolved(&mut self, name: &Ident, use_kind: PathUse) {
        if use_kind == PathUse::Value && self.undeclared.contains(&name.name) {
            return;
        }
        if self.assigned.is_some() {
            self.undeclared.push(name.name.clone());
        }
        let what = match use_kind {
            PathUse::Type => "type",
            PathUse::Value => "value",
        };

        let mut candidates: Vec<String> =
            self.r.module_items(self.module).into_iter().map(|(n, _)| n.to_owned()).collect();
        candidates.extend(self.module_aliases.keys().cloned());
        candidates.extend(self.unqualified.keys().cloned());
        // An opened module's exports; a private name of the same spelling is noted instead,
        // since suggesting the very name that was written would help nobody.
        let mut hidden_in: Option<String> = None;
        for m in &self.opened_modules() {
            for (item, id) in self.r.module_items(*m) {
                let s = self.r.symbol(id);
                if visible_from(s.vis, s.module, self.module) {
                    candidates.push(item.to_owned());
                } else if item == name.name {
                    hidden_in = Some(self.ws.module(*m).name.clone());
                }
            }
        }
        candidates.extend(self.scopes.iter().flat_map(|s| s.keys().cloned()));
        if use_kind == PathUse::Type {
            candidates.extend(BUILTIN_TYPES.iter().map(|s| (*s).to_owned()));
        } else {
            candidates.extend(BUILTIN_FNS.iter().map(|s| (*s).to_owned()));
        }
        // Only a variable is assigned, so a trait or a constant near by was not meant (T-1243).
        if self.assigned.is_some() {
            // One letter is near every other.
            candidates = if name.name.len() > 2 { self.variables() } else { Vec::new() };
        }
        let suggestion = closest(&name.name, candidates.iter().map(String::as_str));

        // A dependency that exports it, but is not opened — or, for the standard library, not
        // listed at all — says how to reach it rather than guessing at a spelling (spec §3.2).
        let mut in_dep: Option<(String, bool)> = None;
        for d in &self.ws.module(self.module).deps {
            let Some(id) = self.r.lookup(d.module, &name.name) else { continue };
            let s = self.r.symbol(id);
            if visible_from(s.vis, s.module, self.module) {
                in_dep = Some((d.alias.clone(), d.implicit));
                break;
            }
        }

        let file = self.file;
        let mut d = Diagnostic::error(
            codes::UNRESOLVED_NAME,
            format!("cannot find {what} `{}` in this scope", name.name),
        )
        .at(file, name.span, "not found");
        let elsewhere = self.ws.imported_for(self.module, &name.name);
        d = match (in_dep, suggestion) {
            // A header only another target imports (spec §15.1, T-1098).
            _ if !elsewhere.is_empty() => {
                let flags: Vec<String> =
                    elsewhere.iter().map(|os| format!("OS_{}", os.to_uppercase())).collect();
                d.with_help(format!(
                    "its recipe imports a header for another target only: name `{}` under `#if \
                     {}` (spec §12.10, §15.1)",
                    name.name,
                    flags.join(" || ")
                ))
            }
            // `println("…")` as it was spelled before formatting became a macro.
            _ if use_kind == PathUse::Value && FORMAT_MACROS.contains(&name.name.as_str()) => d
                .with_help(format!(
                    "formatting is a macro, so its string is checked where it is written: \
                     `{}!(\"…\", …)` (spec §12.9)",
                    name.name
                )),
            // `sqrt(x)` and `exit(1)`, as C has them.
            _ if use_kind == PathUse::Value && c_function(&name.name).is_some() => {
                d.with_help(c_function(&name.name).unwrap_or_default())
            }
            // Reflection as it was spelled before r168.
            _ if removed_reflection(&name.name).is_some() => {
                d.with_help(removed_reflection(&name.name).unwrap_or_default())
            }
            (Some((_, true)), _) => d.with_help(format!(
                "`{}` is in the standard library, which this module's dazzle.toml does not \
                 list: add `std = {{ open = true }}` under `[dependencies]` (spec §14.4)",
                name.name
            )),
            (Some((key, false)), _) => d.with_help(format!(
                "write `{key}::{}`, or give `{key}` `open = true` in dazzle.toml to write it \
                 bare (spec §3.2)",
                name.name
            )),
            // The allocators a program could once name (T-0159).
            _ if hidden_in.as_deref() == Some("std")
                && matches!(name.name.as_str(), "Allocator" | "Allocators") =>
            {
                d.with_help(
                    "the heap and its allocators are the standard library's own: the compiler \
                     places a program's values (spec §14.6), and a container of a program's \
                     own takes raw memory from C, importing `malloc` and `free` from \
                     `stdlib.h` with a recipe (spec §14, §15.1)",
                )
            }
            // `read_line()`, which is `io`'s (spec §14.4).
            _ if self.in_submodule(&name.name).is_some() => {
                let path = self.in_submodule(&name.name).unwrap_or_default();
                d.with_help(format!("write `{path}` (spec §14.4)"))
            }
            _ if hidden_in.is_some() => d.with_help(format!(
                "module `{}` has a `{}`, but it is not `pub`, so opening the dependency does \
                 not bring it in (spec §3.2, §4)",
                hidden_in.unwrap_or_default(),
                name.name
            )),
            // A method of the type whose method this is: fields are in scope bare, methods are
            // not (spec §7.3), so `bump()` is `self.bump()` (T-0305).
            _ if use_kind == PathUse::Value
                && self.self_methods.contains(&name.name)
                && self.scopes.iter().any(|s| s.contains_key("self")) =>
            {
                d.with_help(format!(
                    "`{}` is a method of this type: a method is called on `self`, \
                     `self.{}(…)`, though its fields are in scope bare (spec §7.3)",
                    name.name, name.name
                ))
                .with_fix(
                    format!("write `self.{}`", name.name),
                    vec![dz_diag::Edit {
                        file,
                        span: dz_span::Span::new(
                            name.span.start as usize,
                            name.span.start as usize,
                        ),
                        text: "self.".to_owned(),
                    }],
                )
            }
            // `Result`, `Vec`, `nullptr`, `None`: a habit from Rust or C++ (T-0059).
            _ if habit(&name.name, use_kind).is_some() => {
                let (help, word) = habit(&name.name, use_kind).unwrap_or_default();
                let d = d.with_help(help);
                let edit = |word: &str| {
                    vec![dz_diag::Edit { file, span: name.span, text: word.to_owned() }]
                };
                // `None` is `none` whatever was meant; a `Vec` may have meant a `Vec3`.
                match word {
                    Some("none") => d.with_fix("write `none`", edit("none")),
                    Some(word) => d.with_suggestion(format!("write `{word}`"), edit(word)),
                    None => d,
                }
            }
            (None, Some(s)) => d.did_you_mean(&s),
            (None, None) if self.assigned.is_some() => {
                let written = self.assigned.clone().unwrap_or_default();
                d.with_help(format!(
                    "declare it first: `{written}` (spec §11.1); `=` alone writes to a variable that exists"
                ))
            }
            (None, None) => d.with_help(
                "declare it in this module, or list the module that exports it in dazzle.toml \
                 (spec §3.2)",
            ),
        };
        self.error(d);
    }

    /// What an assignment can name: the locals and fields in scope, and the module's statics.
    fn variables(&self) -> Vec<String> {
        let locals = self
            .scopes
            .iter()
            .flatten()
            .filter(|(_, span)| !self.generic_spans.contains(span))
            .map(|(n, _)| n.clone());
        let statics = self
            .r
            .module_items(self.module)
            .into_iter()
            .filter(|(_, id)| self.r.symbol(*id).kind == SymbolKind::Static)
            .map(|(n, _)| n.to_owned());
        locals.chain(statics).collect()
    }

    fn check_item_visible(&mut self, sym: SymbolId, span: Span) -> bool {
        let symbol = self.r.symbol(sym);
        if visible_from(symbol.vis, symbol.module, self.module) {
            return true;
        }
        let name = symbol.name.clone();
        let kind = symbol.kind.describe();
        let decl_file = symbol.file;
        let decl_span = symbol.span;
        let owner_module = self.ws.module(symbol.module).name.clone();
        let file = self.file;
        let event = self.r.lookup(symbol.module, &format!("{}{name}", dz_ast::EVENT));
        if event.is_some_and(|e| self.r.symbol(e).span == decl_span) {
            let message = format!("`{name}` is an event of `{owner_module}`, which calls it");
            self.error(
                Diagnostic::error(codes::PRIVATE_ITEM, message)
                    .at(file, span, "a program handles it")
                    .with_label(dz_diag::Label::secondary(decl_file, decl_span, "declared here"))
                    .with_help(format!(
                        "write its handler, `on {owner_module}::{name}(…)`; to run the library's \
                         events, call `{owner_module}::tick(state)` (spec §3.1)"
                    )),
            );
            return false;
        }
        self.error(
            Diagnostic::error(codes::PRIVATE_ITEM, format!("{kind} `{name}` is private"))
                .at(file, span, format!("not exported from module `{owner_module}`"))
                .with_label(dz_diag::Label::secondary(decl_file, decl_span, "declared here"))
                .with_help("add `pub` to the declaration to export it (spec §4)"),
        );
        false
    }
}

/// What an attribute is written on, as far as which attributes fit (spec §12.8).
#[derive(Clone, Copy)]
enum AttrTarget {
    ModuleFn,
    /// A method of a struct, a union, a trait or an implementation.
    Method,
    Static,
    /// Anything else, described for a message.
    Other(&'static str),
}

/// The declaration to write where `target` is assigned and nothing has its name: of a name, or
/// of a tuple of names. Of any other target, nothing.
fn declaration_of(target: &Expr, op: AssignOp) -> Option<String> {
    let name = |e: &Expr| match &e.kind {
        ExprKind::Path(p) if p.segments.len() == 1 => Some(p.segments[0].name.name.clone()),
        _ => None,
    };
    let names = match &target.kind {
        ExprKind::Tuple(parts) => {
            format!("({})", parts.iter().map(name).collect::<Option<Vec<_>>>()?.join(", "))
        }
        _ => name(target)?,
    };
    // `n += 1` changes what it was before.
    let word = if op == AssignOp::Assign { "let" } else { "let mut" };
    Some(format!("{word} {names} = …"))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum PathUse {
    Type,
    Value,
}

fn path_text(p: &Path) -> String {
    p.segments.iter().map(|s| s.name.name.as_str()).collect::<Vec<_>>().join("::")
}

fn last_segment(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

/// What to write instead of a name reflection had before r168 (spec §13.1).
/// A name from Rust or C++ that Dazzle spells otherwise, with what to write, and the word
/// that replaces it where the respelling is the whole of the fix (T-0059). Only for a name
/// nothing in scope declares: a program may well have its own `Result`.
fn habit(name: &str, use_kind: PathUse) -> Option<(&'static str, Option<&'static str>)> {
    Some(match (name, use_kind) {
        ("Result", _) => (
            "Dazzle has no `Result`: a function that can fail is written `fn f() !-> T`, gives \
             `error(\"…\")` when it does, and its caller writes `or` after the call (spec §9)",
            None,
        ),
        ("Option", _) => (
            "Rust's `Option<T>` is written `T?` in Dazzle, empty when it is `none` (spec §9)",
            None,
        ),
        ("Vec", _) => (
            "a growable array is `List<T>` in Dazzle: `let mut xs = List<i32>()` (spec §14)",
            Some("List"),
        ),
        ("nullptr" | "NULL", PathUse::Value) => (
            "a pointer `^T` that points at nothing is `null`, and an optional `T?` that holds \
             nothing is `none` (spec §5.2, §9)",
            None,
        ),
        ("None", PathUse::Value) => (
            "Rust's `None` is `none` in Dazzle, an optional that holds nothing (spec §9)",
            Some("none"),
        ),
        ("Some" | "Ok", PathUse::Value) => (
            "a function returning `T?` or `!-> T` returns a plain `T` for success, with no \
             wrapping: `return x` (spec §9.1)",
            None,
        ),
        ("Err", PathUse::Value) => {
            ("a function marked `!-> T` fails with `return error(\"…\")` (spec §9.1)", None)
        }
        // Not `Drop`, the trait, which is the nearest name (T-1099).
        ("drop", PathUse::Value) => (
            "`let _ = x` ends a value there and then, with no function for it; so does the end of \
             the block it is in, `{ let lock = … }` (spec §6.5)",
            None,
        ),
        _ => return None,
    })
}

/// What Dazzle's `std` has where C++'s has `name`.
fn cpp_std(name: &str) -> Option<&'static str> {
    Some(match name {
        "vector" => "`List<T>`",
        "string" | "string_view" => "`String`, and `&str` to view text",
        "map" | "unordered_map" => "`HashMap<K, V>`",
        "set" | "unordered_set" => "`HashSet<T>`",
        "unique_ptr" => "`Box<T>`",
        "shared_ptr" => "`Rc<T>`",
        "optional" => "`T?`, an optional, in the language itself",
        "cout" | "cerr" | "endl" | "printf" => "`println!(\"{}\", x)`",
        _ => return None,
    })
}

/// What `std` has for a function that is a bare name in C and other languages (T-1551).
fn c_function(name: &str) -> Option<&'static str> {
    Some(match name {
        "sqrt" | "pow" | "abs" | "min" | "max" | "sin" | "cos" | "tan" | "floor" | "ceil"
        | "round" | "exp" | "log" => {
            "what is done to a number is a method of it: `x.sqrt()`, `a.min(b)` (spec §14.4)"
        }
        "exit" => "write `Process::exit(1)` (spec §14.4)",
        "sleep" => "write `Time::sleep(Duration::from_millis(16))` (spec §14.4)",
        _ => return None,
    })
}

fn removed_reflection(name: &str) -> Option<&'static str> {
    match name {
        "typeid_of" | "typeinfo_of" => Some("`typeof<T>()` gives `T`'s `Type` (spec §13.1)"),
        "typeinfo" => Some("a `Type` answers for itself: `t.name()`, `t.fields()` (spec §13.1)"),
        "TypeId" | "TypeInfo" => Some("`Type` replaced it, from `typeof<T>()` (spec §13.1)"),
        _ => None,
    }
}

/// The names a `let` pattern binds, with their spans, as `bind_pattern` binds them.
fn pattern_names(p: &Pat, out: &mut Vec<(String, Span)>) {
    match &p.kind {
        PatKind::Ident(i) if i.name != "_" => out.push((i.name.clone(), i.span)),
        PatKind::Tuple(elems) => {
            for e in elems {
                pattern_names(e, out);
            }
        }
        _ => {}
    }
}
