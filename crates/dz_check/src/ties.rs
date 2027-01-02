//! Tie paths, resolved (spec §6.7).
//!
//! A signature keeps its `kills` clause and its `in` ties as written, since it is collected
//! before every type's fields are, and a struct keeps its `tie` declarations the same way.
//! [`resolve`] reads a signature's path once they are: which parameter it starts from, and
//! the field, element or tie each step names; [`export_path`] does the same for a path in
//! a `tie` declaration, which starts at one of the type's own fields. The checker reports
//! what [`check`] and [`check_struct`] find wrong, once each; `dz_flow` calls [`resolve`]
//! and [`export_path`] for the paths themselves, which by then all resolve.

use std::sync::Arc;

use dz_ast::{TiePath, TieStep, Vis};
use dz_diag::codes;
use dz_hir::ty::{FnKills, IntTy, Ty};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId};
use dz_span::Span;

use crate::sigs::asked;
use crate::{FnSig, ItemSig, ParamSig, TieSig, TraitRef, TypeTable};

/// A tie path with every name looked up.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Tie {
    pub root: Root,
    pub steps: Vec<Step>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Root {
    SelfValue,
    /// The index of a parameter, not counting `self`.
    Param(usize),
    /// A static: one place for the whole program, which every caller can name too (spec
    /// §6.7, D-0094 point 7).
    Static(SymbolId),
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Field(String),
    /// `[*]`
    Elements,
    /// `@items`
    Tie(String),
    /// `@home`: the region or heap the value's memory is in, which no struct declares
    /// (D-0097). Only ever the last step.
    Home,
    /// `@*`: anywhere in the value, what it owns included, where a path names only the
    /// place's own bytes (spec §6.7, T-0460). Only ever the last step, of a result's `in`.
    Anywhere,
    /// `@[Position]` on a type that declares `tie @[T]`: that tie, for this key. Only ever
    /// the last step (spec §22.8).
    KeyedTie(Key),
    /// `[T]` on a value with elements: the element kept for this key, apart from every
    /// other key's (spec §22.8).
    KeyedElements(Key),
}

/// The type a keyed step names, as the signature it was read from has it: concrete at a
/// call whose type arguments made it so, a parameter or projection otherwise (spec §22.8).
/// Compared and hashed as the type is printed in full, which tells any two types apart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Key(pub Ty);

impl std::hash::Hash for Key {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        format!("{:?}", self.0).hash(state);
    }
}

impl Key {
    /// Whether the key is one type, which only an equal key names: not a parameter, nor a
    /// projection of one, which may turn out to be any type at all, nor `Self` in a trait's
    /// default body. `Error` is a key that was never lowered, so it is not one either.
    pub fn concrete(&self) -> bool {
        !self.0.has_params()
            && !dz_hir::ty::has_assoc(&self.0)
            && !self.0.mentions_error()
            && !self.0.mentions_self()
    }
}

/// What a function's tie paths are resolved against.
pub struct Scope<'t> {
    pub table: &'t TypeTable,
    pub res: &'t Resolution,
    /// The module the function is written in, for `pub(module)` fields.
    pub module: ModuleId,
    pub name: &'t str,
    pub sig: &'t FnSig,
    /// `self`'s type, in a method.
    pub self_ty: Option<Ty>,
    /// The type whose private members the function sees: the one it is a method of.
    pub privileged: Option<SymbolId>,
}

/// A path that does not resolve, or a clause that cannot be what it says.
pub struct Error {
    pub code: &'static str,
    pub span: Span,
    pub message: String,
    pub label: String,
    pub help: String,
}

fn error(
    code: &'static str,
    span: Span,
    message: String,
    label: impl Into<String>,
    help: impl Into<String>,
) -> Error {
    Error { code, span, message, label: label.into(), help: help.into() }
}

/// How far ties may stand for other types' ties before the chain is taken to be a cycle:
/// `tie @a = m_list[*]@a` in a type its own list holds.
const MAX_DEPTH: usize = 16;

/// Who names a path, which decides what it may see (spec §4).
struct Walker<'t> {
    table: &'t TypeTable,
    res: &'t Resolution,
    module: ModuleId,
    /// The type whose private members are visible.
    privileged: Option<SymbolId>,
    /// How visible what the path names must be: the function's own visibility, since a
    /// clause is part of its signature. `None` in a type's own `tie`, whose paths name
    /// private storage by design.
    callers: Option<Vis>,
    /// The function or type naming the path, for messages.
    name: &'t str,
    /// The type each keyed step names, by its span: a signature's, or a keyed tie's (§22.8).
    keys: &'t [(Span, Ty)],
    /// Inside a keyed tie's paths, its key's parameter and the key it is expanded for.
    bound: Option<(u32, Ty)>,
    /// The path starts at `self` in a method a derived type's value may be behind: a
    /// `virtual` or `override` one, or one of an abstract type. That value may own memory
    /// though the base owns none, so `self@home` names wherever it was placed, as a trait's
    /// `self@home` does (D-0170).
    dispatched_self: bool,
}

impl<'t> Walker<'t> {
    fn of(scope: &Scope<'t>) -> Self {
        // A free function's own privacy is the module's, since anything in the module may
        // call it (spec §4).
        let callers = match (scope.privileged, scope.sig.vis) {
            (None, Vis::Private) => Vis::Module,
            (_, v) => v,
        };
        Walker {
            table: scope.table,
            res: scope.res,
            module: scope.module,
            privileged: scope.privileged,
            callers: Some(callers),
            name: scope.name,
            keys: &scope.sig.tie_keys,
            bound: None,
            dispatched_self: false,
        }
    }

    /// Inside `sym`'s own declaration, where its private fields are what a tie names.
    fn inside(table: &'t TypeTable, res: &'t Resolution, sym: SymbolId) -> Self {
        let s = res.symbol(sym);
        Walker {
            table,
            res,
            module: s.module,
            privileged: Some(sym),
            callers: None,
            name: &s.name,
            keys: &[],
            bound: None,
            dispatched_self: false,
        }
    }

    /// The type the keyed step at `span` names: lowered where it was written, with a keyed
    /// tie's own key replaced by the one it is expanded for, and every projection whose base
    /// is now known resolved (spec §22.8).
    fn key_at(&self, span: Span) -> Ty {
        let Some((_, ty)) = self.keys.iter().find(|(s, _)| *s == span) else { return Ty::Error };
        let ty = match &self.bound {
            Some((param, key)) => {
                let map = std::collections::HashMap::from([(*param, key.clone())]);
                dz_hir::ty::substitute(ty, &map)
            }
            None => ty.clone(),
        };
        self.table.normalize(&ty)
    }
}

/// Every mistake in `scope`'s signature: a path that names nothing or something its
/// callers cannot see, a `kills` through something the function cannot change, and an
/// `in` on something that points into nothing. Reported once each.
pub fn check(scope: &Scope<'_>, params: &[dz_ast::Param]) -> Vec<Error> {
    let mut out = Vec::new();
    for path in &scope.sig.kills {
        match resolve(scope, path) {
            Ok(tie) if tie.steps.contains(&Step::Home) => out.push(home_misplaced(
                path,
                "a home is never killed, since it is the region or heap the value was placed in",
            )),
            Ok(tie) if tie.steps.contains(&Step::Anywhere) => out.push(anywhere_misplaced(
                path,
                "a `kills` names a place and everything it owns already, so `kills self` says it",
            )),
            Ok(tie) => {
                if let Err(e) = changeable(scope, &tie, path) {
                    out.push(e);
                }
            }
            Err(e) => out.push(e),
        }
    }
    // The `in` a function's `into` parameters stand for is at their names, and is made
    // well-formed; where the `into` is wrong, `check_into` says so, once (D-0155 point 5).
    let filled = |path: &dz_ast::TiePath| {
        path.steps.is_empty() && params.iter().any(|p| p.into.is_some() && p.name.span == path.span)
    };
    for path in scope.sig.ret_ties.iter().filter(|p| !filled(p)) {
        match resolve(scope, path) {
            Ok(tie) if tie.steps.contains(&Step::Home) => out.push(home_misplaced(
                path,
                "`@home` ends a path: it names where the value's memory is, and nothing inside it",
            )),
            // A type with a name in it that was not found was reported there (T-1541).
            Ok(_) if scope.sig.ret.mentions_error() => {}
            Ok(_) if !holds_view(scope.table, &scope.sig.ret, true) => {
                let mut e = points_nowhere(scope, "the result", &scope.sig.ret, path.span);
                if owns_memory(scope.table, &scope.sig.ret) {
                    // An owned result is tied to where its memory is, not to where it points.
                    e.help = format!(
                        "an owned result taken out of an input says it lives in that input's \
                         home: `in {}@home` (D-0097)",
                        path.root_spelling()
                    );
                }
                out.push(e)
            }
            Ok(_) => {}
            Err(e) => out.push(e),
        }
    }
    homes_and_sends(scope, &mut out);
    for path in &scope.sig.lends {
        match resolve(scope, path) {
            Ok(tie) if tie.steps.contains(&Step::Anywhere) => out.push(anywhere_misplaced(
                path,
                "a `lends` names a value, and everything it owns goes with it",
            )),
            Ok(tie) => {
                if let Err(e) = lendable(scope, &tie, path) {
                    out.push(e);
                }
            }
            Err(e) => out.push(e),
        }
    }
    for (i, (p, sig)) in params.iter().zip(&scope.sig.params).enumerate() {
        let Some(path) = &p.tie else { continue };
        match resolve(scope, path) {
            Ok(tie) if tie.steps.contains(&Step::Home) => out.push(home_misplaced(
                path,
                "a reference parameter says where it points, which is never a home",
            )),
            Ok(tie) if tie.steps.contains(&Step::Anywhere) => out.push(anywhere_misplaced(
                path,
                "a parameter's `in` already allows anywhere in what it names",
            )),
            Ok(_) if !sig.ty.mentions_error() && !points(&sig.ty) => {
                out.push(points_nowhere(scope, &format!("`{}`", p.name.name), &sig.ty, path.span))
            }
            Ok(tie) if tie.root == Root::Param(i) => out.push(error(
                codes::TIE_ON_NON_REFERENCE,
                path.root.span,
                format!("`{}` cannot point into itself", p.name.name),
                "the parameter being declared",
                "`in` names another parameter, or `self`, that this reference may point into \
                 (spec §6.7)",
            )),
            Ok(_) => {}
            Err(e) => out.push(e),
        }
    }
    out
}

/// The view struct a function makes, whose ties its parameters' `into @t` fill (spec §6.7,
/// D-0155): a constructor's own type, or a function's result. `None` where it makes none.
pub fn made_view_struct(scope: &Scope<'_>, is_ctor: bool) -> Option<SymbolId> {
    let made = if is_ctor { scope.self_ty.clone()? } else { scope.sig.ret.clone() };
    match made {
        Ty::Named { sym, .. } if scope.table.is_view_struct(sym) => Some(sym),
        _ => None,
    }
}

