//! Declarations inside a function body (D-0172, T-0667), lifted to their module before
//! resolution, so that every phase after it sees declarations only at module level.
//!
//! A body may declare a `fn`, a `struct` (or `view struct`), a `union`, an `enum`, a `const`,
//! and an `impl` for a type declared in the same block. Each is moved to its module under a
//! name no program can write, its enclosing functions' names and its own joined by `::`:
//! `main::Parsed`, which C spells `app_main__Parsed` (D-0172 rule 7); a second block of one
//! function that declares the same name gets a number, `main::2::Parsed`. Every use in its
//! block, and in the blocks inside it, is renamed to match: from anywhere in the block, above
//! the declaration too (rule 2), unless a nearer declaration or, for a function or a `const`,
//! a nearer local binding of the same name hides it (rule 3). The checker's diagnostics show
//! the name as written, the last segment.
//!
//! A local declaration that uses a type parameter of a function around it, `T` in
//! `struct Pair { a: T, b: T }`, takes that parameter as a parameter of its own, after any
//! it declares, and each use passes it on: so there is one per instance of the function
//! (rule 5), and monomorphisation needs nothing new.
//!
//! What D-0172 allows and this does not build yet is refused here, DZ0326: a local function
//! that uses a local, a parameter or `self` of a function around it (rule 4, T-0675), `Self`
//! of a method around a local declaration, and a local function or `const` that uses a type
//! parameter of the function around it as well as declaring its own, or at all for a `const`
//! (T-0677).

use std::collections::{HashMap, HashSet};

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::ModuleId;
use dz_resolve::ParsedFile;
use dz_span::{FileId, Span};

use crate::walk::{self, Hooks};

/// Lifts every file's local declarations to module level. A file the parser saw none in, and
/// that had no macro invocation (whose expansion may have written one), is left as it is, and
/// so not copied if it is shared.
pub fn hoist(files: &mut HashMap<ModuleId, Vec<ParsedFile>>, diags: &mut Diagnostics) -> Lifted {
    let mut lifted_names = Lifted::default();
    let mut ids: Vec<ModuleId> = files.keys().copied().collect();
    ids.sort();
    for module in ids {
        let Some(parsed) = files.get_mut(&module) else { continue };
        // Lifted names are the module's, so two files of one module never make the same one.
        let mut used = HashSet::new();
        for pf in parsed.iter_mut().filter(|pf| pf.ast.has_local_items || pf.ast.has_macro_calls) {
            let ast = std::sync::Arc::make_mut(&mut pf.ast);
            let mut h = Hoist {
                file: pf.file,
                used: &mut used,
                diags: &mut *diags,
                scopes: Vec::new(),
                path: Vec::new(),
                generics: Vec::new(),
                floors: Vec::new(),
                owners: Vec::new(),
                entered: Vec::new(),
                pending: HashSet::new(),
                said: HashSet::new(),
                lifted: Vec::new(),
                names: &mut lifted_names,
            };
            walk::items(&mut h, &mut ast.items);
            let lifted = h.lifted;
            ast.items.extend(lifted);
        }
    }
    lifted_names
}

/// What [`hoist`] renamed.
#[derive(Default)]
pub struct Lifted {
    /// Each lifted name with the name it was written with, for [`show_as_written`].
    pub names: Vec<(String, String)>,
    /// Each use of a local declaration, by where the name is written, and the name it was given.
    /// The editor reads the source, where `Inner` in a body may be the body's or the module's,
    /// and finds it here (T-1483).
    pub uses: HashMap<(FileId, Span), String>,
}

/// Every diagnostic names a lifted declaration as it was written (D-0172 rule 7): the checker
/// and the phases after it know only `main::Parsed`, which the program never wrote. Longest
/// first, so `main::helper::Inner` is not cut down by `main::helper`.
pub fn show_as_written(names: &[(String, String)], diags: &mut Diagnostics) {
    if names.is_empty() {
        return;
    }
    let mut names: Vec<&(String, String)> = names.iter().collect();
    names.sort_by_key(|(hidden, _)| std::cmp::Reverse(hidden.len()));
    let fix = |text: &mut String| {
        for (hidden, written) in &names {
            if text.contains(hidden.as_str()) {
                *text = text.replace(hidden.as_str(), written);
            }
        }
    };
    for d in diags.iter_mut() {
        fix(&mut d.message);
        for l in &mut d.labels {
            fix(&mut l.message);
        }
        for n in &mut d.notes {
            fix(n);
        }
    }
}

