//! A module's declarations as signatures with their docs: what `dz api` prints (T-0061).
//!
//! It quotes what hover quotes. A Dazzle declaration is its source up to its body, and an
//! imported C or C++ one is rebuilt from the types the checker gave it (spec §15.2). A
//! type's methods are those [`Query::methods_of`] finds for completion and hover: its own,
//! its `impl`s' and the traits' defaults, so `str` and `List` list what can be called on
//! them wherever it was written.

use super::*;

/// One module as the project sees it.
#[derive(Debug)]
pub struct ApiModule {
    /// What the project writes before `::`: its dependency key, or its own module's name.
    pub key: String,
    /// The project's own module, whose private declarations are listed too.
    pub own: bool,
    /// An imported C or C++ header.
    pub foreign: bool,
    pub items: Vec<ApiItem>,
    /// What an imported header has and the import left out, in the header's order: the
    /// path below the module a program would write, `ui::Panel::draw` or `ui::Panel.items`,
    /// and why (T-0015).
    pub left_out: Vec<(String, String)>,
}

#[derive(Debug)]
pub struct ApiItem {
    pub name: String,
    /// `None` for an imported declaration, and for a type the language provides (`str`),
    /// which only has methods.
    pub kind: Option<DeclKind>,
    /// The signature, without the body.
    pub header: String,
    pub docs: String,
    /// Where it is declared, when it is declared in a file a person can open.
    pub at: Option<(FileId, Span)>,
    /// Fields, variants, constants, constructors and methods.
    pub members: Vec<ApiItem>,
    /// The traits it implements, by name.
    pub traits: Vec<String>,
    /// An imported class's members the import left out, by name, and why (T-0015).
    pub left_out: Vec<(String, String)>,
}

/// Every module of an analysed project, the project's own first. Empty when there is
/// nothing to read them from.
pub fn api_modules(a: &Analysis) -> Vec<ApiModule> {
    let Some(q) = Query::new(a) else { return Vec::new() };
    let Some(ws) = a.ws.as_ref() else { return Vec::new() };
    let symbols: HashMap<(FileId, Span), SymbolId> = q
        .res
        .symbols
        .iter()
        .enumerate()
        .map(|(i, s)| ((s.file, s.span), SymbolId(i as u32)))
        .collect();
    let root = ws.module(ws.root);
    // The headers `std` imports are how it is written, not something a project calls,
    // unless the project imports one itself.
    let inside = &ws.module(ws.prelude).deps;
    let mut out = Vec::new();
    for m in ws.modules() {
        let of_std = m.foreign.is_some() && inside.iter().any(|d| d.module == m.id);
        if of_std && !root.deps.iter().any(|d| d.module == m.id) {
            continue;
        }
        let key = match root.deps.iter().find(|d| d.module == m.id) {
            Some(d) => d.alias.clone(),
            None => m.name.clone(),
        };
        let own = m.id == ws.root;
        let items = match &m.foreign {
            Some(f) => q.foreign_items(m.id, &f.header),
            None => q.dazzle_items(m.id, own, &symbols),
        };
        let left_out: Vec<(String, String)> = match &m.foreign {
            Some(f) => f
                .header
                .skipped
                .iter()
                .map(|s| {
                    let mut path = s.scope.join("::");
                    if !path.is_empty() {
                        path.push_str("::");
                    }
                    path.push_str(&s.name);
                    (path, s.reason.clone())
                })
                .collect(),
            None => Vec::new(),
        };
        if !items.is_empty() || !left_out.is_empty() {
            out.push(ApiModule { key, own, foreign: m.foreign.is_some(), items, left_out });
        }
    }
    out.sort_by_key(|m| (!m.own, m.key.clone()));
    out
}

/// Whether another module may name it. `with_vis` has put the visibility on every header.
fn public(d: &Decl) -> bool {
    d.header.starts_with("pub ") || (d.header.starts_with(dz_ast::EVENT) && !d.name.contains(' '))
}

fn item(file: FileId, d: &Decl) -> ApiItem {
    ApiItem {
        name: d.name.clone(),
        kind: Some(d.kind),
        header: d.header.clone(),
        docs: d.docs.clone(),
        at: Some((file, d.name_span)),
        members: Vec::new(),
        traits: Vec::new(),
        left_out: Vec::new(),
    }
}

/// The traits the language gives its own types with no `impl` written. The operator traits are left
/// out: an operator is written as one, `a + b`.
pub(super) const GIVEN: &[&str] = &["Number", "Integer", "Float", "Eq", "Ord", "Hash"];