/// Every mistake in a signature's `into @t` (spec §6.7, D-0155): one on a function that makes
/// no view struct, on a parameter that is no view, or naming a tie the struct does not
/// declare. Reported once each, at the `@t`.
pub fn check_into(scope: &Scope<'_>, params: &[dz_ast::Param], is_ctor: bool) -> Vec<Error> {
    let mut out = Vec::new();
    let made = made_view_struct(scope, is_ctor);
    for (p, sig) in params.iter().zip(&scope.sig.params) {
        let Some(into) = &p.into else { continue };
        let Some(sym) = made else {
            out.push(error(
                codes::INTO_MISPLACED,
                into.span,
                format!("`{}` makes no view struct for `into @{}` to fill", scope.name, into.name),
                "no view struct is made here",
                "`into @t` is written on a constructor's parameter, or on a function's whose \
                 result is a view struct, and says which of its ties the argument fills \
                 (spec §6.7)",
            ));
            continue;
        };
        if !view_input(scope.table, &sig.ty) {
            out.push(error(
                codes::INTO_MISPLACED,
                into.span,
                format!(
                    "`{}` is no view, so there is nothing for `@{}` to keep",
                    p.name.name, into.name
                ),
                "not a view",
                "a tie keeps a reference, a pointer, a slice, a `&str` or a view; a value is \
                 copied or moved into the struct, and needs no `into` (spec §6.7)",
            ));
            continue;
        }
        let ties = tie_decls(scope.table, sym);
        if !ties.iter().any(|t| t.name.as_deref() == Some(into.name.as_str())) {
            let struct_name = &scope.res.symbol(sym).name;
            let named: Vec<String> =
                ties.iter().filter_map(|t| t.name.as_ref()).map(|n| format!("`@{n}`")).collect();
            let help = if named.is_empty() {
                format!(
                    "`{struct_name}` declares no tie: name the field the argument is kept in, \
                     `tie @{} = m_field` (spec §6.7)",
                    into.name
                )
            } else {
                format!("`{struct_name}` declares {} (spec §6.7)", named.join(", "))
            };
            out.push(error(
                codes::INTO_UNKNOWN_TIE,
                into.span,
                format!("`{struct_name}` has no tie `@{}`", into.name),
                "no such tie",
                help,
            ));
        }
    }
    out
}

/// The mistakes in a signature's `in … @home` and `sends` (D-0097): a declaration's, or a
/// function type's (T-0202).
fn homes_and_sends(scope: &Scope<'_>, out: &mut Vec<Error>) {
    for path in &scope.sig.ret_home {
        match resolve(scope, path) {
            // A type parameter may be given an owned value, so only a result that is a view
            // whatever it is given is refused. A `view` parameter's value counts as owned here:
            // given a view, `@home` says its views point wherever they did in the input, as an
            // element popped from a `List<&str>` points into the text and not the list (T-0313).
            Ok(_) if holds(scope.table, &scope.sig.ret, false, &points, false, 0) => {
                out.push(home_misplaced(
                    path,
                    "a view says where it points with `in` and a path without `@home`; `@home` is \
                 for an owned result",
                ))
            }
            Ok(_) if !owns_memory(scope.table, &scope.sig.ret) => {
                let n = crate::type_name(scope.res, &scope.sig.ret);
                out.push(home_misplaced(
                    path,
                    &format!("the result is `{n}`, which owns no memory, so it has no home"),
                ))
            }
            Ok(_) => {}
            Err(e) => out.push(e),
        }
    }
    for send in &scope.sig.sends {
        for (path, giving) in [(&send.what, true), (&send.to, false)] {
            match resolve(scope, path) {
                Ok(tie) if tie.steps.contains(&Step::Home) => out.push(home_misplaced(
                    path,
                    "a `sends` names values, which take their homes with them",
                )),
                Ok(tie) if tie.steps.contains(&Step::Anywhere) => out.push(anywhere_misplaced(
                    path,
                    "a `sends` names values, which take what they own with them",
                )),
                Ok(tie) => {
                    if giving && gives_a_view(scope, &tie, &send.to) {
                        continue;
                    }
                    if let Err(e) = sendable(scope, &tie, path, giving) {
                        out.push(e);
                    }
                }
                Err(e) => out.push(e),
            }
        }
    }
}

/// Every mistake in `sym`'s own `tie` declarations: a tie declared twice, `[*]` on a type
/// with no elements, and a path that names none of the type's memory.
pub fn check_struct(table: &TypeTable, res: &Resolution, sym: SymbolId) -> Vec<Error> {
    let mut out = Vec::new();
    let Some(s) = table.struct_sig(sym) else { return out };
    let args: Vec<Ty> = table.type_params(sym).iter().map(crate::ParamDef::as_arg).collect();
    let self_ty = Ty::Named { sym, args: args.clone() };
    let type_name = &res.symbol(sym).name;
    for (i, t) in s.ties.iter().enumerate() {
        let shown = t.name.as_ref().map_or("[*]".to_owned(), |n| format!("@{n}"));
        if t.name.as_deref() == Some("home") {
            out.push(error(
                codes::HOME_TIE_RESERVED,
                t.span,
                format!("`{type_name}` declares `@home`, which every value that owns memory has"),
                "reserved",
                "`@home` is the region or heap a value was placed in, which no struct declares; \
                 give this tie another name (D-0097)",
            ));
            continue;
        }
        if s.ties[..i].iter().any(|e| e.name == t.name) {
            out.push(error(
                codes::TIE_DECLARED_TWICE,
                t.span,
                format!("`{type_name}` declares `{shown}` twice"),
                "declared again here",
                format!(
                    "list everything `{shown}` stands for in one declaration, `tie {shown} = \
                     a, b` (spec §6.7)"
                ),
            ));
            continue;
        }
        if t.name.is_none() && elements_in(table, &self_ty).is_none() {
            out.push(error(
                codes::TIE_PATH_UNRESOLVED,
                t.span,
                format!("`{type_name}` has no elements"),
                "nothing for `[*]` to name",
                "`tie [*]` says where the elements of a type with an `Index` or `Iterable` \
                 implementation live (spec §6.7)",
            ));
        }
        // The paths of one tie are one span of validity, which two types' parts are not:
        // ending one would leave the other's views alone (spec §22.8).
        let mut first: Option<Vec<Key>> = None;
        for path in &t.paths {
            let steps = match export_path(table, res, sym, &args, path) {
                Ok((steps, _, _)) => steps,
                Err(e) => {
                    out.push(e);
                    continue;
                }
            };
            let parts: Vec<Key> = steps
                .into_iter()
                .filter_map(|step| match step {
                    Step::KeyedTie(key) | Step::KeyedElements(key) => Some(key),
                    _ => None,
                })
                .collect();
            match &first {
                None => first = Some(parts),
                Some(first) if *first == parts => {}
                Some(_) => {
                    out.push(error(
                        codes::TIE_PATH_UNRESOLVED,
                        path.span,
                        format!("`{shown}` names memory in more than one type's part"),
                        "not in the part the tie's first path is in",
                        "a tie is one span of validity, and two types' parts are not: declare a \
                         tie for each type, and name them all in a clause (spec §22.8)",
                    ));
                    break;
                }
            }
        }
    }
    // `tie @[T]`'s paths, for a key nobody has chosen (spec §22.8).
    if let Some(t) = &s.keyed_tie {
        let key = t.key.clone().map_or(Ty::Error, Ty::Param);
        for path in &t.paths {
            if let Err(e) = export_keyed_path(table, res, sym, &args, t, path, &key) {
                out.push(e);
            }
        }
    }
    out
}

/// Whether a `T` points into memory something else owns: a reference, a pointer, a slice
/// or a `str`.
fn points(t: &Ty) -> bool {
    // A closure holds the addresses of what it captured (spec §7.8).
    matches!(
        t,
        Ty::Ref { .. }
            | Ty::Ptr { .. }
            | Ty::Slice { .. }
            | Ty::Str
            | Ty::CStr
            | Ty::Fn { view: true, .. }
    )
}

/// Whether a value of `t` holds a view: it points itself, or it is a struct, tuple,
/// optional or array with one inside, other than behind a pointer field, which stays
/// unchecked (spec §6.7). `generic` is what a type parameter counts as, since it may be
/// given a view or not.
pub fn holds_view(table: &TypeTable, t: &Ty, generic: bool) -> bool {
    let find = || holds(table, t, generic, &points, true, 0);
    match generic {
        true => table.once_of::<{ asked::MAY_HOLD_VIEW }>(t, find),
        false => table.once_of::<{ asked::HOLDS_VIEW }>(t, find),
    }
}

/// Whether a value of `t` holds more than one view, as `(&Club, &i32)` does: a clause for one of them
/// may leave the other out.
pub fn holds_two_views(table: &TypeTable, t: &Ty) -> bool {
    let seen = std::cell::Cell::new(0);
    let count = |t: &Ty| {
        seen.set(seen.get() + usize::from(points(t)));
        seen.get() > 1
    };
    holds(table, t, false, &count, true, 0)
}

/// Whether what `sig` hands on may be a trait object made of its `&self`: its result, or what it
/// `sends`, holds one and is in `self`.
pub fn hands_on_object_of_self(table: &TypeTable, res: &Resolution, sig: &crate::FnSig) -> bool {
    let object = |t: &Ty| crate::storage::is_object(res, t);
    let holds_one = |t: &Ty| holds(table, t, false, &object, false, 0);
    let lent = sig.takes_self.is_some() && !sig.is_mut;
    let in_self = sig.ret_ties.is_empty() || sig.ret_ties.iter().any(|p| p.root.name == "self");
    let sent = sig.sends.iter().any(|s| s.what.root.name == "self")
        && sig.params.iter().any(|p| holds_one(p.ty.peeled()));
    lent && (sent || (in_self && holds_one(&sig.ret)))
}

/// Whether something may be changed through a value of `t`: it holds a `&mut`, a mutable slice, or
/// a closure, which may have captured one, itself or in what it refers to, `&[1]&mut T`.
pub fn holds_mutable_view(table: &TypeTable, t: &Ty) -> bool {
    table.once_of::<{ asked::HOLDS_MUTABLE_VIEW }>(t, || {
        mutable_within(table, t, &std::cell::RefCell::new(Vec::new()))
    })
}

/// [`holds_mutable_view`], where the types in `seen` have been looked into.
fn mutable_within(table: &TypeTable, t: &Ty, seen: &std::cell::RefCell<Vec<Ty>>) -> bool {
    let changes = |t: &Ty| match t {
        Ty::Ref { mutable: true, .. }
        | Ty::Slice { mutable: true, .. }
        | Ty::Fn { view: true, .. } => true,
        Ty::Ref { inner: to, .. } | Ty::Slice { elem: to, .. } | Ty::ConstSlice(to) => {
            let known = seen.borrow().contains(to);
            if known || seen.borrow().len() > MAX_DEPTH {
                return !known;
            }
            seen.borrow_mut().push((**to).clone());
            mutable_within(table, to, seen)
        }
        _ => false,
    };
    holds(table, t, false, &changes, false, 0)
}