/// A local declaration as its uses see it.
#[derive(Clone)]
struct Local {
    /// The name it is lifted under.
    hidden: String,
    /// The type parameters of the functions around it that it takes as its own, after its own.
    added: Vec<String>,
    /// How many type parameters it declares itself.
    own: usize,
    /// For a type, what its methods may name bare: its fields, methods and constants.
    members: Vec<String>,
}

#[derive(Default)]
struct Scope {
    /// Locals, parameters and `self` bound in it so far.
    binders: HashSet<String>,
    /// Its local functions and `const`s, by the name written.
    values: HashMap<String, Local>,
    /// Its local types.
    types: HashMap<String, Local>,
}

/// What `item_enter` pushed, for `item_exit` to pop.
struct Entered {
    local: bool,
    owner: bool,
    named: bool,
    /// Whether it pushed a scope of its members.
    scope: bool,
}

struct Hoist<'a> {
    file: FileId,
    used: &'a mut HashSet<String>,
    diags: &'a mut Diagnostics,
    scopes: Vec<Scope>,
    /// The names of the functions and declarations around, outermost first: a lifted name's
    /// prefix.
    path: Vec<String>,
    /// The type parameters of each function and declaration around, outermost first.
    generics: Vec<Vec<GenericParam>>,
    /// `scopes.len()` when each local declaration around was entered: a binder in a scope
    /// below the innermost is the enclosing function's, which a local function captures.
    floors: Vec<usize>,
    /// For each type, `impl` or trait around, `floors.len()` once it was entered: `Self` means
    /// it, and is lifted with it only if no local declaration lies between.
    owners: Vec<usize>,
    entered: Vec<Entered>,
    /// The spans of the declarations to lift, once walked.
    pending: HashSet<Span>,
    /// Each DZ0326 already reported, by the declaration and the name, so a capture used ten
    /// times is said once.
    said: HashSet<(Span, String)>,
    lifted: Vec<Item>,
    names: &'a mut Lifted,
}

/// The name a declaration is written with, if it has one.
fn decl_name(kind: &ItemKind) -> Option<&Ident> {
    match kind {
        ItemKind::Fn(f) => Some(&f.name),
        ItemKind::Struct(s) => Some(&s.name),
        ItemKind::Union(u) => Some(&u.name),
        ItemKind::Enum(e) => Some(&e.name),
        ItemKind::Trait(t) => Some(&t.name),
        ItemKind::Const(c) => Some(&c.name),
        ItemKind::Static(s) => Some(&s.name),
        ItemKind::Macro(m) => Some(&m.name),
        ItemKind::Impl(_)
        | ItemKind::Events(_)
        | ItemKind::CfgIf(_)
        | ItemKind::MacroInvocation(_)
        | ItemKind::Error => None,
    }
}

fn decl_name_mut(kind: &mut ItemKind) -> Option<&mut Ident> {
    match kind {
        ItemKind::Fn(f) => Some(&mut f.name),
        ItemKind::Struct(s) => Some(&mut s.name),
        ItemKind::Union(u) => Some(&mut u.name),
        ItemKind::Enum(e) => Some(&mut e.name),
        ItemKind::Const(c) => Some(&mut c.name),
        _ => None,
    }
}

fn decl_generics_mut(kind: &mut ItemKind) -> Option<&mut Generics> {
    match kind {
        ItemKind::Fn(f) => Some(&mut f.generics),
        ItemKind::Struct(s) => Some(&mut s.generics),
        ItemKind::Union(u) => Some(&mut u.generics),
        ItemKind::Impl(i) => Some(&mut i.generics),
        _ => None,
    }
}