impl Query<'_> {
    fn dazzle_items(
        &self,
        module: ModuleId,
        own: bool,
        symbols: &HashMap<(FileId, Span), SymbolId>,
    ) -> Vec<ApiItem> {
        let mut files: Vec<FileId> =
            self.a.files.get(&module).into_iter().flatten().map(|f| f.file).collect();
        files.sort();
        let mut out = Vec::new();
        for &file in &files {
            for d in self.decls(file).iter() {
                if d.kind == DeclKind::Impl || !(own || public(d)) {
                    continue;
                }
                let mut it = item(file, d);
                // By its path, as a header's of a C++ namespace is: `io::read_line`.
                if let Some(of) = self.res.submodules.get(&file) {
                    it.name = format!("{}::{}", self.res.symbol(*of).name, it.name);
                }
                // A trait's members and a type's variants are public as it is.
                let all = own || d.kind == DeclKind::Trait;
                for c in &d.children {
                    let shown = all || public(c) || c.kind == DeclKind::Variant;
                    if shown && c.kind != DeclKind::Method {
                        it.members.push(item(file, c));
                    }
                }
                match symbols.get(&(file, d.name_span)) {
                    Some(&sym) if d.kind != DeclKind::Trait => {
                        it.members.extend(self.callable(sym, own));
                        it.traits = self.implemented(sym);
                    }
                    _ => it.members.extend(
                        d.children
                            .iter()
                            .filter(|c| c.kind == DeclKind::Method && (all || public(c)))
                            .map(|c| item(file, c)),
                    ),
                }
                out.push(it);
            }
        }
        out.extend(self.builtin_items(&files));
        out
    }

    /// The methods of a type: [`Query::methods_of`], one entry to a name and signature, a
    /// trait's declaration giving way to the implementation of the same name.
    pub(super) fn callable(&self, owner: SymbolId, own: bool) -> Vec<ApiItem> {
        let mut out: Vec<ApiItem> = Vec::new();
        for (file, d) in self.methods_of(owner).iter().cloned() {
            let decls = self.outline(file);
            let parent = decls.named(d.name_span, index::has_a_name).and_then(|(_, p)| p);
            let in_trait = parent.is_some_and(|p| p.kind == DeclKind::Trait);
            let of_trait =
                parent.is_some_and(|p| p.kind == DeclKind::Impl && p.impl_trait.is_some());
            // What a trait asks for is as public as the trait; the type's own methods, those of an
            // `impl World { … }` too, say whether they are (spec §4).
            if !own && !in_trait && !of_trait && !public(&d) {
                continue;
            }
            // `drop` is run by the language and never written as a call (spec §6.6).
            if d.name == "drop" {
                continue;
            }
            let known = out.iter().any(|o| o.name == d.name && (in_trait || o.header == d.header));
            if !known {
                out.push(item(file, &d));
            }
        }
        out
    }

    fn implemented(&self, owner: SymbolId) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for imp in self.table.map(|t| t.impls()).unwrap_or_default() {
            if matches!(imp.self_ty, Ty::Named { sym, .. } if sym == owner) {
                let name = self.res.symbol(imp.trait_ref.trait_sym).name.clone();
                if !out.contains(&name) && !name.starts_with(dz_ast::EVENT) {
                    out.push(name);
                }
            }
        }
        out.sort();
        out
    }

    /// `str`, `i32`: types with no declaration, whose methods the `impl`s in `files` give,
    /// and the traits declared in `files` that the language gives them with no `impl`:
    /// `f32`'s `sin` is `Float`'s (T-0414).
    fn builtin_items(&self, files: &[FileId]) -> Vec<ApiItem> {
        let mut out: Vec<ApiItem> = Vec::new();
        let entry =
            |out: &mut Vec<ApiItem>, name: &str| match out.iter().position(|i| i.name == name) {
                Some(at) => at,
                None => {
                    out.push(ApiItem {
                        name: name.to_owned(),
                        kind: None,
                        header: format!("{name}  // built into the language"),
                        docs: String::new(),
                        at: None,
                        members: Vec::new(),
                        traits: Vec::new(),
                        left_out: Vec::new(),
                    });
                    out.len() - 1
                }
            };
        for &trait_name in GIVEN {
            let Some(trait_sym) = self.table.and_then(|t| t.prelude_trait_named(trait_name)) else {
                continue;
            };
            let Some((file, decl)) = self.decl_of(trait_sym) else { continue };
            if !files.contains(&file) {
                continue;
            }
            for &name in BUILTIN_TYPES {
                if !dz_check::language_implements(name, trait_name) {
                    continue;
                }
                let at = entry(&mut out, name);
                let it = &mut out[at];
                it.traits.push(trait_name.to_owned());
                for d in &decl.children {
                    if d.kind == DeclKind::Method && !it.members.iter().any(|m| m.name == d.name) {
                        it.members.push(item(file, d));
                    }
                }
            }
        }
        for imp in self.table.map(|t| t.impls()).unwrap_or_default() {
            if !files.contains(&imp.file) || matches!(imp.self_ty, Ty::Named { .. } | Ty::Param(_))
            {
                continue;
            }
            // `impl Text for &str` is `str`'s.
            let written = type_name(self.res, &imp.self_ty);
            let name = written.trim_start_matches(['&', '^']).trim_start_matches("mut ").to_owned();
            if !BUILTIN_TYPES.contains(&name.as_str()) {
                continue;
            }
            let Some(block) = self.impl_decl(imp) else { continue };
            let trait_sym = imp.trait_ref.trait_sym;
            let trait_name = self.res.symbol(trait_sym).name.clone();
            let at = entry(&mut out, &name);
            let it = &mut out[at];
            if !it.traits.contains(&trait_name) {
                it.traits.push(trait_name);
            }
            let written = block.children.iter().map(|c| (imp.file, c.clone()));
            let defaults = self
                .decl_of(trait_sym)
                .into_iter()
                .flat_map(|(f, t)| t.children.into_iter().map(move |c| (f, c)).collect::<Vec<_>>());
            for (file, d) in written.chain(defaults) {
                if d.kind == DeclKind::Method
                    && d.name != "drop"
                    && !it.members.iter().any(|m| m.name == d.name)
                {
                    it.members.push(item(file, &d));
                }
            }
        }
        for it in &mut out {
            it.traits.sort();
        }
        out
    }

    /// An imported header's declarations, as Dazzle names and types them (spec §15.2).
    fn foreign_items(
        &self,
        module: ModuleId,
        header: &dz_project::cppimport::Header,
    ) -> Vec<ApiItem> {
        let mut out = Vec::new();
        for (i, symbol) in self.res.symbols.iter().enumerate() {
            if symbol.module != module {
                continue;
            }
            let id = SymbolId(i as u32);
            let Some((head, docs, _, _)) = self.foreign_decl(id) else { continue };
            let mut members = Vec::new();
            if let Some(sig) = self.table.and_then(|t| t.methods_sig(id)) {
                let member = |name: &str, kind, header| ApiItem {
                    name: name.to_owned(),
                    kind: Some(kind),
                    header,
                    docs: String::new(),
                    at: None,
                    members: Vec::new(),
                    traits: Vec::new(),
                    left_out: Vec::new(),
                };
                for key in &sig.method_keys {
                    let Some(m) = sig.methods.get(key) else { continue };
                    let name = ident_prefix(key);
                    // The receiver written as a Dazzle method writes it, so a `static`
                    // member function, which has none, reads as the associated function it
                    // is: `Buffer::alive()` (spec §15.2).
                    let mut header = self.signature(name, m);
                    if let (Some(_), Some(open)) = (m.takes_self, header.find('(')) {
                        let recv = if m.is_mut { "&mut self" } else { "&self" };
                        let sep = if m.params.is_empty() { "" } else { ", " };
                        header.insert_str(open + 1, &format!("{recv}{sep}"));
                    }
                    members.push(member(name, DeclKind::Method, header));
                }
                for c in &sig.consts {
                    let header = format!("const {}: {}", c.name, type_name(self.res, &c.ty));
                    let header = match (&c.foreign, &c.ty) {
                        (Some(v), Ty::Bool) => format!("{header} = {}", v != "0"),
                        (Some(v), _) => format!("{header} = {}", v.trim_end_matches('f')),
                        (None, _) => header,
                    };
                    members.push(member(&c.name, DeclKind::Const, header));
                }
            }
            // The operator traits a C++ class's operators give it, at their arguments:
            // `Add<Vec2>`, `Mul<f32>` (spec §11.2, §15.2).
            let mut traits: Vec<String> = Vec::new();
            for imp in self.table.map(|t| t.impls()).unwrap_or_default() {
                if imp.foreign.is_none() || imp.self_ty.named() != Some(id) {
                    continue;
                }
                let name = self.res.symbol(imp.trait_ref.trait_sym).name.clone();
                let args: Vec<String> =
                    imp.trait_ref.args.iter().map(|a| type_name(self.res, a)).collect();
                let shown =
                    if args.is_empty() { name } else { format!("{name}<{}>", args.join(", ")) };
                if !traits.contains(&shown) {
                    traits.push(shown);
                }
            }
            // A class's own left out members, found by the C++ path its declaration has,
            // which is what the symbol carries whatever name the import gave it.
            let cpp = self.res.cpp_path(id);
            let left_out = header
                .skipped
                .iter()
                .filter_map(|s| {
                    let (Some(class), member) = s.split() else { return None };
                    let owner = header.decls.iter().find(|d| {
                        d.name == class
                            && d.scope == s.scope
                            && matches!(d.kind, dz_project::cppimport::DeclKind::Struct { .. })
                    })?;
                    (Some(owner.cpp.as_str()) == cpp).then(|| (member.to_owned(), s.reason.clone()))
                })
                .collect();
            out.push(ApiItem {
                name: symbol.name.clone(),
                kind: None,
                // A C macro that is a number has no type until something gives it one.
                header: head.replace(": {integer}", ""),
                docs,
                at: Some((symbol.file, symbol.span)),
                members,
                traits,
                left_out,
            });
        }
        out
    }
}