/// Whether an input of type `t` is one a result may be in: a reference, a pointer, a slice
/// or a `str`, or a view taken by value, a view struct or a `view` parameter's value, which
/// stands for what it views (spec §6.7, D-0093).
pub fn view_input(table: &TypeTable, t: &Ty) -> bool {
    points(t) || table.placed_as_view(t)
}

/// A place of a view struct's own, memory of a field that is no view, where a result of `narrow` may
/// point and one of `wider` may not: `in self.xs@items` of a trait's `in self@*`. A view struct stands
/// for what it views (D-0093), so whoever calls by `wider` keeps the result past the struct (T-1656).
/// The paths are those of [`FnKills::results_within`], which has to hold; `params` is what each
/// parameter is, `self` first. Gives the path and the struct.
pub fn lends_its_own<'n>(
    table: &TypeTable,
    narrow: &'n FnKills,
    wider: &FnKills,
    params: &[Ty],
) -> Option<(&'n TiePath, SymbolId)> {
    narrow.results_under(wider, params).into_iter().find_map(|(path, of, under)| {
        let mut owner = None;
        for steps in under {
            // One that names the place itself lends it.
            let (to, rest) = path.steps.split_at_checked(steps?)?;
            let at = after(table, params.get(of)?, to)?;
            // What is given stands for what it views, and so do an element and what a reference is of.
            // A part named by its field is in what the part owns too.
            let is_part = matches!(to.last(), Some(TieStep::Field(_))) && !points(&at);
            let Ty::Named { sym, .. } = at.peeled() else { return None };
            if is_part || !table.is_view_struct(*sym) || !is_its_own(table, at.peeled(), rest, 0) {
                return None;
            }
            owner = Some(*sym);
        }
        owner.map(|sym| (path, sym))
    })
}

/// Whether a view struct lends what is its own by a method of a trait: its `in` is a field that is no
/// view, where the trait says `in self@*`. Whoever knows only the trait takes what it gives to be in
/// what the struct views, so where one is given for a type parameter it is in the struct too (T-1656).
pub fn lends_by_a_trait(table: &TypeTable, sym: SymbolId) -> bool {
    table.impls().iter().filter(|i| i.self_ty.named() == Some(sym)).any(|i| {
        let Some(ItemSig::Trait(t)) = table.get(i.trait_ref.trait_sym) else { return false };
        i.methods.iter().any(|(name, got)| {
            t.methods.get(name).is_some_and(|want| {
                got.takes_self.is_some() && !is_of_a_view(table, &want.ret) && {
                    let params = with_self(&i.self_ty, got);
                    lends_its_own(table, &result_clauses(got), &result_clauses(want), &params)
                        .is_some_and(|(path, _)| path.root.name == "self")
                }
            })
        })
    })
}

/// Whether `t` is a reference to a view struct, or to a value of a type parameter. Whoever is given one
/// by an `in` takes it to be in the struct that the `in` names, and not only in what that views (T-1140).
pub fn is_of_a_view(table: &TypeTable, t: &Ty) -> bool {
    match t {
        Ty::Optional(t) => is_of_a_view(table, t),
        Ty::Ref { inner: to, .. } | Ty::Slice { elem: to, .. } => match &**to {
            Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Named { sym, .. } => table.is_view_struct(*sym) && holds_view(table, to, false),
            _ => false,
        },
        _ => false,
    }
}

/// What `sig` says of its result, as a function type's `in` does, `self` first.
pub fn result_clauses(sig: &FnSig) -> FnKills {
    let own = sig.takes_self.map(|_| "self".to_owned());
    FnKills::Known {
        names: own.into_iter().chain(sig.params.iter().map(|p| p.name.clone())).collect(),
        results: sig.ret_ties.iter().cloned().collect(),
        paths: Arc::from([]),
        statics: Arc::from([]),
        sends: Arc::from([]),
        homes: Arc::from([]),
        lends: Arc::from([]),
        keys: sig.tie_keys.iter().cloned().collect(),
    }
}

/// The types of a method's parameters, its receiver a reference to an `of`.
pub fn with_self(of: &Ty, sig: &FnSig) -> Vec<Ty> {
    let own = sig.takes_self.map(|mutable| Ty::Ref { mutable, inner: Arc::new(of.clone()) });
    own.into_iter().chain(sig.params.iter().map(|p| p.ty.clone())).collect()
}

/// Whether a value of the struct `sym` has one of its type parameter `id` in it, and not only a
/// reference to one.
pub fn holds_param(table: &TypeTable, sym: SymbolId, id: u32) -> bool {
    fn has(t: &Ty, id: u32) -> bool {
        match t {
            Ty::Param(p) => p.id == id,
            Ty::Assoc(p) => has(&p.on, id),
            Ty::OwnPtr { inner: t, .. } | Ty::Optional(t) | Ty::Array { elem: t, .. } => has(t, id),
            Ty::Tuple(parts) | Ty::Named { args: parts, .. } => parts.iter().any(|t| has(t, id)),
            Ty::Each(e) => has(&e.ty, id),
            _ => false,
        }
    }
    table.struct_sig(sym).is_some_and(|s| s.fields.iter().any(|f| has(&f.ty, id)))
}

/// [`lends_its_own`], of each function type in a `have` that is given where a `want` is, which it
/// fits ([`dz_hir::ty::assignable`]): an optional's, a tuple's, a function's result.
pub fn lends_inside<'n>(
    table: &TypeTable,
    want: &Ty,
    have: &'n Ty,
) -> Option<(&'n TiePath, SymbolId)> {
    let all = |w: &[Ty], h: &'n [Ty]| w.iter().zip(h).find_map(|(w, h)| lends_inside(table, w, h));
    match (want, have) {
        // Its parameters are the same types, whose clauses may still be written in more than one way.
        (
            Ty::Fn { params: p, ret: r, kills: wider, .. },
            Ty::Fn { params, ret, kills: narrow, .. },
        ) => lends_its_own(table, narrow, wider, params)
            .filter(|_| !is_of_a_view(table, r))
            .or_else(|| lends_inside(table, r, ret))
            .or_else(|| all(p, params)),
        (Ty::Optional(w), Ty::Optional(h)) => lends_inside(table, w, h),
        (Ty::Optional(w), h) => lends_inside(table, w, h),
        (
            Ty::Ref { inner: w, .. } | Ty::Ptr { inner: w, .. } | Ty::OwnPtr { inner: w, .. },
            Ty::Ref { inner: h, .. } | Ty::Ptr { inner: h, .. } | Ty::OwnPtr { inner: h, .. },
        )
        | (Ty::Fallible(w) | Ty::Range(w), Ty::Fallible(h) | Ty::Range(h))
        | (
            Ty::Array { elem: w, .. } | Ty::Slice { elem: w, .. } | Ty::ConstSlice(w),
            Ty::Array { elem: h, .. } | Ty::Slice { elem: h, .. } | Ty::ConstSlice(h),
        ) => lends_inside(table, w, h),
        (Ty::Slice { .. }, Ty::Ref { inner: h, .. }) => lends_inside(table, want, h),
        (Ty::Tuple(w), Ty::Tuple(h))
        | (Ty::Named { args: w, .. }, Ty::Named { args: h, .. })
        | (Ty::Variant(_, _, w), Ty::Variant(_, _, h)) => all(w, h),
        _ => None,
    }
}

/// Whether two types that are the same one promise different things of what a view struct owns.
pub fn lends_apart(table: &TypeTable, a: &Ty, b: &Ty) -> bool {
    lends_inside(table, a, b).is_some() || lends_inside(table, b, a).is_some()
}

/// The type at the end of `steps` from a `ty`, where they are fields and elements.
fn after(table: &TypeTable, ty: &Ty, steps: &[TieStep]) -> Option<Ty> {
    steps.iter().try_fold(ty.clone(), |ty, step| match step {
        TieStep::Field(f) => {
            let Ty::Named { sym, args } = ty.peeled() else { return None };
            let field = table.struct_sig(*sym)?.fields.iter().find(|x| x.name == f.name)?;
            Some(table.field_types(*sym, args, std::slice::from_ref(field)).remove(0))
        }
        TieStep::Elements(_) => elements_in(table, &ty).flatten(),
        _ => None,
    })
}

/// Whether `steps` from a view struct `ty` stay in what it owns, and so never go through a view.
fn is_its_own(table: &TypeTable, ty: &Ty, steps: &[TieStep], depth: usize) -> bool {
    let views = |t: &Ty| points(t) || matches!(t, Ty::ConstStr | Ty::ConstSlice(_));
    let mut ty = ty.clone();
    for (i, step) in steps.iter().enumerate() {
        if i > 0 && views(&ty) {
            return false;
        }
        match step {
            // Under a view that is what it views. Under a part, what the part owns is there too.
            TieStep::Tie(t) if t.name == "*" => return i > 0 && !views(&ty),
            TieStep::Tie(t) => {
                let Ty::Named { sym, .. } = ty.peeled() else { return false };
                // A container's own, as a pointer of a struct that is no view struct is.
                if !table.is_view_struct(*sym) {
                    return t.name != "home";
                }
                let decls = tie_decls(table, *sym);
                let named = decls.iter().filter(|d| d.name.as_deref() == Some(&*t.name));
                return depth < MAX_DEPTH
                    && named.flat_map(|d| &d.paths).any(|p| {
                        let field = std::iter::once(TieStep::Field(p.root.clone()));
                        let steps: Vec<_> = field.chain(p.steps.iter().cloned()).collect();
                        is_its_own(table, &ty, &steps, depth + 1)
                    });
            }
            TieStep::Keyed(..) => return true,
            TieStep::Field(_) | TieStep::Elements(_) => {
                match after(table, &ty, std::slice::from_ref(step)) {
                    Some(next) => ty = next,
                    // A map's entries, which are its own.
                    None => return matches!(step, TieStep::Elements(_)),
                }
            }
        }
    }
    !steps.is_empty() && !views(&ty) && !table.placed_as_view(&ty)
}