fn own_generics(kind: &ItemKind) -> Vec<String> {
    let g = match kind {
        ItemKind::Fn(f) => &f.generics,
        ItemKind::Struct(s) => &s.generics,
        ItemKind::Union(u) => &u.generics,
        ItemKind::Impl(i) => &i.generics,
        ItemKind::Trait(t) => &t.generics,
        _ => return Vec::new(),
    };
    g.params.iter().map(|p| p.name.name.clone()).collect()
}

/// What a type's methods may name without `self.`: a field is read bare in a method
/// (§7.3), so inside a local type's body such a name is the field, never a local of the
/// function around that would be captured.
fn member_names(ms: &[Member]) -> Vec<String> {
    ms.iter()
        .filter_map(|m| match &m.kind {
            MemberKind::Field(f) => Some(f.name.name.clone()),
            MemberKind::Fn(f) | MemberKind::Ctor(f) => Some(f.name.name.clone()),
            MemberKind::Const(c) => Some(c.name.name.clone()),
            MemberKind::TypeAlias { name, .. } => Some(name.name.clone()),
            _ => None,
        })
        .collect()
}

fn type_members(kind: &ItemKind) -> Vec<String> {
    match kind {
        ItemKind::Struct(s) => member_names(&s.members),
        ItemKind::Union(u) => member_names(&u.methods),
        ItemKind::Enum(e) => member_names(&e.methods),
        _ => Vec::new(),
    }
}

/// The written name of an `impl`'s type, `World` in `impl Format for World`, when it is a
/// path of one segment.
fn impl_target(i: &ImplDecl) -> Option<&Ident> {
    match &i.self_ty.kind {
        TypeKind::Path(p) if p.segments.len() == 1 => Some(&p.segments[0].name),
        _ => None,
    }
}

/// Every name a declaration's paths start with, in type or expression position.
#[derive(Default)]
struct Names(HashSet<String>);

impl Hooks for Names {
    fn value_path(&mut self, p: &mut Path) {
        if let Some(s) = p.segments.first() {
            self.0.insert(s.name.name.clone());
        }
    }
    fn type_path(&mut self, p: &mut Path) {
        if let Some(s) = p.segments.first() {
            self.0.insert(s.name.name.clone());
        }
    }
}

fn names_in(item: &Item) -> HashSet<String> {
    let mut n = Names::default();
    walk::item(&mut n, &mut item.clone());
    n.0
}

fn type_named(name: &str, span: Span) -> Type {
    Type {
        span,
        kind: TypeKind::Path(Path {
            span,
            segments: vec![PathSegment {
                span,
                name: Ident { span, name: name.to_owned() },
                generics: Vec::new(),
            }],
        }),
    }
}