/// Whether `sig` is a C or C++ function whose result elision would tie to nothing but raw
/// pointers it is given, `int& first_score(Person*)`: a pointer says nothing of how long
/// what it points at lives, and a handle may be freed while the result is held, so the
/// result has no tie a caller can trust (spec §15.2, T-0378). A slice a recipe's `spans`
/// made, a reference or a receiver is a tie.
pub fn foreign_untied(table: &TypeTable, sig: &crate::FnSig) -> bool {
    let mut inputs = sig.params.iter().filter(|p| view_input(table, &p.ty)).peekable();
    sig.kills_unknown
        && sig.has_body
        && sig.takes_self.is_none()
        && sig.ret_ties.is_empty()
        && inputs.peek().is_some()
        && inputs.all(|p| matches!(p.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
}

/// Whether a value of `t` holds a view whose `leaf` is true, as [`holds_view`] walks it.
/// `view_params` counts a `view` parameter and a projection of a `view type` as views,
/// since either may be given one.
fn holds(
    table: &TypeTable,
    t: &Ty,
    generic: bool,
    leaf: &dyn Fn(&Ty) -> bool,
    view_params: bool,
    depth: usize,
) -> bool {
    if depth > MAX_DEPTH {
        return true;
    }
    let inner = |t: &Ty| holds(table, t, generic, leaf, view_params, depth + 1);
    match t {
        Ty::Tuple(parts) => parts.iter().any(inner),
        Ty::Each(e) => inner(&e.ty),
        Ty::Optional(t) | Ty::Array { elem: t, .. } => inner(t),
        // A list of views holds them behind its pointer, as no field shows (T-0313).
        Ty::Named { sym, args } if table.view_by_args(*sym, args) => args.iter().any(inner),
        // A raw pointer in a field says nothing of what it views, except in a view struct that
        // names it in a tie: every value of that one is made in what the tie says (T-1137).
        Ty::Named { sym, args } => table.struct_sig(*sym).is_some_and(|s| {
            let tied = |i: usize| table.is_view_struct(*sym) && names_field(s, i);
            table.fields_seen(*sym, args, &s.fields).enumerate().any(|(i, f)| match &*f {
                Ty::Ptr { mutable, inner } if tied(i) => {
                    leaf(&Ty::Ref { mutable: *mutable, inner: inner.clone() })
                }
                Ty::OwnPtr { .. } => false,
                // So of an array of them, `[4]^mut c::Buffer` (T-1150).
                f if !tied(i) && only_pointers(f) => false,
                f => inner(f),
            })
        }),
        Ty::Param(p) => generic || (view_params && p.view),
        Ty::Assoc(_) => view_params && table.placed_as_view(t),
        _ => leaf(t),
    }
}

/// Whether `t` is a raw pointer, or an array of them.
fn only_pointers(t: &Ty) -> bool {
    match t {
        Ty::Ptr { .. } | Ty::OwnPtr { .. } => true,
        Ty::Array { elem, .. } => only_pointers(elem),
        _ => false,
    }
}

/// Whether a tie of `s` says what its field `i` refers to, `tie @list = raw`.
fn names_field(s: &crate::StructSig, i: usize) -> bool {
    s.ties.iter().flat_map(|t| &t.paths).any(|p| p.root.name == s.fields[i].name)
}

/// A result that holds a view and says nothing of where: wrong unless there is exactly one
/// view input for it to be in (spec §6.7).
pub struct UntiedResult {
    pub error: Error,
    /// ` in (a, b)`, to insert after the result's type: every input, which is never wrong,
    /// for the author to narrow. `None` where the source cannot take it.
    pub fix: Option<(Span, String)>,
    /// Whether `dz fix` applies the fix: the `@*` a method with no body must say.
    pub certain: bool,
}

/// Whether only a function with a body may be written there: neither a trait's nor a `virtual` one.
fn must_have_body(scope: &Scope<'_>) -> bool {
    let of_trait = |sym| scope.res.symbol(sym).kind == dz_resolve::SymbolKind::Trait;
    scope.sig.dispatch != dz_ast::Dispatch::Virtual && !scope.privileged.is_some_and(of_trait)
}

/// Every reference a function returns is tied to something its caller can see die: with no
/// `in`, the result is in its one view input, so none or several is an error. A result that
/// holds a view only through a plain type parameter needs no tie, since `T` is never a view
/// (D-0093, point 8); a raw pointer or `cstr` with no input, which may own what it points at, as one made in
/// `unsafe` does, a result that may come out of a view a parameter holds by value, and an
/// `extern fn` with no input, whose result is C's memory, outside what the checker sees.
pub fn untied_result(scope: &Scope<'_>, f: &dz_ast::FnDecl) -> Option<UntiedResult> {
    let ret = &scope.sig.ret;
    // `in self@home` says where too: a view taken out of a list of views points where it did
    // in `self` (T-0313).
    if !scope.sig.ret_ties.is_empty()
        || !scope.sig.ret_home.is_empty()
        || !holds_view(scope.table, ret, false)
    {
        return None;
    }
    let ret_span = f.ret.as_ref().map_or(f.name.span, |r| r.span);
    // Every token a macro wrote is at its invocation (§12), so the result's type does not
    // follow the function's name, and a fix belongs in the macro.
    let fixable = ret_span.end > f.name.span.end;
    let mut inputs = Vec::new();
    if scope.sig.takes_self.is_some() {
        inputs.push("self".to_owned());
    }
    inputs.extend(
        scope.sig.params.iter().filter(|p| view_input(scope.table, &p.ty)).map(|p| p.name.clone()),
    );
    let shown = crate::type_name(scope.res, ret);
    let name = scope.name;
    match inputs.len() {
        // One input, and a body to say where in it: the ownership check names the place the
        // body returns, which is narrower than anything said here (D-0155, T-0463). With no
        // body, a trait's method or an abstract one, nothing narrower can be known, so the
        // result is anywhere in its input, which is what `@*` says. An `extern fn`'s result
        // is C's memory.
        1 if f.body.is_some() || f.is_extern => None,
        // A function that must have a body and has none is told that (`DZ0556`).
        1 if must_have_body(scope) => None,
        1 => {
            let clause = format!("in {}@*", inputs[0]);
            Some(UntiedResult {
                error: error(
                    codes::RESULT_IN_MISSING,
                    ret_span,
                    format!("`{name}` returns `{shown}`, which holds a view, and says no `in`"),
                    "no `in` says where this points",
                    format!(
                        "a method with no body cannot show where in `{}` its result is, so it \
                         says anywhere: `{clause}`; an implementation may say less (spec §6.7)",
                        inputs[0]
                    ),
                ),
                fix: fixable.then(|| (Span::at(ret_span.end as usize), format!(" {clause}"))),
                certain: true,
            })
        }
        0 => {
            // Only a reference, slice or `str` must be tied; raw pointers and `cstr`s, on
            // their own or in an aggregate, may not be views at all, and neither may what
            // a `view` parameter is given.
            let tied = |t: &Ty| matches!(t, Ty::Ref { .. } | Ty::Slice { .. } | Ty::Str | Ty::CStr);
            // `^str` and `^[]T` are pointers, which may be untied as any pointer may.
            let pointer =
                matches!(ret, Ty::Optional(i) if matches!(**i, Ty::Str | Ty::Slice { .. }));
            if pointer
                || !holds(scope.table, ret, false, &tied, false, 0)
                || scope.sig.params.iter().any(|p| holds_view(scope.table, &p.ty, false))
            {
                return None;
            }
            // Text from nowhere is usually a literal's, which is what `const &str` says;
            // but the body may build it some other way, so it is only offered.
            let fix = (fixable && *ret == Ty::Str).then(|| (ret_span, "const &str".to_owned()));
            Some(UntiedResult {
                error: error(
                    codes::RESULT_TIED_TO_NOTHING,
                    ret_span,
                    format!(
                        "`{name}` returns `{shown}`, which holds a view, but takes nothing it \
                         could point into"
                    ),
                    "points into nothing its caller can see",
                    "return text that never dies as `const &str`, return something owned \
                     (`String`, `List`), take what the result points into as a parameter, or \
                     name the static it points into, `in SCORES.list@items` (spec §6.7)",
                ),
                fix,
                certain: false,
            })
        }
        _ => {
            let listed = inputs.iter().map(|i| format!("`{i}`")).collect::<Vec<_>>().join(" or ");
            let all = format!("in ({})", inputs.join(", "));
            let fix = fixable.then(|| (Span::at(ret_span.end as usize), format!(" {all}")));
            Some(UntiedResult {
                error: error(
                    codes::RESULT_TIE_AMBIGUOUS,
                    ret_span,
                    format!(
                        "`{name}` returns `{shown}`, which may point into {listed}: the \
                         signature must say which"
                    ),
                    "no `in` says where this points",
                    format!(
                        "say what the result points into after its type: `in {}`, or `{all}` \
                         if it may be in any of them (spec §6.7)",
                        inputs[0]
                    ),
                ),
                fix,
                certain: false,
            })
        }
    }
}

/// A mistake in a function type's clauses, and the edit that mends it where one is certain.
pub struct FnTypeError {
    pub error: Error,
    /// ` in p@*`, inserted after the type's result: what a result with no `in` meant before
    /// D-0155 reached function types (T-0465), so applying it changes no program's meaning.
    pub fix: Option<(Span, String)>,
}

impl From<Error> for FnTypeError {
    fn from(error: Error) -> Self {
        FnTypeError { error, fix: None }
    }
}

/// [`untied_result`] for a function type, written at `span`: a result holding a view says
/// `in`, as a declaration's does (D-0155, T-0465), so none is an error, with the same
/// exemptions. `ret_end` is where the type's result ends in the source, when it is known:
/// with one view input, and that input named, the `in` to write is certain.
fn untied_fn_type(
    scope: &Scope<'_>,
    names: &[String],
    span: Span,
    ret_end: Option<u32>,
) -> Option<FnTypeError> {
    let sig = scope.sig;
    // `in x@home` says where too (T-0313).
    if !sig.ret_ties.is_empty()
        || !sig.ret_home.is_empty()
        || !holds_view(scope.table, &sig.ret, false)
    {
        return None;
    }
    let inputs: Vec<String> = sig
        .params
        .iter()
        .enumerate()
        .filter(|(_, p)| view_input(scope.table, &p.ty))
        .map(|(i, _)| match names.get(i).filter(|n| !n.is_empty()) {
            Some(n) => format!("`{n}`"),
            None => format!("its parameter {}", i + 1),
        })
        .collect();
    let shown = crate::type_name(scope.res, &sig.ret);
    match inputs.len() {
        1 => {
            // Unlike a declaration's, a function type's result has no body to say where in
            // its input it is, so the clause that keeps the old reading is `@*`; the author
            // may narrow it, and every function stored in it is then held to less.
            let at = sig.params.iter().position(|p| view_input(scope.table, &p.ty));
            let name = at.and_then(|i| names.get(i)).filter(|n| !n.is_empty());
            let (help, fix) = match name {
                Some(n) => {
                    let clause = format!("in {n}@*");
                    (
                        format!(
                            "say where in `{n}` a function stored here may return: `{clause}` \
                             is anywhere in it, what it owns included; a narrower place, as a \
                             declaration's `in` names one, holds every function stored here to \
                             it (spec §6.7)"
                        ),
                        ret_end.map(|end| (Span::at(end as usize), format!(" {clause}"))),
                    )
                }
                None => (
                    "name the parameter and say where in it the result points: `fn(a: &T) -> \
                     &T in a@*` is anywhere in `a` (spec §6.7)"
                        .to_owned(),
                    None,
                ),
            };
            Some(FnTypeError {
                error: error(
                    codes::RESULT_IN_MISSING,
                    span,
                    format!(
                        "this function type returns `{shown}`, which holds a view, and says no \
                         `in`"
                    ),
                    "no `in` says where this points",
                    help,
                ),
                fix,
            })
        }
        0 => {
            let tied = |t: &Ty| matches!(t, Ty::Ref { .. } | Ty::Slice { .. } | Ty::Str | Ty::CStr);
            if !holds(scope.table, &sig.ret, false, &tied, false, 0)
                || sig.params.iter().any(|p| holds_view(scope.table, &p.ty, true))
            {
                return None;
            }
            Some(FnTypeError::from(error(
                codes::RESULT_TIED_TO_NOTHING,
                span,
                format!(
                    "this function type returns `{shown}`, which holds a view, but takes nothing \
                     it could point into"
                ),
                "points into nothing its caller can see",
                "a function stored here could only return memory that never dies: make the \
                 result `const &str`, something owned (`String`, `List`), or take what it \
                 points into as a parameter (spec §6.7)",
            )))
        }
        _ => {
            let named = names.len() == sig.params.len() && names.iter().all(|n| !n.is_empty());
            let help = if named {
                let all = sig
                    .params
                    .iter()
                    .filter(|p| view_input(scope.table, &p.ty))
                    .map(|p| p.name.as_str())
                    .collect::<Vec<_>>();
                format!(
                    "say what the result points into after its type: `in {}`, or `in ({})` if \
                     it may be in any of them (spec §6.7)",
                    all[0],
                    all.join(", ")
                )
            } else {
                "name the parameters and say which the result points into: `fn(a: &T, b: &T) \
                 -> &T in a`, or `in (a, b)` if it may be in either (spec §6.7)"
                    .to_owned()
            };
            Some(FnTypeError::from(error(
                codes::RESULT_TIE_AMBIGUOUS,
                span,
                format!(
                    "this function type returns `{shown}`, which may point into {}: the type \
                     must say which",
                    inputs.join(" or ")
                ),
                "no `in` says where this points",
                help,
            )))
        }
    }
}

fn points_nowhere(scope: &Scope<'_>, what: &str, t: &Ty, span: Span) -> Error {
    let n = crate::type_name(scope.res, t);
    error(
        codes::TIE_ON_NON_REFERENCE,
        span,
        format!("{what} has type `{n}`, which points into nothing"),
        "nothing to say this of",
        "`in` says where a reference, a pointer, a slice or a `str` points (spec §6.7)",
    )
}

/// `@home` at the end of `path` (D-0097): whether a parsed path is one, so a result's `in`
/// can be told apart as saying where an owned value lives.
pub fn ends_at_home(path: &TiePath) -> bool {
    matches!(path.steps.last(), Some(TieStep::Tie(t)) if t.name == "home")
}

/// `@home` in `path` where it means nothing, and why.
fn home_misplaced(path: &TiePath, why: &str) -> Error {
    let span = path
        .steps
        .iter()
        .find_map(|s| match s {
            TieStep::Tie(t) if t.name == "home" => Some(t.span),
            _ => None,
        })
        .unwrap_or(path.span);
    error(
        codes::HOME_MISPLACED,
        span,
        format!("`@home` cannot be named here: {why}"),
        "`@home` here",
        "`@home` ends a path after a result's `in`, for an owned result taken out of an input: \
         `-> T in xs@home` (D-0097)",
    )
}

/// Whether `path` ends at `@*`: anywhere in the value, what it owns included (T-0460).
pub fn ends_anywhere(path: &TiePath) -> bool {
    matches!(path.steps.last(), Some(TieStep::Tie(t)) if t.name == "*")
}

/// `@*` in `path` anywhere but at the end of a result's `in`, and why.
fn anywhere_misplaced(path: &TiePath, why: &str) -> Error {
    let span = path
        .steps
        .iter()
        .find_map(|s| match s {
            TieStep::Tie(t) if t.name == "*" => Some(t.span),
            _ => None,
        })
        .unwrap_or(path.span);
    error(
        codes::ANYWHERE_MISPLACED,
        span,
        format!("`@*` cannot be named here: {why}"),
        "`@*` here",
        "`@*` says a result may be anywhere in a value, what it owns included: `-> &T in \
         self@*` (spec §6.7)",
    )
}

/// Whether a value of `t`, or what `t` refers to, may own memory from an allocator, and so
/// have a home (D-0097). A type parameter may; a reference or pointer is asked of what it
/// points at, and an optional of what it holds.
pub fn owns_memory(table: &TypeTable, t: &Ty) -> bool {
    match t.peeled() {
        Ty::Optional(inner) | Ty::Fallible(inner) => owns_memory(table, inner),
        // A trait's `self` in its declaration, which an implementation may give memory.
        Ty::Named { sym, .. } if matches!(table.get(*sym), Some(crate::ItemSig::Trait(_))) => true,
        other => table.needs_drop(other),
    }
}

/// Whether what is sent is a `&T` or a `[]T` parameter itself, to something that holds views:
/// `sends s to v` of a `v: &mut List<&T>`. The reference was given by value, as a `&str` is,
/// and it is what the list then holds, not what it points at (T-0914).
fn gives_a_view(scope: &Scope<'_>, tie: &Tie, to: &TiePath) -> bool {
    let Root::Param(i) = tie.root else { return false };
    if !tie.steps.is_empty() || !scope.table.stored_as_view(&scope.sig.params[i].ty) {
        return false;
    }
    let holder = match resolve(scope, to).map(|t| t.root) {
        Ok(Root::SelfValue) => scope.self_ty.as_ref(),
        Ok(Root::Param(i)) => Some(&scope.sig.params[i].ty),
        _ => None,
    };
    holder.is_some_and(|t| scope.table.stored_as_view(t.peeled()))
}

/// A `sends` path (D-0097). What is sent, `giving`, comes from something the function owns
/// (a by-value parameter) or can change (a `&mut` parameter, `&mut self`, a static); what
/// it is sent to, the function must be able to change.
fn sendable(scope: &Scope<'_>, tie: &Tie, path: &TiePath, giving: bool) -> Result<(), Error> {
    let (what, ty) = match tie.root {
        Root::Static(_) => return Ok(()),
        Root::SelfValue => {
            if scope.sig.takes_self == Some(true) {
                return Ok(());
            }
            ("`self`".to_owned(), "taken as `&self`".to_owned())
        }
        Root::Param(i) => {
            let p = &scope.sig.params[i];
            let by_value = !matches!(p.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. });
            if (giving && by_value)
                || matches!(
                    p.ty,
                    Ty::Ref { mutable: true, .. }
                        | Ty::Ptr { mutable: true, .. }
                        | Ty::Slice { mutable: true, .. }
                )
            {
                return Ok(());
            }
            let n = crate::type_name(scope.res, &p.ty);
            (format!("`{}`", p.name), format!("taken as `{n}`"))
        }
    };
    let message = if giving {
        format!("`{}` sends from {what}, which it neither owns nor can change", scope.name)
    } else {
        format!("`{}` sends to {what}, which it cannot change", scope.name)
    };
    Err(error(
        codes::SENDS_NEEDS_MUT,
        path.root.span,
        message,
        ty,
        "a function sends what it was given by value, or takes through a `&mut` parameter or \
         `&mut self`, into a `&mut` parameter, `&mut self` or a static (D-0097)",
    ))
}

/// A `lends` name: a whole parameter through which the function can change its caller's
/// memory, a `&mut`, `[]mut` or `^mut` one, `&mut self`, or a view taken by value, which
/// points into the caller's (spec §22.12). A part is the parameter's to lend, and what is
/// given by value or lent as `&` cannot be grown by another thread.
fn lendable(scope: &Scope<'_>, tie: &Tie, path: &TiePath) -> Result<(), Error> {
    let bad = |label: String, help: &str| {
        Err(error(
            codes::LENDS_WHAT_IT_CANNOT_CHANGE,
            path.span,
            format!("`{}` cannot lend `{}`", scope.name, dz_ast::dump::tie_path_str(path)),
            label,
            help,
        ))
    };
    const HELP: &str = "`lends` names a parameter the function can change its caller's memory \
                        through, `&mut` or `&mut self`, that a call in a `parallel` block may \
                        change; what it owns or only reads needs nothing (spec §22.12)";
    if !tie.steps.is_empty() {
        return bad(
            "a part of a parameter".to_owned(),
            "`lends` names a whole parameter, which its callers place, never a part of one \
             (spec §22.12)",
        );
    }
    match tie.root {
        Root::Static(_) => bad("a static".to_owned(), HELP),
        Root::SelfValue if scope.sig.takes_self == Some(true) => Ok(()),
        Root::SelfValue => bad("taken as `&self`".to_owned(), HELP),
        Root::Param(i) => {
            let ty = &scope.sig.params[i].ty;
            let changes = matches!(
                ty,
                Ty::Ref { mutable: true, .. }
                    | Ty::Ptr { mutable: true, .. }
                    | Ty::Slice { mutable: true, .. }
            ) || (scope.table.placed_as_view(ty)
                && holds_view(scope.table, ty, true));
            if changes {
                Ok(())
            } else {
                bad(format!("taken as `{}`", crate::type_name(scope.res, ty)), HELP)
            }
        }
    }
}

/// A `kills` path must start where the function can change something: a `&mut` or `^mut`
/// parameter, or `&mut self`. What it was given by value is its own, and its callers never
/// see that die.
fn changeable(scope: &Scope<'_>, tie: &Tie, path: &TiePath) -> Result<(), Error> {
    let (what, ty) = match tie.root {
        // Anything may change a static, which is why its clause says so (D-0094 point 7).
        Root::Static(_) => return Ok(()),
        Root::SelfValue => {
            if scope.sig.takes_self == Some(true) {
                return Ok(());
            }
            ("`self`".to_owned(), "taken as `&self`".to_owned())
        }
        Root::Param(i) => {
            let p = &scope.sig.params[i];
            if matches!(
                p.ty,
                Ty::Ref { mutable: true, .. }
                    | Ty::Ptr { mutable: true, .. }
                    | Ty::Slice { mutable: true, .. }
            ) {
                return Ok(());
            }
            let n = crate::type_name(scope.res, &p.ty);
            (format!("`{}`", p.name), format!("taken as `{n}`"))
        }
    };
    Err(error(
        codes::KILLS_NEEDS_MUT,
        path.root.span,
        format!("`{}` kills through {what}, which it cannot change", scope.name),
        ty,
        "a function kills only through a `&mut` or `^mut` parameter, or `&mut self`; what it \
         takes by value is its own, and dies with it (spec §6.7)",
    ))
}

/// The parameter and the fields, elements and ties `path` names (spec §6.7).
pub fn resolve(scope: &Scope<'_>, path: &TiePath) -> Result<Tie, Error> {
    // A method named as a value, `let f = Shelf::add`, has a function type whose first
    // parameter is the receiver, named `self`, with its clauses kept as written (spec §8.1).
    // There `self` is that parameter, as any other is; no program can name a parameter
    // `self`, so nothing else makes such a signature (T-0329).
    let receiver_param = match scope.sig.takes_self {
        None => scope.sig.params.iter().position(|p| p.name == "self"),
        Some(_) => None,
    };
    let (root, ty) = if let (true, Some(i)) = (path.root.name == "self", receiver_param) {
        (Root::Param(i), scope.sig.params[i].ty.clone())
    } else if path.root.name == "self" {
        match (&scope.sig.takes_self, &scope.self_ty) {
            (Some(_), Some(t)) => (Root::SelfValue, t.clone()),
            _ => {
                return Err(error(
                    codes::TIE_PATH_UNRESOLVED,
                    path.root.span,
                    format!("`{}` has no `self`", scope.name),
                    "not a method",
                    "a tie path starts at one of the function's parameters, or at `self` in a \
                     method (spec §6.7)",
                ))
            }
        }
    } else {
        let param = match path.module.is_empty() {
            true => scope.sig.params.iter().position(|p| p.name == path.root.name),
            false => None,
        };
        match (param, static_root(scope, path)) {
            (Some(i), _) => (Root::Param(i), scope.sig.params[i].ty.clone()),
            (None, Some(sym)) => (Root::Static(sym), static_visible(scope, sym, path)?),
            (None, None) => {
                let written = path.root_spelling();
                return Err(error(
                    codes::TIE_PATH_UNRESOLVED,
                    path.root.span,
                    format!("`{written}` is not a parameter of `{}`, or a static", scope.name),
                    "no parameter or static of this name",
                    "a tie path starts at one of the function's parameters, at `self` in a \
                     method, or at a static (spec §6.7)",
                ));
            }
        }
    };
    let mut w = Walker::of(scope);
    w.dispatched_self = matches!(root, Root::SelfValue)
        && (scope.sig.dispatch != dz_ast::Dispatch::Static
            || matches!(ty.peeled(), Ty::Named { sym, .. }
                if scope.table.abstract_method(*sym).is_some()));
    let (steps, _, _) = w.walk(ty, &path.steps, 0)?;
    Ok(Tie { root, steps })
}

/// The static `path`'s root names, as the signature's declaration resolved it.
fn static_root(scope: &Scope<'_>, path: &TiePath) -> Option<SymbolId> {
    let written: Vec<&str> =
        path.module.iter().map(|m| m.name.as_str()).chain([path.root.name.as_str()]).collect();
    scope
        .sig
        .statics
        .iter()
        .find(|(w, _)| w.iter().map(String::as_str).eq(written.iter().copied()))
        .map(|(_, sym)| *sym)
}

/// A static's type, once it is known that every caller of the function can name it: each
/// one names it in a clause of its own, up to `main` (spec §6.7).
fn static_visible(scope: &Scope<'_>, sym: SymbolId, path: &TiePath) -> Result<Ty, Error> {
    let s = scope.res.symbol(sym);
    let vis = if s.vis == Vis::Public { Vis::Public } else { Vis::Module };
    // Nothing calls the handler of an event but its library, which names nothing of the program (§3.1).
    if !scope.sig.entry_point && !Walker::of(scope).sees_item(s.module, vis) {
        return Err(error(
            codes::TIE_PATH_NOT_VISIBLE,
            path.root.span,
            format!(
                "`{}` is less visible than `{}`, whose callers must see it",
                path.root_spelling(),
                scope.name
            ),
            "not visible to every caller",
            format!(
                "every caller of `{}` names what it kills in a clause of its own: make the \
                 static `pub`, or the function no more visible than the static (spec §6.7)",
                scope.name
            ),
        ));
    }
    Ok(match scope.table.get(sym) {
        Some(crate::ItemSig::Static(ty)) => ty.clone(),
        _ => Ty::Error,
    })
}

/// A path in one of `sym`'s `tie` declarations, at type arguments `args`: the steps from
/// the type itself, the root field first, and the type it ends at. The third part is why
/// nothing further can be named past it, when that is so; a path ending at a pointer field
/// names the memory behind it, so that is one such end (spec §6.7).
pub fn export_path(
    table: &TypeTable,
    res: &Resolution,
    sym: SymbolId,
    args: &[Ty],
    path: &TiePath,
) -> Result<(Vec<Step>, Ty, Option<String>), Error> {
    // The types the declaration's keyed steps name, `m_sets[SparseSet<T>]`, at `args`.
    let map: std::collections::HashMap<u32, Ty> =
        table.type_params(sym).iter().map(|p| p.param.id).zip(args.iter().cloned()).collect();
    let declared = table.struct_sig(sym).into_iter().flat_map(|s| &s.ties);
    let keys: Vec<(Span, Ty)> = declared
        .filter(|t| t.paths.iter().any(|p| p.span == path.span))
        .flat_map(|t| &t.keys)
        .map(|(span, key)| (*span, dz_hir::ty::substitute(key, &map)))
        .collect();
    export_path_at(table, res, sym, args, path, Some((&keys, None)), 0)
}

/// A path of `sym`'s keyed tie `tie`, `tie @[T] = m_sets[T]`, for the key `key`: its keyed
/// steps name `key` where they name `T` (spec §22.8).
pub fn export_keyed_path(
    table: &TypeTable,
    res: &Resolution,
    sym: SymbolId,
    args: &[Ty],
    tie: &TieSig,
    path: &TiePath,
    key: &Ty,
) -> Result<(Vec<Step>, Ty, Option<String>), Error> {
    let bound = tie.key.as_ref().map(|p| (p.id, key.clone()));
    export_path_at(table, res, sym, args, path, Some((&tie.keys, bound)), 0)
}

/// What a value of `ty` keeps for the type `key`, when that is a `key` itself: `std`'s
/// `TypeMap` stores one, and a type whose `tie @[T]` is such a part, `m_sets[T]`, stores it
/// there, so a path may go on into it, `m_sets[SparseSet<Health>]@items` (spec §22.8).
pub fn part_type(table: &TypeTable, res: &Resolution, ty: &Ty, key: &Ty) -> Option<Ty> {
    let Ty::Named { sym, .. } = ty else { return None };
    let tie = table.struct_sig(*sym)?.keyed_tie.as_ref()?;
    let type_map = res.symbol(*sym).module == res.prelude && res.symbol(*sym).name == "TypeMap";
    let through = matches!(tie.paths.first()?.steps.last(), Some(TieStep::Keyed(..)));
    (type_map || through).then(|| key.clone())
}

#[allow(clippy::type_complexity)]
fn export_path_at(
    table: &TypeTable,
    res: &Resolution,
    sym: SymbolId,
    args: &[Ty],
    path: &TiePath,
    keyed: Option<(&[(Span, Ty)], Option<(u32, Ty)>)>,
    depth: usize,
) -> Result<(Vec<Step>, Ty, Option<String>), Error> {
    let mut w = Walker::inside(table, res, sym);
    if let Some((keys, bound)) = keyed {
        w.keys = keys;
        w.bound = bound;
    }
    if depth > MAX_DEPTH {
        return Err(error(
            codes::TIE_PATH_UNRESOLVED,
            path.span,
            format!("the ties of `{}` stand for each other without end", w.name),
            "part of a cycle",
            "a tie names memory the type holds; name the fields themselves (spec §6.7)",
        ));
    }
    if path.root.name == "self" {
        return Err(error(
            codes::TIE_PATH_UNRESOLVED,
            path.root.span,
            "a tie stands for memory inside the type, so its path starts at a field".into(),
            "not a field",
            "name one of the type's fields: `tie @items = m_data` (spec §6.7)",
        ));
    }
    let mut steps = Vec::with_capacity(path.steps.len() + 1);
    steps.push(TieStep::Field(path.root.clone()));
    steps.extend(path.steps.iter().cloned());
    let (out, ty, mut ended) = w.walk(Ty::Named { sym, args: args.to_vec() }, &steps, depth)?;
    if out.contains(&Step::Home) {
        return Err(home_misplaced(
            path,
            "a tie stands for memory inside the type, which a home is not",
        ));
    }
    if out.contains(&Step::Anywhere) {
        return Err(anywhere_misplaced(path, "a tie names one place in the type"));
    }
    if ended.is_none() && matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
        ended = Some(format!("the memory `{}` points into", path.root.name));
    }
    Ok((out, ty, ended))
}

impl Walker<'_> {
    /// `steps` from a value of type `ty`: what each names, the type at the end, and why the
    /// path can go no further, when it cannot.
    fn walk(
        &self,
        mut ty: Ty,
        path: &[TieStep],
        depth: usize,
    ) -> Result<(Vec<Step>, Ty, Option<String>), Error> {
        let mut steps = Vec::new();
        // Set once a step names something a path cannot reach into, with why.
        let mut ended: Option<String> = None;
        // The path is at a tie of fields of different types: `@*` is still under all of them.
        let mut several = false;
        // The value is a pointer held in a field, whose `[*]` is the memory behind it.
        let mut pointer_field = false;
        for step in path {
            let span = match step {
                TieStep::Field(f) | TieStep::Tie(f) => f.span,
                TieStep::Elements(s) | TieStep::Keyed(_, s, _) => *s,
            };
            let under = matches!(step, TieStep::Tie(t) if t.name == "*") && several;
            if let Some(why) = ended.as_ref().filter(|_| !under) {
                return Err(error(
                    codes::TIE_PATH_UNRESOLVED,
                    span,
                    format!("a tie path ends at {why}"),
                    "nothing further to name",
                    "end the path where it is; it already names all of that memory (spec §6.7)",
                ));
            }
            match step {
                TieStep::Field(f) => {
                    ty = self.field(&ty, &f.name, f.span)?;
                    pointer_field = matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
                    steps.push(Step::Field(f.name.clone()));
                }
                // `@home`, which no struct declares (D-0097): whether it may stand where it
                // does is the caller's to say, from the `Step::Home` it finds.
                TieStep::Tie(t) if t.name == "home" => {
                    let dispatched = self.dispatched_self && steps.is_empty();
                    if !dispatched && !owns_memory(self.table, &ty) {
                        let n = crate::type_name(self.res, ty.peeled());
                        return Err(error(
                            codes::HOME_MISPLACED,
                            t.span,
                            format!("`{n}` owns no memory, so it has no home"),
                            "nothing here has a home",
                            "`@home` names the region or heap a value that owns memory was placed \
                             in (D-0097)",
                        ));
                    }
                    ended = Some("`@home`, which names where the memory is".to_owned());
                    steps.push(Step::Home);
                }
                // `@*`: all of the value, so nothing goes on from it. Where it may stand is the
                // caller's to say, from the `Step::Anywhere` it finds, as for `@home`.
                TieStep::Tie(t) if t.name == "*" => {
                    ended = Some("`@*`, which names all of it".to_owned());
                    several = false;
                    steps.push(Step::Anywhere);
                }
                TieStep::Tie(t) => {
                    let parts = self.tie(&ty, &t.name, t.span, depth)?;
                    if let Some(why) = parts.iter().find_map(|(_, why)| why.clone()) {
                        ended = Some(format!("`@{}`, {why}", t.name));
                    } else if parts.iter().any(|(p, _)| *p != parts[0].0) {
                        // A tie standing for several places names all their memory at once;
                        // a path can go on into them only where there is one type to go on
                        // into.
                        several = true;
                        ended =
                            Some(format!("`@{}`, which ties fields of different types", t.name));
                    }
                    ty = parts.into_iter().next().map(|(t, _)| t).unwrap_or(Ty::Error);
                    pointer_field = false;
                    steps.push(Step::Tie(t.name.clone()));
                }
                // `@[Position]` or `[T]`: one type's part (spec §22.8). A type that declares
                // `tie @[T]` has it as a tie, which ends the path; a value with elements
                // keeps an element per key.
                TieStep::Keyed(_, s, _) => {
                    let key = Key(self.key_at(*s));
                    let keyed = match ty.peeled() {
                        Ty::Named { sym, .. } => {
                            self.table.struct_sig(*sym).is_some_and(|s| s.keyed_tie.is_some())
                        }
                        _ => false,
                    };
                    if keyed {
                        let part = part_type(self.table, self.res, ty.peeled(), &key.0);
                        if part.is_none() {
                            let n = crate::type_name(self.res, ty.peeled());
                            ended = Some(format!("`{n}`'s part for one type"));
                        }
                        steps.push(Step::KeyedTie(key));
                        ty = part.unwrap_or(Ty::Error);
                    } else if let Some(Some(elem)) = elements_in(self.table, &ty) {
                        steps.push(Step::KeyedElements(key));
                        ty = elem;
                    } else {
                        let n = crate::type_name(self.res, ty.peeled());
                        return Err(error(
                            codes::TIE_PATH_UNRESOLVED,
                            *s,
                            format!("`{n}` keeps no part per type"),
                            "nothing for `[…]` to name",
                            "a keyed step names one type's part of a type that declares `tie \
                             @[T] = …`, or one element of a value with elements (spec §22.8)",
                        ));
                    }
                    pointer_field = false;
                }
                TieStep::Elements(s) => {
                    match (&ty, pointer_field) {
                        // A pointer field's `[*]` is the array it points at.
                        (Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }, true) => {
                            ty = (**inner).clone();
                        }
                        // A pointer to a value with no elements, a parameter `state: ^mut
                        // ChannelState<T>`: its `[*]` is the value behind it, which the flow
                        // pass already names so when the body destroys it (T-0434).
                        (Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }, false)
                            if elements_in(self.table, &ty).is_none() =>
                        {
                            ty = (**inner).clone();
                        }
                        _ => match elements_in(self.table, &ty) {
                            Some(Some(elem)) => ty = elem,
                            // Past a map's entries, into the part of one that can change:
                            // `actors[*].mind` (T-0314). `[*]` alone still names them whole.
                            Some(None) => match entry_type(self.table, &ty) {
                                Some(entry) => ty = entry,
                                None => {
                                    let n = crate::type_name(self.res, ty.peeled());
                                    ended = Some(format!("the entries of `{n}`"));
                                }
                            },
                            None => {
                                let n = crate::type_name(self.res, ty.peeled());
                                return Err(error(
                                    codes::TIE_PATH_UNRESOLVED,
                                    *s,
                                    format!("`{n}` has no elements"),
                                    "nothing for `[*]` to name",
                                    "`[*]` names the elements of an array, a slice, or a type \
                                     with an `Index` or `Iterable` implementation, or what a \
                                     raw pointer points at; a reference's target is named by \
                                     the path without `[*]` (spec §6.7)",
                                ));
                            }
                        },
                    }
                    pointer_field = false;
                    steps.push(Step::Elements);
                }
            }
        }
        Ok((steps, ty, ended))
    }

    /// The type of `ty`'s field `name`, which the path's namer must be able to see.
    fn field(&self, ty: &Ty, name: &str, span: Span) -> Result<Ty, Error> {
        let n = || crate::type_name(self.res, ty.peeled());
        // A type that is not found was reported where it is written: no message, no report.
        if matches!(ty.peeled(), Ty::Error) {
            return Err(error(codes::TIE_PATH_UNRESOLVED, span, String::new(), "", ""));
        }
        let Ty::Named { sym, args } = ty.peeled() else {
            return Err(error(
                codes::TIE_PATH_UNRESOLVED,
                span,
                format!("`{}` has no fields", n()),
                "no field to name",
                "a tie path goes through a struct's fields (spec §6.7)",
            ));
        };
        let fields = self.table.struct_sig(*sym).map(|s| s.fields.as_slice()).unwrap_or_default();
        let Some(f) = fields.iter().find(|f| f.name == name) else {
            return Err(error(
                codes::TIE_PATH_UNRESOLVED,
                span,
                format!("`{}` has no field `{name}`", n()),
                "no such field",
                "a tie path goes through a struct's fields (spec §6.7)",
            ));
        };
        let owner = f.declared_in.unwrap_or(*sym);
        if !self.sees(owner, f.vis) {
            let owner_name = &self.res.symbol(owner).name;
            // A tie is a public name, so it drops a private field's `m_`.
            let tie_name = name.strip_prefix("m_").unwrap_or(name);
            let declare = format!(
                "have `{owner_name}` declare a tie for it, `tie @{tie_name} = {name}`, and name \
                 the tie instead (spec §6.7)"
            );
            return Err(match self.callers {
                Some(_) => error(
                    codes::TIE_PATH_NOT_VISIBLE,
                    span,
                    format!(
                        "`{owner_name}::{name}` is less visible than `{}`, whose callers must \
                         see it",
                        self.name
                    ),
                    "not visible to every caller",
                    format!(
                        "a clause names only what every caller of `{}` can see: make the field \
                         as visible as the function, or {declare}",
                        self.name
                    ),
                ),
                None => error(
                    codes::TIE_PATH_NOT_VISIBLE,
                    span,
                    format!("`{owner_name}::{name}` is private to `{owner_name}`"),
                    "not visible here",
                    format!(
                        "a tie names another type's memory through that type's ties: {declare}"
                    ),
                ),
            });
        }
        let field_ty = self.table.field_types(*sym, args, std::slice::from_ref(f)).remove(0);
        Ok(field_ty)
    }

    /// The type at the end of each path `ty`'s tie `@name` stands for, and why the path
    /// can go no further there, when it cannot. A path that does not resolve is reported
    /// on the declaration, by [`check_struct`], so here it is only an error type.
    fn tie(
        &self,
        ty: &Ty,
        name: &str,
        span: Span,
        depth: usize,
    ) -> Result<Vec<(Ty, Option<String>)>, Error> {
        let mut found = Vec::new();
        if let Ty::Named { sym, args } = ty.peeled() {
            for t in tie_decls(self.table, *sym).iter().filter(|t| t.name.as_deref() == Some(name))
            {
                for path in &t.paths {
                    found.push(
                        export_path_at(self.table, self.res, *sym, args, path, None, depth + 1)
                            .map_or((Ty::Error, None), |(_, ty, why)| (ty, why)),
                    );
                }
            }
        }
        if found.is_empty() {
            let n = crate::type_name(self.res, ty.peeled());
            return Err(error(
                codes::TIE_PATH_UNRESOLVED,
                span,
                format!("`{n}` declares no tie `@{name}`"),
                "no such tie",
                format!(
                    "a type declares a tie among its members, `tie @{name} = m_field`, saying \
                     what memory of its own the tie stands for (spec §6.7)"
                ),
            ));
        }
        Ok(found)
    }

    /// Whether a field of `owner` at `vis` is visible to whoever names the path: they must
    /// reach it, and in a signature it must be at least as visible as the function (§4).
    fn sees(&self, owner: SymbolId, vis: Vis) -> bool {
        let reachable = match vis {
            Vis::Public => true,
            Vis::Module => self.res.symbol(owner).module == self.module,
            Vis::Protected => {
                self.privileged.is_some_and(|p| p == owner || self.table.inherits_from(p, owner))
            }
            Vis::Private => self.privileged == Some(owner),
        };
        reachable && self.callers.is_none_or(|callers| rank(vis) >= rank(callers))
    }

    /// The same for an item of `module` at `vis`, which is `Public` or `Module`.
    fn sees_item(&self, module: ModuleId, vis: Vis) -> bool {
        let reachable = vis == Vis::Public || module == self.module;
        reachable && self.callers.is_none_or(|callers| rank(vis) >= rank(callers))
    }
}