impl Hoist<'_> {
    fn local_decls(&self) -> bool {
        !self.floors.is_empty()
    }

    /// A local declaration of this name, the nearest, in the scopes from `from` down.
    fn find(&self, name: &str, types: bool, values: bool) -> Option<(usize, Option<&Local>)> {
        for (i, sc) in self.scopes.iter().enumerate().rev() {
            if values && sc.binders.contains(name) {
                return Some((i, None));
            }
            if values {
                if let Some(l) = sc.values.get(name) {
                    return Some((i, Some(l)));
                }
            }
            if types {
                if let Some(l) = sc.types.get(name) {
                    return Some((i, Some(l)));
                }
            }
        }
        None
    }

    fn rename(&mut self, seg: &mut PathSegment, l: &Local) {
        self.names.uses.insert((self.file, seg.name.span), l.hidden.clone());
        seg.name.name = l.hidden.clone();
        // The parameters it took from the functions around, after its own: added only where
        // the use spells the type's arguments or the type has none of its own, since an
        // argument list cannot be partly inferred.
        if !l.added.is_empty() && (l.own == 0 || !seg.generics.is_empty()) {
            let span = seg.span;
            seg.generics.extend(l.added.iter().map(|g| type_named(g, span)));
        }
    }

    fn not_built(&mut self, at: Span, key: String, message: String, label: &str, help: &str) {
        let decl = self.floors.len();
        if !self.said.insert((at, format!("{decl}{key}"))) {
            return;
        }
        self.diags.push(
            Diagnostic::error(codes::LOCAL_DECL_NOT_BUILT, message)
                .at(self.file, at, label)
                .with_help(help),
        );
    }

    fn refuse(&mut self, at: Span, message: String, label: &str, help: &str) {
        self.diags.push(
            Diagnostic::error(codes::LOCAL_DECL_KIND, message)
                .at(self.file, at, label)
                .with_help(help),
        );
    }

    /// The lifted name for a declaration written `name` here: unique in the module.
    fn hidden(&mut self, name: &str) -> String {
        let base = self.path.join("::");
        // What is declared in an event is no event itself (spec §3.1).
        let base = base.strip_prefix(dz_ast::EVENT).unwrap_or(&base);
        let mut candidate = format!("{base}::{name}");
        let mut n = 2;
        while self.used.contains(&candidate) {
            candidate = format!("{base}::{n}::{name}");
            n += 1;
        }
        self.used.insert(candidate.clone());
        candidate
    }

    /// The type parameters of the functions around that `names` uses, outermost first.
    fn enclosing_used(&self, names: &HashSet<String>, own: &[String]) -> Vec<String> {
        let mut out = Vec::new();
        for frame in &self.generics {
            for p in frame {
                let n = &p.name.name;
                if names.contains(n) && !own.contains(n) && !out.contains(n) {
                    out.push(n.clone());
                }
            }
        }
        out
    }

    /// `Self` is the type around; it is lifted with it only if no local declaration lies
    /// between, which would leave it behind.
    fn check_self(&mut self, span: Span) {
        if self.local_decls() && self.owners.last() != Some(&self.floors.len()) {
            self.not_built(
                span,
                "Self".into(),
                "`Self` of the method around a local declaration is not built yet".into(),
                "the enclosing method's type",
                "name the type (T-0677)",
            );
        }
    }

    fn enclosing_param(&self, name: &str) -> Option<GenericParam> {
        self.generics.iter().rev().flatten().find(|p| p.name.name == name).cloned()
    }
}