/// The signature a call through a value of function type reads (spec §6.7): its
/// parameters, named as the type names them, its result and where it points, and its
/// clause, the most a function stored in it may kill. A pointer from C has no clause to read.
pub fn fn_type_sig(params: &[Ty], ret: &Ty, kills: &FnKills) -> FnSig {
    type Statics = [(Vec<String>, SymbolId)];
    #[allow(clippy::type_complexity)]
    let (names, results, paths, statics, sends, homes, lends, keys, unknown): (
        &[String],
        &[TiePath],
        &[TiePath],
        &Statics,
        &[dz_ast::Send],
        &[TiePath],
        &[TiePath],
        &[(Span, Ty)],
        bool,
    ) = match kills {
        FnKills::Known { names, results, paths, statics, sends, homes, lends, keys } => {
            (names, results, paths, statics, sends, homes, lends, keys, false)
        }
        FnKills::Unknown => (&[], &[], &[], &[], &[], &[], &[], &[], true),
    };
    FnSig {
        tie_keys: keys.to_vec(),
        params: params
            .iter()
            .enumerate()
            .map(|(i, ty)| ParamSig {
                name: names.get(i).cloned().unwrap_or_default(),
                ty: ty.clone(),
                has_default: false,
                caller_default: None,
                c_cast: None,
                tie: None,
                into: None,
                ty_span: None,
                nonnull: false,
                frees: false,
                span_len: None,
            })
            .collect(),
        ret: ret.clone(),
        fallible: false,
        takes_self: None,
        is_mut: false,
        is_unsafe: false,
        foreign_unsafe: None,
        text_unsafe: None,
        owns_result: false,
        statics: statics.to_vec(),
        // A type's clause names what anyone holding the type can see.
        vis: Vis::Public,
        span: Span::DUMMY,
        generics: Vec::new(),
        has_body: false,
        ret_cast: false,
        dispatch: dz_ast::Dispatch::Static,
        variadic: None,
        ret_ties: results.to_vec(),
        kills: paths.to_vec(),
        kills_span: None,
        kills_unknown: unknown,
        // The type's `#[main_thread]` is read where the value is called (spec §22.5).
        main_thread: false,
        main_thread_span: None,
        no_heap: None,
        no_return: false,
        part_left_out: false,
        entry_point: false,
        any_thread: false,
        // What a function stored in it may send, and whose home its result may be in: a
        // call through the value places by these as by a declaration's (T-0202).
        sends: sends.to_vec(),
        sends_span: None,
        // What a call through the value places on the heap and keeps apart (§22.12).
        lends: lends.to_vec(),
        lends_span: None,
        ret_span: None,
        ret_home: homes.to_vec(),
        ret_in_span: None,
    }
}

/// Every mistake in the clauses of the function types inside `ty`, written at `span`: a
/// path that names nothing, a kill through a parameter the function cannot change, an `in`
/// on a result that holds no view, and a result holding a view that does not say where it
/// points, as a declaration's must (spec §6.7). `ast` is the type as written, where there is
/// one, so a missing `in` can be inserted after the result it follows.
pub fn check_fn_types(
    table: &TypeTable,
    res: &Resolution,
    module: ModuleId,
    ty: &Ty,
    ast: Option<&dz_ast::Type>,
    span: Span,
) -> Vec<FnTypeError> {
    let mut out = Vec::new();
    fn_types(table, res, module, ty, ast, span, &mut out, 0);
    out
}

/// The written type that stands for `ty`'s part, followed as far as the two have the same
/// shape. An alias, a pack, or a generic's arguments end it: no fix is offered there.
fn written_fn(
    ast: Option<&dz_ast::Type>,
    arity: usize,
) -> Option<(&[dz_ast::Type], Option<&dz_ast::Type>)> {
    match &ast?.kind {
        dz_ast::TypeKind::Fn { params, ret, .. } if params.len() == arity => {
            Some((params, ret.as_deref()))
        }
        _ => None,
    }
}

#[allow(clippy::too_many_arguments)]
fn fn_types(
    table: &TypeTable,
    res: &Resolution,
    module: ModuleId,
    ty: &Ty,
    ast: Option<&dz_ast::Type>,
    span: Span,
    found: &mut Vec<FnTypeError>,
    depth: usize,
) {
    if depth > MAX_DEPTH {
        return;
    }
    let ast = ast.map(dz_ast::Type::ungrouped);
    let mut inner = |t: &Ty, a: Option<&dz_ast::Type>| {
        fn_types(table, res, module, t, a, span, found, depth + 1)
    };
    // What `ast` wraps, where it wraps what `ty` does.
    let wrapped = match ast.map(|a| &a.kind) {
        Some(
            dz_ast::TypeKind::Ptr { inner, .. }
            | dz_ast::TypeKind::OwnPtr { inner, .. }
            | dz_ast::TypeKind::Ref { inner, .. }
            | dz_ast::TypeKind::Optional(inner),
        ) => Some(&**inner),
        Some(dz_ast::TypeKind::Array { elem, .. } | dz_ast::TypeKind::Slice { elem, .. }) => {
            Some(&**elem)
        }
        _ => None,
    };
    match ty {
        Ty::Fn { params, ret, kills, .. } => {
            let written = written_fn(ast, params.len());
            for (i, p) in params.iter().enumerate() {
                inner(p, written.map(|(ps, _)| &ps[i]));
            }
            let written_ret = written.and_then(|(_, r)| r);
            inner(ret, written_ret);
            let mut errors = Vec::new();
            let out = &mut errors;
            let sig = fn_type_sig(params, ret, kills);
            let scope = Scope {
                table,
                res,
                module,
                name: "fn(…)",
                sig: &sig,
                self_ty: None,
                privileged: None,
            };
            for path in &sig.kills {
                match resolve(&scope, path) {
                    Ok(tie) => out.extend(changeable(&scope, &tie, path).err()),
                    Err(e) => out.push(e),
                }
            }
            for path in &sig.ret_ties {
                match resolve(&scope, path) {
                    Ok(_) if !ret.mentions_error() && !holds_view(table, ret, true) => {
                        out.push(points_nowhere(&scope, "the result", ret, path.span))
                    }
                    Ok(_) => {}
                    Err(e) => out.push(e),
                }
            }
            homes_and_sends(&scope, out);
            for path in &sig.lends {
                match resolve(&scope, path) {
                    Ok(tie) => out.extend(lendable(&scope, &tie, path).err()),
                    Err(e) => out.push(e),
                }
            }
            found.extend(errors.into_iter().map(FnTypeError::from));
            if let FnKills::Known { names, .. } = kills {
                // A token a macro wrote has its invocation's span (§12), so a result that does
                // not start after the type does is not where a fix could go.
                let ret_end = written_ret
                    .filter(|r| ast.is_some_and(|a| r.span.start > a.span.start))
                    .map(|r| r.span.end);
                found.extend(untied_fn_type(&scope, names, span, ret_end));
            }
        }
        Ty::Ref { inner: t, .. }
        | Ty::Ptr { inner: t, .. }
        | Ty::OwnPtr { inner: t, .. }
        | Ty::Optional(t)
        | Ty::Array { elem: t, .. }
        | Ty::Slice { elem: t, .. } => inner(t, wrapped),
        Ty::Fallible(t) | Ty::Range(t) => inner(t, None),
        Ty::Tuple(parts) => {
            let written = match ast.map(|a| &a.kind) {
                Some(dz_ast::TypeKind::Tuple(ts)) if ts.len() == parts.len() => Some(ts),
                _ => None,
            };
            for (i, p) in parts.iter().enumerate() {
                inner(p, written.map(|ts| &ts[i]));
            }
        }
        Ty::Named { args, .. } => args.iter().for_each(|a| inner(a, None)),
        _ => {}
    }
}