impl Hooks for Hoist<'_> {
    fn open(&mut self) {
        self.scopes.push(Scope::default());
    }

    fn close(&mut self) {
        self.scopes.pop();
    }

    fn item_enter(&mut self, i: &Item) {
        let local = !self.scopes.is_empty();
        if local {
            self.floors.push(self.scopes.len());
        }
        let owner = matches!(
            i.kind,
            ItemKind::Struct(_) | ItemKind::Union(_) | ItemKind::Impl(_) | ItemKind::Trait(_)
        );
        if owner {
            self.owners.push(self.floors.len());
        }
        // A function's name and type parameters are pushed by `fn_enter`, as a method's are.
        let named = !matches!(i.kind, ItemKind::Fn(_));
        if named {
            let name = match &i.kind {
                ItemKind::Impl(im) => impl_target(im).map_or("impl".into(), |n| n.name.clone()),
                k => decl_name(k).map_or("item".into(), |n| n.name.clone()),
            };
            self.path.push(name);
            let params = match &i.kind {
                ItemKind::Struct(s) => s.generics.params.clone(),
                ItemKind::Union(u) => u.generics.params.clone(),
                ItemKind::Impl(im) => im.generics.params.clone(),
                ItemKind::Trait(t) => t.generics.params.clone(),
                _ => Vec::new(),
            };
            self.generics.push(params);
        }
        let members = match &i.kind {
            ItemKind::Struct(_) | ItemKind::Union(_) => Some(type_members(&i.kind)),
            ItemKind::Impl(im) => {
                let mut m = member_names(&im.items);
                if let Some(t) = impl_target(im) {
                    if let Some((_, Some(l))) = self.find(&t.name, true, false) {
                        m.extend(l.members.iter().cloned());
                    }
                }
                Some(m)
            }
            _ => None,
        };
        let scope = members.is_some();
        if let Some(m) = members {
            self.scopes.push(Scope { binders: m.into_iter().collect(), ..Scope::default() });
        }
        self.entered.push(Entered { local, owner, named, scope });
    }

    fn item_exit(&mut self, _i: &mut Item) {
        let Some(e) = self.entered.pop() else { return };
        if e.scope {
            self.scopes.pop();
        }
        if e.named {
            self.path.pop();
            self.generics.pop();
        }
        if e.owner {
            self.owners.pop();
        }
        if e.local {
            self.floors.pop();
        }
    }

    fn fn_enter(&mut self, f: &FnDecl) {
        self.path.push(f.name.name.clone());
        self.generics.push(f.generics.params.clone());
        let mut sc = Scope::default();
        if f.self_param.is_some() {
            sc.binders.insert("self".into());
        }
        self.scopes.push(sc);
    }

    fn fn_exit(&mut self) {
        self.path.pop();
        self.generics.pop();
        self.scopes.pop();
    }

    fn binder(&mut self, id: &mut Ident) {
        let Some(sc) = self.scopes.last_mut() else { return };
        // A local of the same name as a local declaration of the same block (rule 3).
        if sc.values.contains_key(&id.name) || sc.types.contains_key(&id.name) {
            let name = id.name.clone();
            self.diags.push(
                Diagnostic::error(
                    codes::SHADOWED_BINDING,
                    format!("`{name}` is already declared in this block"),
                )
                .at(self.file, id.span, "bound again here")
                .with_help(
                    "a local may hide a declaration of an enclosing block, not one of its own \
                         (spec §7.1): rename one of them",
                ),
            );
        }
        if let Some(sc) = self.scopes.last_mut() {
            sc.binders.insert(id.name.clone());
        }
    }

    fn stmts(&mut self, stmts: &mut Vec<Stmt>) {
        if !stmts.iter().any(|s| matches!(s.kind, StmtKind::Item(_))) {
            return;
        }
        // Refused kinds first, then the names, then what each takes from the functions
        // around, once every name of the block is known.
        let mut decls: Vec<usize> = Vec::new();
        let mut seen: HashMap<String, Span> = HashMap::new();
        for (n, s) in stmts.iter_mut().enumerate() {
            let StmtKind::Item(item) = &s.kind else { continue };
            let what = match &item.kind {
                ItemKind::Trait(_) => Some("a `trait`"),
                ItemKind::Static(_) => Some("a `static`"),
                ItemKind::Macro(_) => Some("a `macro`"),
                ItemKind::Fn(f) if f.is_extern => Some("an `extern` function"),
                _ => None,
            };
            if let Some(what) = what {
                let at = decl_name(&item.kind).map_or(item.span, |i| i.span);
                self.refuse(
                    at,
                    format!("{what} cannot be declared in a function body"),
                    "declared in a body",
                    "it is about the module, not a block: move it to module level, outside every \
                     function (D-0172)",
                );
                s.kind = StmtKind::Error;
                continue;
            }
            if matches!(
                item.kind,
                ItemKind::CfgIf(_) | ItemKind::MacroInvocation(_) | ItemKind::Error
            ) {
                continue;
            }
            if let ItemKind::Fn(_) = &item.kind {
                for a in
                    item.attrs.iter().filter(|a| matches!(a.name.name.as_str(), "test" | "bench"))
                {
                    self.diags.push(
                        Diagnostic::error(
                            codes::MISPLACED_ATTRIBUTE,
                            format!("`#[{}]` does not apply to a function declared in a body", a.name.name),
                        )
                        .at(self.file, a.span, format!("`#[{}]` goes on a function at module level", a.name.name))
                        .with_help("the test runner reaches only a module's functions: move it out of the body (spec §12.8)"),
                    );
                }
            }
            if item.vis != Vis::Private {
                let at = decl_name(&item.kind).map_or(item.span, |i| i.span);
                self.refuse(
                    at,
                    "a declaration in a function body takes no visibility".into(),
                    "declared with a visibility",
                    "nothing outside its block can name it: remove the `pub` (D-0172)",
                );
            }
            if let Some(name) = decl_name(&item.kind) {
                if let Some(prev) = seen.get(&name.name) {
                    self.diags.push(
                        Diagnostic::error(
                            codes::SHADOWED_BINDING,
                            format!("`{}` is already declared in this block", name.name),
                        )
                        .at(self.file, name.span, "declared again here")
                        .with_label(dz_diag::Label::secondary(
                            self.file,
                            *prev,
                            "first declared here",
                        ))
                        .with_help("rename one of them (spec §7.1)"),
                    );
                    s.kind = StmtKind::Error;
                    continue;
                }
                seen.insert(name.name.clone(), name.span);
            }
            decls.push(n);
        }
        // An `impl` is for a type of this block (rule 1).
        let types_here: HashSet<String> = decls
            .iter()
            .filter_map(|&n| match &stmts[n].kind {
                StmtKind::Item(i) => match &i.kind {
                    ItemKind::Struct(s) => Some(s.name.name.clone()),
                    ItemKind::Union(u) => Some(u.name.name.clone()),
                    ItemKind::Enum(e) => Some(e.name.name.clone()),
                    _ => None,
                },
                _ => None,
            })
            .collect();
        decls.retain(|&n| {
            let StmtKind::Item(i) = &stmts[n].kind else { return false };
            let ItemKind::Impl(im) = &i.kind else { return true };
            if impl_target(im).is_some_and(|t| types_here.contains(&t.name)) {
                return true;
            }
            self.refuse(
                im.self_ty.span,
                "an `impl` in a function body is for a type declared in the same block".into(),
                "not a type of this block",
                "move the `impl` to module level, beside the type it is for (D-0172)",
            );
            stmts[n].kind = StmtKind::Error;
            false
        });

        // What each uses: its own names, then, until nothing changes, what the local
        // declarations it uses take from the functions around.
        let uses: Vec<(usize, HashSet<String>, Vec<String>)> = decls
            .iter()
            .filter_map(|&n| match &stmts[n].kind {
                StmtKind::Item(i) => Some((n, names_in(i), own_generics(&i.kind))),
                _ => None,
            })
            .collect();
        let mut added: HashMap<usize, Vec<String>> =
            uses.iter().map(|(n, names, own)| (*n, self.enclosing_used(names, own))).collect();
        let name_of = |stmts: &Vec<Stmt>, n: usize| -> Option<String> {
            match &stmts[n].kind {
                StmtKind::Item(i) => match &i.kind {
                    ItemKind::Impl(_) => None,
                    k => decl_name(k).map(|d| d.name.clone()),
                },
                _ => None,
            }
        };
        loop {
            let mut changed = false;
            for (n, names, own) in &uses {
                let mut more: Vec<String> = Vec::new();
                for name in names {
                    // A declaration of this block, or of an enclosing one already lifted.
                    let here = uses
                        .iter()
                        .find(|(m, _, _)| name_of(stmts, *m).as_deref() == Some(name.as_str()))
                        .and_then(|(m, _, _)| added.get(m).cloned());
                    let from = here.or_else(|| {
                        self.find(name, true, true).and_then(|(_, l)| l.map(|l| l.added.clone()))
                    });
                    for g in from.unwrap_or_default() {
                        if !own.contains(&g) {
                            more.push(g);
                        }
                    }
                }
                let have = added.get_mut(n).expect("every declaration has an entry");
                for g in more {
                    if !have.contains(&g) {
                        have.push(g);
                        changed = true;
                    }
                }
            }
            if !changed {
                break;
            }
        }
        // An `impl` takes what its type takes.
        for &n in &decls {
            let StmtKind::Item(i) = &stmts[n].kind else { continue };
            let ItemKind::Impl(im) = &i.kind else { continue };
            let target = impl_target(im).map(|t| t.name.clone());
            let of_type = decls
                .iter()
                .find(|&&m| m != n && name_of(stmts, m) == target)
                .and_then(|m| added.get(m).cloned())
                .unwrap_or_default();
            added.insert(n, of_type);
        }

        // Register, rename the declarations themselves, and give them their new parameters.
        for &n in &decls {
            let StmtKind::Item(item) = &mut stmts[n].kind else { continue };
            let extra = added.get(&n).cloned().unwrap_or_default();
            let own = own_generics(&item.kind).len();
            match &item.kind {
                ItemKind::Fn(f) if !extra.is_empty() && own > 0 => {
                    let at = f.name.span;
                    self.not_built(
                        at,
                        "generic".into(),
                        format!(
                            "a local function with type parameters of its own that also uses `{}` \
                             of the function around it is not built yet",
                            extra[0]
                        ),
                        "declares its own and uses the enclosing function's",
                        "declare it at module level, with every type parameter it needs (T-0677)",
                    );
                }
                ItemKind::Const(c) if !extra.is_empty() => {
                    let at = c.name.span;
                    self.not_built(
                        at,
                        "generic".into(),
                        format!(
                            "a local `const` that uses `{}` of the function around it is not built yet",
                            extra[0]
                        ),
                        "uses the enclosing function's type parameter",
                        "write the value where it is used (T-0677)",
                    );
                }
                _ => {}
            }
            item.attrs.retain(|a| !matches!(a.name.name.as_str(), "test" | "bench"));
            let params: Vec<GenericParam> =
                extra.iter().filter_map(|g| self.enclosing_param(g)).collect();
            if let Some(g) = decl_generics_mut(&mut item.kind) {
                g.params.extend(params);
            }
            let local = match &item.kind {
                ItemKind::Impl(_) => None,
                k => decl_name(k).map(|d| d.name.clone()),
            };
            if let Some(written) = local {
                let hidden = self.hidden(&written);
                self.names.names.push((hidden.clone(), written.clone()));
                let members = type_members(&item.kind);
                let entry = Local { hidden: hidden.clone(), added: extra, own, members };
                let is_type = matches!(
                    item.kind,
                    ItemKind::Struct(_) | ItemKind::Union(_) | ItemKind::Enum(_)
                );
                if let Some(name) = decl_name_mut(&mut item.kind) {
                    name.name = hidden;
                }
                let sc = self.scopes.last_mut().expect("a block's statements are in a scope");
                if is_type {
                    sc.types.insert(written, entry);
                } else {
                    sc.values.insert(written, entry);
                }
            }
            self.pending.insert(item.span);
        }
    }

    fn value_path(&mut self, p: &mut Path) {
        let Some(first) = p.segments.first() else { return };
        let name = first.name.name.clone();
        let span = first.span;
        if name == "Self" {
            self.check_self(span);
            return;
        }
        if p.segments.len() == 1 {
            match self.find(&name, true, true) {
                Some((at, None)) => {
                    // A local, a parameter or `self` of a function around a local declaration.
                    if self.floors.last().is_some_and(|&floor| at < floor) {
                        self.not_built(
                            span,
                            name.clone(),
                            format!(
                                "a local declaration that uses `{name}` of the function around it is \
                                 not built yet"
                            ),
                            "the enclosing function's",
                            "pass it as a parameter, for now (T-0675)",
                        );
                    }
                }
                Some((_, Some(l))) => {
                    let l = l.clone();
                    self.rename(&mut p.segments[0], &l);
                }
                None => {}
            }
            return;
        }
        // `Shape::Circle`, `Parsed::new`: a path through a local type.
        if let Some((_, Some(l))) = self.find(&name, true, false) {
            let l = l.clone();
            self.rename(&mut p.segments[0], &l);
        }
    }

    fn bare_case(&mut self, v: &mut VariantPat) {
        if let Some((_, Some(l))) = self.find(&v.name.name, false, true) {
            let hidden = l.hidden.clone();
            v.constant = Some(Path::from(Ident::new(v.name.span, &hidden)));
            self.names.uses.insert((self.file, v.name.span), hidden);
        }
    }

    fn self_type(&mut self, span: Span) {
        self.check_self(span);
    }

    fn type_path(&mut self, p: &mut Path) {
        let Some(first) = p.segments.first() else { return };
        let name = first.name.name.clone();
        if name == "Self" {
            self.check_self(first.span);
            return;
        }
        if let Some((_, Some(l))) = self.find(&name, true, false) {
            let l = l.clone();
            self.rename(&mut p.segments[0], &l);
        }
    }

    /// The block's declarations, walked, leave it for module level. A refused one was made an
    /// error statement, which says nothing more.
    fn block_done(&mut self, b: &mut Block) {
        if self.pending.is_empty() {
            return;
        }
        let stmts = std::mem::take(&mut b.stmts);
        for s in stmts {
            match s.kind {
                StmtKind::Item(item) if self.pending.remove(&item.span) => self.lifted.push(*item),
                kind => b.stmts.push(Stmt { kind, ..s }),
            }
        }
    }
}