/// The `tie` declarations of `sym` and of the types it inherits from, its own first. A
/// base's paths start at fields the derived type has too (spec §7.3).
pub fn tie_decls(table: &TypeTable, sym: SymbolId) -> Vec<&TieSig> {
    let mut out = Vec::new();
    let mut at = Some(sym);
    // A cycle of bases is reported elsewhere; the bound keeps this from following one.
    for _ in 0..64 {
        let Some(s) = at.and_then(|a| table.struct_sig(a)) else { break };
        out.extend(&s.ties);
        at = s.base;
    }
    out
}

/// What `[*]` names in `ty`: `Some(Some(t))` for elements of type `t` — an array's, a
/// slice's, or what an `Index<usize>` implementation hands back — `Some(None)` for a type
/// that can only be iterated, whose elements a path cannot reach into, and `None` for a
/// type with no elements at all.
pub fn elements(scope: &Scope<'_>, ty: &Ty) -> Option<Option<Ty>> {
    elements_in(scope.table, ty)
}

/// [`elements`], with nothing but the table.
pub fn elements_in(table: &TypeTable, ty: &Ty) -> Option<Option<Ty>> {
    if let Some(e) = ty.element() {
        return Some(Some(e.clone()));
    }
    let t = ty.peeled();
    let Ty::Named { sym, args } = t else { return None };
    table.elements.get_or(*sym, args, || named_elements(table, t))
}

/// What a path reaches past `[*]` of a type that can only be iterated, a `SlotMap` or a
/// `HashMap`: the type of the last place its `tie [*]` lists, `m_values[*]`, which for a map
/// is its values, the part of an entry that can be changed in place (T-0314). `[*]` on its own
/// still names every entry whole, keys included; only a path that goes on past it, `[*].mind`,
/// reaches into one. `None` where the type declares no `tie [*]`, or its place is not a field
/// followed by `[*]` and fields.
pub fn entry_type(table: &TypeTable, ty: &Ty) -> Option<Ty> {
    let Ty::Named { sym, args } = ty.peeled() else { return None };
    if !matches!(elements_in(table, ty), Some(None)) {
        return None;
    }
    let s = table.struct_sig(*sym)?;
    let path = s.ties.iter().find(|t| t.name.is_none())?.paths.last()?;
    let fields = table.field_types(*sym, args, &s.fields);
    let at = s.fields.iter().position(|f| f.name == path.root.name)?;
    let mut t = fields[at].clone();
    for step in &path.steps {
        t = match step {
            TieStep::Elements(_) => match &t {
                Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
                _ => elements_in(table, &t)??,
            },
            TieStep::Field(f) => {
                let Ty::Named { sym, args } = t.peeled() else { return None };
                let s = table.struct_sig(*sym)?;
                let i = s.fields.iter().position(|x| x.name == f.name)?;
                table.field_types(*sym, args, &s.fields)[i].clone()
            }
            _ => return None,
        };
    }
    Some(t)
}

/// The type a path is at after `[*]`, where it goes on: an element's, or past a map's
/// entries, [`entry_type`]'s (T-0314).
pub fn path_element(table: &TypeTable, ty: &Ty) -> Option<Ty> {
    elements_in(table, ty).flatten().or_else(|| entry_type(table, ty))
}

/// [`elements_in`] for a struct or union, by its implementations of `Index` and `Iterable`.
fn named_elements(table: &TypeTable, t: &Ty) -> Option<Option<Ty>> {
    if let Some(index) = prelude_trait(table, "Index") {
        let r = TraitRef { trait_sym: index, args: vec![Ty::Int(IntTy::Usize)], span: Span::DUMMY };
        if table.implements(t, &r) {
            if let Some(sig) = table.trait_method(&r, t, "index") {
                return Some(Some(sig.ret.peeled_refs().clone()));
            }
        }
    }
    let iterable = prelude_trait(table, "Iterable")?;
    let r = TraitRef { trait_sym: iterable, args: Vec::new(), span: Span::DUMMY };
    table.implements(t, &r).then_some(None)
}

/// What a `for` over an `Iterable` `ty` hands out: its iterator's `get`. A `String`'s
/// characters are values computed from its bytes, so its `[*]` names no memory, while a
/// `HashMap`'s entries are references into its own.
pub fn iterated(scope: &Scope<'_>, ty: &Ty) -> Option<Ty> {
    let t = ty.peeled();
    let iterable = prelude_trait(scope.table, "Iterable")?;
    let r = TraitRef { trait_sym: iterable, args: Vec::new(), span: Span::DUMMY };
    let iter = scope.table.trait_method(&r, t, "iter")?.ret;
    let iterate = prelude_trait(scope.table, "Iterate")?;
    let r = TraitRef { trait_sym: iterate, args: Vec::new(), span: Span::DUMMY };
    Some(scope.table.trait_method(&r, &iter, "get")?.ret)
}

fn prelude_trait(table: &TypeTable, name: &str) -> Option<SymbolId> {
    table.prelude_names.iter().find(|(_, n)| n.as_str() == name).map(|(s, _)| *s)
}

fn rank(v: Vis) -> u8 {
    match v {
        Vis::Private => 0,
        Vis::Protected => 1,
        Vis::Module => 2,
        Vis::Public => 3,
    }
}
