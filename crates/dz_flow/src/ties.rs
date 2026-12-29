//! Call effects for the tie analysis (spec §6.7, T-0107 step 2c).
//!
//! The checker resolves names; this module gives those names a common representation
//! and substitutes a call's arguments. In particular, `self@text` and `self.m_bytes`
//! name the same field, but `xs@items` and `xs[*]@text` must stay separate: moving an
//! array does not move the allocations its elements own.
//!
//! [`analyse_body`] follows origins and invalidations through a checked body. Its
//! findings are kept separate from [`crate::check`]'s diagnostics until std's clauses,
//! diagnostics and fixes are ready to enable together (T-0107 steps 2d/2e).

mod access;
pub(crate) mod body;
mod held;
mod narrow;
pub(crate) mod report;
pub use body::{
    analyse_body, analyse_body_writing, analyse_homes, arrays_sliced, unguarded, BodyAnalysis,
    BodyKill, Called, HomesFound, Incomplete, InvalidReturn, InvalidUse, KillKind,
};
pub(crate) use body::{
    analyse_leaving, analyse_regions, call_signature, lend_keeps, sends_to_self, Refusal,
    RegionRefusal, GUARD_HANDED, RAW_POINTER_KILLED, SEVERAL_HOMES,
};
pub use body::{clause_paths, declared};
pub(crate) use held::with_held;
pub use narrow::{body_kills, body_kills_cached, BodyKills, BodyKillsCache};
pub(crate) use report::runs_as_default;
pub(crate) use report::CLOSURES_TOGETHER;
pub use report::{report, report_homes, report_missing_in};

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use dz_check::ties::{self, Root, Scope};
use dz_check::TypeTable;
use dz_diag::codes;
use dz_hir::ty::Ty;
use dz_hir::LocalId;
use dz_resolve::SymbolId;
use dz_span::Span;

/// A place in the caller, with no public/private aliases left in its path.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Place {
    pub local: LocalId,
    pub steps: Vec<Step>,
}

/// Canonical path steps. `Elements` is any element: `xs[i]` and `xs[j]` may refer to the
/// same one (spec §6.7). `Element` is one the caller indexed with something that says which,
/// so that `xs[0]` and `xs[1]`, or `xs[i]` and `xs[i + 1]`, are told apart; it stands for
/// `Elements` wherever two places are not being compared.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Step {
    Field(String),
    Elements,
    Element(Index),
    /// The allocation behind a pointer field, as distinct from the field holding the
    /// pointer. Only a declared tie introduces this step; raw pointer fields do not
    /// acquire checked provenance by being read.
    Storage,
    /// Somewhere under the place so far, in the part kept for one type, by a hash of the
    /// type (spec §22.8): what a type's part becomes when another tie's path covers it and
    /// is rewritten to that tie's first path, which names no such element. Another type's
    /// part is apart from it; anything else may be in it.
    Part(Index),
}

impl Step {
    /// The step for a place named outside the body that made it, where one of its locals says
    /// nothing: an element it indexed is any element.
    pub(crate) fn anywhere(self) -> Step {
        match self {
            Step::Element(Index::Literal(_) | Index::Offset(..)) => Step::Elements,
            step => step,
        }
    }
}

/// Which element an index names, as far as the checker can tell without running it: a
/// literal, or a local that is not `mut` plus a constant (spec §6.7). Such a local keeps its
/// value until its binding runs again, when every index naming it is forgotten
/// ([`Place::forget_index`]), so two indices from one binding are compared as numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Index {
    Literal(i128),
    Offset(LocalId, i128),
    /// The part a keyed value keeps for one type, by a hash of the type, which only that
    /// type has: `m_entries[Position]` beside `m_entries[Velocity]` (spec §22.8).
    Type(u64),
    /// The part kept for a type a generic body does not know yet, `T` or `List<A::Target>`,
    /// by a hash of how it is written. It may be any type's part, so it is apart from
    /// nothing; but a signature naming it is matched by it alone ([`Place::contains`]).
    Generic(u64),
    /// Only in a [`Step::Part`]: a field of the place so far, by a `#for` over its type, any
    /// of them (spec §13.6). What is under it is not followed: that is the part with
    /// [`Step::Storage`] after it, which may be any memory under the place so far.
    Walked,
}

impl Index {
    /// Whether the two can never name the same element. Index arithmetic wraps (§5.1), so
    /// two offsets of one value are different elements only where the constants differ by
    /// less than 2^width: `index_key` makes an offset only of a constant under half that
    /// span, so any two that differ are apart (T-0390).
    fn distinct(self, other: Index) -> bool {
        match (self, other) {
            (Index::Literal(a), Index::Literal(b)) => a != b,
            (Index::Offset(x, a), Index::Offset(y, b)) => x == y && a != b,
            (Index::Type(a), Index::Type(b)) => a != b,
            _ => false,
        }
    }
}

impl Step {
    /// Whether the two may name the same place: equal, or two elements not proven apart.
    fn may_alias(&self, other: &Step) -> bool {
        match (self, other) {
            (Step::Element(a), Step::Element(b)) => !a.distinct(*b),
            (Step::Part(a), Step::Part(b)) => !a.distinct(*b),
            (Step::Part(_), _) | (_, Step::Part(_)) => true,
            (Step::Elements | Step::Element(_), Step::Elements | Step::Element(_)) => true,
            _ => self == other,
        }
    }

    /// `Element` as the `Elements` it is one of; any other step as it is.
    pub fn unkeyed(&self) -> Step {
        match self {
            Step::Element(_) => Step::Elements,
            other => other.clone(),
        }
    }
}

impl Place {
    pub fn local(local: LocalId) -> Self {
        Self { local, steps: Vec::new() }
    }

    /// Whether ending `self` ends `other` too. This is directional: killing a field
    /// does not end a reference to its enclosing struct. Elements whose indices are
    /// proven different are apart: killing `xs[0]@text` does not end a view of `xs[1]`.
    pub fn covers(&self, other: &Self) -> bool {
        self.local == other.local
            // Some field of a value may be any it has, and what is under one any memory there.
            && (other.steps.len() >= self.steps.len() || other.walked().is_some())
            && self.steps[..self.walked().map_or(self.steps.len(), |at| at + 1)]
                .iter()
                .zip(&other.steps[..other.walked().map_or(other.steps.len(), |at| at + 1)])
                .all(|(a, b)| a.may_alias(b))
    }

    /// The steps of this past `held`, which covers it.
    fn past(&self, held: &Place) -> &[Step] {
        let end = self.walked().map_or(self.steps.len(), |at| at + 1);
        &self.steps[held.steps.len().min(end)..]
    }

    /// Where the step that is some field of a value, by a `#for` over its type, is.
    fn walked(&self) -> Option<usize> {
        self.steps.iter().position(|s| matches!(s, Step::Part(Index::Walked)))
    }

    /// Whether this is one type's part, or in one (spec §22.8).
    pub fn names_a_part(&self) -> bool {
        self.steps.iter().any(|step| {
            matches!(
                step,
                Step::Element(Index::Type(_) | Index::Generic(_))
                    | Step::Part(Index::Type(_) | Index::Generic(_))
            )
        })
    }

    /// Whether a signature naming `self` says all that `other` is: [`Self::covers`], and
    /// every type's part `self` names is the one `other` is in. `@[T]` is not any element,
    /// nor any other type's part: a caller keeps the parts apart on the strength of it, so a
    /// body naming `@[T]` must reach `T`'s and no other (spec §22.8).
    pub fn contains(&self, other: &Self) -> bool {
        let keys = |p: &Self| -> Vec<Index> {
            p.steps
                .iter()
                .filter_map(|step| match step {
                    Step::Element(key @ (Index::Type(_) | Index::Generic(_))) | Step::Part(key) => {
                        Some(*key)
                    }
                    _ => None,
                })
                .collect()
        };
        let shape = |p: &Self| {
            let named = p.steps.iter().filter(|s| !matches!(s, Step::Part(_)));
            Self { local: p.local, steps: named.cloned().collect() }
        };
        let held = keys(other);
        shape(self).covers(&shape(other)) && keys(self).iter().all(|k| held.contains(k))
    }

    /// The place with every element's index forgotten, as a signature names it (`[*]`),
    /// and which type's part it is in with them.
    pub fn unkeyed(&self) -> Self {
        let named = self.steps.iter().filter(|s| !matches!(s, Step::Part(_)));
        Self { local: self.local, steps: named.map(Step::unkeyed).collect() }
    }

    /// Forget every index computed from `local`, whose binding is about to run again.
    pub fn forget_index(&mut self, local: LocalId) {
        for step in &mut self.steps {
            if matches!(step, Step::Element(Index::Offset(l, _)) if *l == local) {
                *step = Step::Elements;
            }
        }
    }

    /// Forget which element of what `killed` is the storage of this is in, or under: after
    /// `xss.swap(0, 1)` what was `xss[0]` is `xss[1]` (spec §6.7, T-1138).
    pub fn forget_order(&mut self, killed: &Place) {
        let Some((Step::Storage, to)) = killed.steps.split_last() else { return };
        if self.local != killed.local {
            return;
        }
        // Where the two part: `xss` is a value with elements, and its storage is behind a field.
        let shared = self.steps.iter().zip(to).take_while(|(a, b)| a.may_alias(b)).count();
        // Two elements known apart: what moves is in the other one.
        if matches!(to.get(shared), Some(Step::Elements | Step::Element(_))) {
            return;
        }
        if let Some(step) = self.steps.get_mut(shared) {
            *step = step.clone().anywhere();
        }
    }

    fn followed_by(&self, steps: &[Step]) -> Self {
        let mut place = self.clone();
        match place.walked() {
            Some(at) if !steps.is_empty() => {
                place.steps.truncate(at + 1);
                place.steps.push(Step::Storage);
            }
            _ => place.steps.extend_from_slice(steps),
        }
        place
    }
}

/// The caller's origins for the receiver and each formal parameter. These are origins
/// of the referenced values, not the locals holding the references. A borrow or alias
/// of `world.enemies` supplies that same place, regardless of the argument's spelling.
///
/// `None` explicitly means unknown provenance (for example a raw pointer loaded from a
/// field), not "no effect". An omitted default argument may also be unknown.
#[derive(Clone, Debug, Default)]
pub struct Bindings {
    pub receiver: Option<Place>,
    /// Does not count `self`; the checker's parameter order, including named arguments.
    pub params: Vec<Option<Place>>,
}

impl Bindings {
    /// A static is the same place at every call, whatever the arguments.
    fn get(&self, root: Root) -> Option<Place> {
        match root {
            Root::SelfValue => self.receiver.clone(),
            Root::Param(i) => self.params.get(i).cloned().flatten(),
            Root::Static(sym) => Some(Place::local(static_local(sym))),
        }
    }
}

/// The local a static stands as in every body: one per static, numbered down from the top
/// so none is a body's own (spec §6.7, D-0094 point 7). It is never declared, never
/// dropped, and outlives every scope.
pub(crate) fn static_local(sym: SymbolId) -> LocalId {
    LocalId(u32::MAX - sym.0)
}

/// The static `local` stands for, if it is one.
pub(crate) fn static_of(local: LocalId) -> Option<SymbolId> {
    (local.0 >= u32::MAX / 2).then(|| SymbolId(u32::MAX - local.0))
}

/// A static's type, from its declaration.
pub(crate) fn static_ty(table: &TypeTable, sym: SymbolId) -> Ty {
    match table.get(sym) {
        Some(dz_check::ItemSig::Static(ty)) => ty.clone(),
        _ => Ty::Error,
    }
}

/// The type of what `local` holds: its declared type, or a static's.
pub(crate) fn local_ty(body: &dz_hir::Body, table: &TypeTable, local: LocalId) -> Ty {
    match static_of(local) {
        Some(sym) => static_ty(table, sym),
        None => body.local(local).ty.clone(),
    }
}

/// A canonical path still rooted in the callee's signature. Keeping the root symbolic
/// allows the same normalized signature to be reused at every call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Path {
    pub root: Root,
    pub steps: Vec<Step>,
}

impl Path {
    pub fn bind(&self, bindings: &Bindings) -> Option<Place> {
        Some(bindings.get(self.root)?.followed_by(&self.steps))
    }

    /// Whether it is rooted at a static.
    pub fn at_static(&self) -> bool {
        matches!(self.root, Root::Static(_))
    }
}

/// Normalize a checked tie path. A tie stands for the first path its declaration lists,
/// and every other path it lists is rewritten to that one, as is every path `[*]` stands
/// for to `[*]`: a tie is one span of validity (spec §6.7). A path ending at a pointer
/// names the storage behind it.
pub fn normalize(scope: &Scope<'_>, path: &dz_ast::TiePath) -> Result<Path, ties::Error> {
    let resolved = ties::resolve(scope, path)?;
    let root = match resolved.root {
        Root::SelfValue => scope.self_ty.clone().unwrap_or(Ty::Error),
        Root::Param(i) => scope.sig.params[i].ty.clone(),
        Root::Static(sym) => static_ty(scope.table, sym),
    };
    let (steps, _) = canonical_steps(scope.table, scope.res, root.clone(), &resolved.steps)
        .ok_or_else(|| internal_path_error(path.span))?;
    let steps = canonicalize(scope.table, scope.res, &root, &steps);
    Ok(Path { root: resolved.root, steps })
}

/// The arrays a path through `[*]` is inside, one for each `[*]` of a type that keeps its
/// elements in one, as paths from the same root: `xs[*]@text` on a `List<String>` is in
/// `xs`'s array, since a short string's text is inside the element (T-0462). A result there
/// dies when the array moves, as an element read by indexing does.
pub fn element_arrays(scope: &Scope<'_>, path: &dz_ast::TiePath) -> Vec<Path> {
    let Ok(resolved) = ties::resolve(scope, path) else { return Vec::new() };
    let root = match resolved.root {
        Root::SelfValue => scope.self_ty.clone().unwrap_or(Ty::Error),
        Root::Param(i) => scope.sig.params[i].ty.clone(),
        Root::Static(sym) => static_ty(scope.table, sym),
    };
    let mut out = Vec::new();
    for (i, step) in resolved.steps.iter().enumerate() {
        if *step != ties::Step::Elements {
            continue;
        }
        let Some((mut steps, container)) =
            canonical_steps(scope.table, scope.res, root.clone(), &resolved.steps[..i])
        else {
            continue;
        };
        let Ty::Named { sym, args } = container.peeled() else { continue };
        let Some(decl) = ties::tie_decls(scope.table, *sym)
            .into_iter()
            .find(|t| t.name.is_none() && t.key.is_none())
        else {
            continue;
        };
        let Some((inner, _)) =
            decl.paths.first().and_then(|p| export_steps(scope.table, scope.res, *sym, args, p))
        else {
            continue;
        };
        let Some(at) = inner.iter().position(|s| *s == Step::Storage) else { continue };
        steps.extend_from_slice(&inner[..=at]);
        let steps = canonicalize(scope.table, scope.res, &root, &steps);
        out.push(Path { root: resolved.root, steps });
    }
    out
}

/// The type of the value a checked tie path ends at, in the signature's own terms: `World`
/// for `w`, `Actor` for `w.hero`, `List<i32>` for a tie on a `&mut List<i32>` field.
pub fn path_ty(scope: &Scope<'_>, path: &dz_ast::TiePath) -> Option<Ty> {
    let resolved = ties::resolve(scope, path).ok()?;
    let root = match resolved.root {
        Root::SelfValue => scope.self_ty.clone()?,
        Root::Param(i) => scope.sig.params.get(i)?.ty.clone(),
        Root::Static(sym) => static_ty(scope.table, sym),
    };
    canonical_steps(scope.table, scope.res, root, &resolved.steps).map(|(_, ty)| ty)
}

/// [`normalize`], once for each type a repeated keyed step names: `self@[..T]` with `T` the
/// pack `A, B` is `self@[A]` and `self@[B]` (spec §8.7, §22.8). Any other path is one.
fn normalize_each(scope: &Scope<'_>, path: &dz_ast::TiePath) -> Result<Vec<Path>, ties::Error> {
    let repeated = path.steps.iter().find_map(|step| {
        let dz_ast::TieStep::Keyed(_, at, _) = step else { return None };
        scope.sig.tie_keys.iter().find_map(|(span, key)| match key {
            Ty::Tuple(parts) if span == at => Some((*at, parts.clone())),
            _ => None,
        })
    });
    let Some((at, parts)) = repeated else { return Ok(vec![normalize(scope, path)?]) };
    let mut out = Vec::with_capacity(parts.len());
    for part in parts {
        let mut sig = scope.sig.clone();
        for (span, key) in &mut sig.tie_keys {
            if *span == at {
                *key = part.clone();
            }
        }
        let one = Scope {
            table: scope.table,
            res: scope.res,
            module: scope.module,
            name: scope.name,
            sig: &sig,
            self_ty: scope.self_ty.clone(),
            privileged: scope.privileged,
        };
        out.extend(normalize_each(&one, path)?);
    }
    Ok(out)
}

/// Resolved `steps` from a value of type `ty`, as canonical steps, and the type they end
/// at. A field reads as the first field sharing its tie, a tie as what its first path
/// names, and a pointer field before `[*]` as the storage it points at.
fn canonical_steps(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    mut ty: Ty,
    steps: &[ties::Step],
) -> Option<(Vec<Step>, Ty)> {
    let mut out = Vec::new();
    for (i, step) in steps.iter().enumerate() {
        match step {
            ties::Step::Field(name) => {
                let canonical = match ty.peeled() {
                    Ty::Named { sym, .. } => canonical_field(table, *sym, name),
                    _ => name.clone(),
                };
                let next = field_of(table, &ty, name)?;
                out.push(Step::Field(canonical));
                if is_pointer(&next) && steps.get(i + 1) == Some(&ties::Step::Elements) {
                    out.push(Step::Storage);
                }
                ty = next;
            }
            // A home is not memory a view can point into, and the signature check refuses it
            // in every clause this reads (D-0097); the check that compares homes is T-0200's
            // stage 2.
            ties::Step::Home => return None,
            // `@*` names the place it ends at, as a value: anywhere under it is what the
            // walk makes of a result `in` it (spec §6.7, T-0460).
            ties::Step::Anywhere => {}
            ties::Step::Tie(name) => {
                let (inner, end) = tie_steps(table, res, &ty, name)?;
                out.extend(inner);
                ty = end;
            }
            // One type's part (spec §22.8): the element kept for a key that is one type is
            // apart from every other type's; a key that may be any type may be any element.
            ties::Step::KeyedElements(key) => {
                out.push(keyed_element(key));
                ty = ties::elements_in(table, &ty).flatten().unwrap_or(Ty::Error);
            }
            ties::Step::KeyedTie(key) => {
                let (inner, end) = keyed_tie_steps(table, res, &ty, key)?;
                out.extend(inner);
                ty = end;
            }
            ties::Step::Elements => {
                ty = match &ty {
                    Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                        if out.last() == Some(&Step::Storage) =>
                    {
                        (**inner).clone()
                    }
                    // Past a map's entries, into the part of one that can change (T-0314).
                    _ => ties::path_element(table, &ty).unwrap_or(Ty::Error),
                };
                out.push(Step::Elements);
            }
        }
    }
    Some((out, ty))
}

/// What `ty`'s tie `@name` names, as canonical steps from `ty`: its declaration's first
/// path, with the storage behind a pointer it ends at.
fn tie_steps(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    ty: &Ty,
    name: &str,
) -> Option<(Vec<Step>, Ty)> {
    let Ty::Named { sym, args } = ty.peeled() else { return None };
    let decl =
        ties::tie_decls(table, *sym).into_iter().find(|t| t.name.as_deref() == Some(name))?;
    export_steps(table, res, *sym, args, decl.paths.first()?)
}

/// The element a keyed step names: one only `key` has when it is one type, any otherwise.
fn keyed_element(key: &ties::Key) -> Step {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // `[..List<A>]` in a generic body is one `List<A>` of them, as the body's own reads are.
    let key = match &key.0 {
        Ty::Each(e) => ties::Key(e.ty.clone()),
        _ => key.clone(),
    };
    key.hash(&mut h);
    let hash = h.finish();
    if !key.concrete() {
        return Step::Element(Index::Generic(hash));
    }
    KEY_TYPES.with(|k| {
        k.borrow_mut().entry(hash).or_insert_with(|| key.0.clone());
    });
    Step::Element(Index::Type(hash))
}

thread_local! {
    /// The type behind each [`Index::Type`] hash this thread made, so that a message can name
    /// a type's part as it is written, `m@[Position]`, and not as the private field holding
    /// it (T-0285). A step keeps the hash, which is `Copy` and compared often; a memo of
    /// what was hashed changes no result. `Ty` is not `Send`, and a module's flow check runs
    /// on one thread from the steps to the message.
    static KEY_TYPES: RefCell<HashMap<u64, Ty>> = RefCell::new(HashMap::new());
}

/// The type a part's hash was made from, if this thread made it.
fn key_type(hash: u64) -> Option<Ty> {
    KEY_TYPES.with(|k| k.borrow().get(&hash).cloned())
}

/// What `ty`'s keyed tie names for `key`, as canonical steps from `ty`: its declaration's
/// first path, with its key's parameter read as `key` (spec §22.8).
fn keyed_tie_steps(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    ty: &Ty,
    key: &ties::Key,
) -> Option<(Vec<Step>, Ty)> {
    let Ty::Named { sym, args } = ty.peeled() else { return None };
    let tie = table.struct_sig(*sym)?.keyed_tie.as_ref()?;
    let path = tie.paths.first()?;
    let (inner, _, _) = ties::export_keyed_path(table, res, *sym, args, tie, path, &key.0).ok()?;
    let (mut steps, end) =
        canonical_steps(table, res, Ty::Named { sym: *sym, args: args.clone() }, &inner)?;
    if is_pointer(&end) && steps.last() != Some(&Step::Storage) {
        steps.push(Step::Storage);
    }
    // A path going on into the part is resolved against what it holds.
    let end = ties::part_type(table, res, ty.peeled(), &key.0).unwrap_or(end);
    Some((steps, end))
}

/// One path of one of `sym`'s `tie` declarations, as canonical steps from the type.
fn export_steps(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    sym: dz_resolve::SymbolId,
    args: &[Ty],
    path: &dz_ast::TiePath,
) -> Option<(Vec<Step>, Ty)> {
    let (inner, _, _) = ties::export_path(table, res, sym, args, path).ok()?;
    let (mut steps, end) =
        canonical_steps(table, res, Ty::Named { sym, args: args.to_vec() }, &inner)?;
    if is_pointer(&end) && steps.last() != Some(&Step::Storage) {
        steps.push(Step::Storage);
    }
    Some((steps, end))
}

/// Whether killing `ty`'s tie `@name` leaves every element alive, read from the type's own
/// declarations (T-0149): what `@name` names may move, but nothing in it is dropped or
/// taken out. A body may kill only what its clause covers, in canonical form (§6.7), so it
/// is enough that each of the tie's paths, made canonical, reaches no element: it names a
/// pointer's storage, whose elements canonicalise to somewhere it does not cover (`tie
/// @items = m_data` beside `tie [*] = m_data[*]`, or `m_names@items` of a `List` field),
/// or a field that owns nothing. A field that owns memory may be replaced whole, its
/// elements with it, so it does not count.
pub(crate) fn tie_spares_elements(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    ty: &Ty,
    name: &str,
) -> bool {
    let Ty::Named { sym, args } = ty.peeled_refs() else { return false };
    let this = Ty::Named { sym: *sym, args: args.clone() };
    let decls = ties::tie_decls(table, *sym);
    let Some(tie) = decls.iter().find(|t| t.name.as_deref() == Some(name)) else { return false };
    tie.paths.iter().all(|p| {
        let Some((steps, end)) = export_steps(table, res, *sym, args, p) else { return false };
        let canonical = canonicalize(table, res, &this, &steps);
        if canonical.is_empty() || canonical.contains(&Step::Elements) {
            return false;
        }
        match steps.last() {
            Some(Step::Storage) => {
                let mut under = steps.clone();
                under.push(Step::Elements);
                !canonicalize(table, res, &this, &under).starts_with(&canonical)
            }
            _ => !table.needs_drop(&end),
        }
    })
}

fn is_pointer(ty: &Ty) -> bool {
    matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
}

/// One rewrite: the path a tie stands for, the path it becomes, and the type that ends at.
type Rewrite = (Vec<Step>, Vec<Step>, Ty);

/// What `sym`'s ties rewrite, at `args`: a path the type's tie stands for, other than
/// the first, becomes the first, and a path `[*]` stands for becomes `[*]`. Each with
/// the type the replacement ends at.
fn rewrites(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    sym: dz_resolve::SymbolId,
    args: &[Ty],
) -> Vec<Rewrite> {
    let mut out = Vec::new();
    for decl in ties::tie_decls(table, sym) {
        let paths: Vec<_> =
            decl.paths.iter().filter_map(|p| export_steps(table, res, sym, args, p)).collect();
        match &decl.name {
            Some(_) => {
                let Some((first, first_ty)) = paths.first() else { continue };
                for (p, _) in &paths[1..] {
                    if p != first {
                        out.push((p.clone(), first.clone(), first_ty.clone()));
                    }
                }
            }
            None => {
                let this = Ty::Named { sym, args: args.to_vec() };
                let elem = ties::elements_in(table, &this).flatten().unwrap_or(Ty::Error);
                for (p, _) in paths {
                    out.push((p, vec![Step::Elements], elem.clone()));
                }
            }
        }
    }
    out
}

/// What each type instance's ties rewrite ([`rewrites`]), kept with the type table: every
/// body's walk makes every call's places canonical (T-0207), every signature path is
/// normalised at every call of it, and a `List`'s ties are asked about at nearly every one
/// (T-0291). `Ty` has no hash, so a symbol's instances are a short list.
#[derive(Default)]
struct KnownRewrites(RefCell<HashMap<SymbolId, Vec<Instance>>>);

/// One instance's type arguments, and what its ties rewrite.
type Instance = (Vec<Ty>, Rc<[Rewrite]>);

fn known_rewrites(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    sym: SymbolId,
    args: &[Ty],
) -> Rc<[Rewrite]> {
    let Some(known) = table.kept::<KnownRewrites>() else {
        return rewrites(table, res, sym, args).into();
    };
    if let Some((_, found)) =
        known.0.borrow().get(&sym).and_then(|l| l.iter().find(|(a, _)| a == args))
    {
        return found.clone();
    }
    // Not borrowed while finding.
    let found: Rc<[Rewrite]> = rewrites(table, res, sym, args).into();
    known.0.borrow_mut().entry(sym).or_default().push((args.to_vec(), found.clone()));
    found
}

/// The types' parts a tie's path names, in order.
fn keys_of(steps: &[Step]) -> Vec<Index> {
    steps
        .iter()
        .filter_map(|step| match step {
            Step::Element(key @ (Index::Type(_) | Index::Generic(_))) => Some(*key),
            _ => None,
        })
        .collect()
}

/// `steps` from a value of type `root`, with every path a tie stands for rewritten to the
/// one place that names it ([`rewrites`]), so that two spellings of one tie compare equal.
pub(crate) fn canonicalize(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    root: &Ty,
    steps: &[Step],
) -> Vec<Step> {
    let mut out = Vec::with_capacity(steps.len());
    let mut ty = root.peeled().clone();
    let mut i = 0;
    'outer: while i < steps.len() {
        if let Ty::Named { sym, args } = ty.peeled_refs() {
            if !ties::tie_decls(table, *sym).is_empty() {
                for (pattern, replacement, after) in known_rewrites(table, res, *sym, args).iter() {
                    // A pattern names elements as `[*]`; an indexed element matches it, and
                    // its index is given up for the tie it is rewritten to.
                    let matches = steps.len() - i >= pattern.len()
                        // One naming a type's part matches that part alone (spec §22.8).
                        && steps[i..]
                            .iter()
                            .zip(pattern.iter())
                            .all(|(s, p)| s == p || s.unkeyed() == *p)
                        // Never into another type's part: a kill of the whole part would
                        // miss what was filed under the other.
                        && keys_of(pattern) == keys_of(replacement);
                    if matches {
                        out.extend(replacement.iter().cloned());
                        // A type's part is not given up (spec §22.8): it is memory no other
                        // type's part shares, which another tie covering it does not change.
                        // It stays a part of the place it is rewritten to, so a kill of that
                        // place still ends it and another type's part is apart.
                        for step in &steps[i..i + pattern.len()] {
                            if let Step::Element(key @ (Index::Type(_) | Index::Generic(_))) = step
                            {
                                // Unless the path it is rewritten to names the same part.
                                if !replacement.contains(step) {
                                    out.push(Step::Part(*key));
                                }
                            }
                        }
                        ty = after.clone();
                        i += pattern.len();
                        continue 'outer;
                    }
                }
            }
        }
        let step = &steps[i];
        ty = match step {
            Step::Field(name) => part_of(table, &ty, name).unwrap_or(Ty::Error),
            // The pointer stays the type until `[*]` reads what it points at.
            Step::Storage | Step::Part(_) => ty,
            Step::Elements | Step::Element(_) => match &ty {
                Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
                _ => ties::path_element(table, &ty).unwrap_or(Ty::Error),
            },
        };
        out.push(step.clone());
        i += 1;
    }
    out
}

/// [`canonicalize`] for a place, whose root is its local of type `root`.
pub(crate) fn canonical_place(
    table: &TypeTable,
    res: &dz_resolve::Resolution,
    root: &Ty,
    place: &Place,
) -> Place {
    Place { local: place.local, steps: canonicalize(table, res, root, &place.steps) }
}

/// The field standing for `name` in `sym`'s places. Fields tied together are one span of
/// validity (spec §6.7), so all of them are the first field declaring their tie: a kill
/// through `m_keys` ends a view into `m_values`.
pub(crate) fn canonical_field(table: &TypeTable, sym: dz_resolve::SymbolId, name: &str) -> String {
    let Some(s) = table.struct_sig(sym) else { return name.to_owned() };
    let tie = s.fields.iter().find(|f| f.name == name).and_then(|f| f.tie.as_ref());
    match tie.and_then(|t| s.fields.iter().find(|f| f.tie.as_ref() == Some(t))) {
        Some(first) => first.name.clone(),
        None => name.to_owned(),
    }
}

fn field(scope: &Scope<'_>, ty: &Ty, name: &str) -> Option<Ty> {
    field_of(scope.table, ty, name)
}

/// The type a place rooted at `local` starts in. A guard local, the hidden one `or` and
/// `if let` hold a handle's guard in, stands for the value it guards (an `Rc<T>`'s `T`),
/// which is where a view of the target and every path under it point (spec §14.5).
pub(crate) fn root_ty(body: &dz_hir::Body, table: &TypeTable, local: dz_hir::LocalId) -> Ty {
    let ty = local_ty(body, table, local);
    match ty.peeled() {
        Ty::Named { args, .. } if is_guard(body, local) && args.len() == 1 => args[0].clone(),
        _ => ty,
    }
}

/// Whether `local` is a guard local, which no program names (spec §14.5).
pub(crate) fn is_guard(body: &dz_hir::Body, local: dz_hir::LocalId) -> bool {
    static_of(local).is_none() && body.local(local).name == "_guard"
}

fn field_of(table: &TypeTable, ty: &Ty, name: &str) -> Option<Ty> {
    let Ty::Named { sym, args } = ty.peeled() else { return None };
    let f = table.struct_sig(*sym)?.fields.iter().find(|f| f.name == name)?;
    Some(table.field_types(*sym, args, std::slice::from_ref(f)).remove(0))
}

/// [`field_of`], through a tuple's parts too, which a place names by number: `h.t.0`. A
/// clause cannot, so what is held to one, [`ties`] and the paths shown, reads `field_of`.
fn part_of(table: &TypeTable, ty: &Ty, name: &str) -> Option<Ty> {
    match ty.peeled() {
        Ty::Tuple(parts) => parts.get(name.parse::<usize>().ok()?).cloned(),
        _ => field_of(table, ty, name),
    }
}

/// Whether `ty`'s field `name` has a tie, `@text`: the memory views of it point into.
fn is_tied(table: &TypeTable, ty: &Ty, name: &str) -> bool {
    let Ty::Named { sym, .. } = ty.peeled() else { return false };
    let field = table.struct_sig(*sym).and_then(|s| s.fields.iter().find(|f| f.name == name));
    field.is_some_and(|f| f.tie.is_some())
}

fn internal_path_error(span: Span) -> ties::Error {
    // Resolution normally makes this impossible. Keep error recovery total when the
    // editor supplies an incomplete signature/table rather than panicking in flow.
    ties::Error {
        code: codes::INTERNAL_ERROR,
        span,
        message: "a resolved tie path could not be normalized".into(),
        label: "the signature and its type information disagree".into(),
        help: "this is a compiler bug; please report the source that caused it".into(),
    }
}

/// A kill in caller coordinates. The clause's span stays in the callee's source; a
/// diagnostic at the call must use the call's own span as its primary label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Kill {
    pub place: Place,
    pub clause: Option<Span>,
}

/// Keep elision distinct so diagnostics can explain why a result is tied to an input
/// whole rather than the narrower memory an explicit annotation could name (§6.7).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReturnTie {
    /// `in a` or `in (a, b)`: the result may point into any of them.
    Explicit(Vec<Place>),
    Elided(Place),
    /// No reference-like result.
    None,
    /// A reference-like result with no uniquely known input, an aggregate holding a
    /// view, or unknown provenance.
    Unknown,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ParameterTie {
    Unspecified,
    Known(Place),
    Unknown,
}

impl ReturnTie {
    pub fn ended_by(&self, killed: &Place) -> bool {
        // An `in` path ending at a value means all ties beneath that value, so a kill
        // inside it may end this view as well. Pointer ties are terminal.
        self.places().iter().any(|place| killed.covers(place) || place.covers(killed))
    }

    /// Where the result may point; empty when that is nowhere or unknown.
    pub fn places(&self) -> &[Place] {
        match self {
            Self::Explicit(places) => places,
            Self::Elided(place) => std::slice::from_ref(place),
            Self::None | Self::Unknown => &[],
        }
    }
}

/// A signature read at one call. No body of another function is consulted: effects are
/// a pure function of the signature and argument origins (spec §17.1, invariant 3).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CallEffects {
    pub kills: Vec<Kill>,
    pub result: ReturnTie,
    /// For an explicit result, the written `in` path each of its places came from: a
    /// repeated step, `self@[..T]`, makes several places of one path (spec §8.7).
    pub result_paths: Vec<usize>,
    /// `e: &mut Enemy in world`, in caller coordinates, one entry per parameter. These
    /// are contracts for the body/call checker, not a reason to overwrite an argument's
    /// independently known origin.
    pub parameter_ties: Vec<ParameterTie>,
    /// Some kill's origin is unknown. Consumers must not treat the known kills as a
    /// proof that this call kills nothing else, or use them to narrow its caller's clause.
    pub incomplete: bool,
}

/// Translate every tie in a signature to the caller. The checker has already validated
/// the signature, but failures are returned intact for incremental/editor callers.
pub fn call_effects(scope: &Scope<'_>, bindings: &Bindings) -> Result<CallEffects, ties::Error> {
    call_effects_known(scope, bindings, &Known::default())
}

/// The canonical paths of one signature's clauses, each worked out once: a call's effects are
/// asked for at every walk of the call.
#[derive(Default)]
pub(crate) struct Known {
    each: Kept<Rc<[Path]>>,
    one: Kept<Rc<Path>>,
}

/// What was worked out for each path of a signature, by where the path is.
type Kept<T> = RefCell<Vec<(*const dz_ast::TiePath, T)>>;

/// Empty: a clone of the signature has paths of its own, and is cloned to change them.
impl Clone for Known {
    fn clone(&self) -> Self {
        Known::default()
    }
}

impl Known {
    /// [`normalize_each`] of `path` in `scope`, whose signature is the one this is kept with.
    pub(crate) fn each(
        &self,
        scope: &Scope<'_>,
        path: &dz_ast::TiePath,
    ) -> Result<Rc<[Path]>, ties::Error> {
        kept(&self.each, scope, path, || Ok(normalize_each(scope, path)?.into()))
    }

    /// [`normalize`], as [`Self::each`].
    pub(crate) fn one(
        &self,
        scope: &Scope<'_>,
        path: &dz_ast::TiePath,
    ) -> Result<Rc<Path>, ties::Error> {
        kept(&self.one, scope, path, || Ok(Rc::new(normalize(scope, path)?)))
    }
}

fn kept<T: Clone>(
    known: &Kept<T>,
    scope: &Scope<'_>,
    path: &dz_ast::TiePath,
    find: impl FnOnce() -> Result<T, ties::Error>,
) -> Result<T, ties::Error> {
    if let Some((_, found)) = known.borrow().iter().find(|(p, _)| std::ptr::eq(*p, path)) {
        return Ok(found.clone());
    }
    let found = find()?;
    // Only a clause of the signature itself, which lives as long as `known` does: another
    // path could be freed, and one with a different meaning made at its address.
    let sig = scope.sig;
    let ties = sig.params.iter().filter_map(|p| p.tie.as_ref());
    if sig.kills.iter().chain(&sig.ret_ties).chain(ties).any(|p| std::ptr::eq(p, path)) {
        known.borrow_mut().push((path, found.clone()));
    }
    Ok(found)
}

pub(crate) fn call_effects_known(
    scope: &Scope<'_>,
    bindings: &Bindings,
    known: &Known,
) -> Result<CallEffects, ties::Error> {
    let mut effects = CallEffects {
        kills: Vec::new(),
        result: ReturnTie::None,
        result_paths: Vec::new(),
        parameter_ties: Vec::new(),
        incomplete: false,
    };
    for path in &scope.sig.kills {
        for named in known.each(scope, path)?.iter() {
            match named.bind(bindings) {
                Some(place) => effects.kills.push(Kill { place, clause: Some(path.span) }),
                None => effects.incomplete = true,
            }
        }
    }
    if scope.sig.kills_unknown {
        // An imported C++ receiver is an implicit reference argument too, a `&mut` one unless
        // the method is `const`, which changes nothing it could end (T-0966).
        if scope.sig.takes_self == Some(true) && scope.sig.is_mut {
            effects.unknown_kill(bindings.receiver.as_ref());
        }
        for (i, param) in scope.sig.params.iter().enumerate() {
            if mutable_input(&param.ty) {
                effects.unknown_kill(bindings.params.get(i).and_then(Option::as_ref));
            }
        }
    }
    for param in &scope.sig.params {
        let tied = if let Some(path) = &param.tie {
            match known.one(scope, path)?.bind(bindings) {
                Some(place) => ParameterTie::Known(place),
                None => ParameterTie::Unknown,
            }
        } else {
            ParameterTie::Unspecified
        };
        effects.parameter_ties.push(tied);
    }
    effects.result = if !scope.sig.ret_ties.is_empty() {
        let mut places = Vec::new();
        let mut named = 0;
        for (index, path) in scope.sig.ret_ties.iter().enumerate() {
            for path in known.each(scope, path)?.iter() {
                named += 1;
                if let Some(place) = path.bind(bindings) {
                    places.push(place);
                    effects.result_paths.push(index);
                }
            }
        }
        if places.len() == named {
            ReturnTie::Explicit(places)
        } else {
            ReturnTie::Unknown
        }
    } else if dz_check::ties::holds_view(scope.table, &scope.sig.ret, false) {
        // With no `in`, a result holding a view is in its one view input, whole: a
        // reference, or a struct, tuple or optional holding one (`iter()`'s `SliceIter`).
        // The checker rejects none or several (`DZ0570`, `DZ0571`), and what it leaves
        // alone, a raw pointer from nothing, stays unknown here. A signature read at a
        // call has its type parameters substituted, so a `T?` that became a `str?` lands
        // here too; `Signature::effects` takes that back, since `T` was the element.
        let mut inputs = Vec::new();
        if scope.sig.takes_self.is_some() {
            inputs.push(bindings.receiver.as_ref());
        }
        for (i, param) in scope.sig.params.iter().enumerate() {
            if dz_check::ties::view_input(scope.table, &param.ty) {
                inputs.push(bindings.params.get(i).and_then(Option::as_ref));
            }
        }
        match inputs.as_slice() {
            [Some(place)] => ReturnTie::Elided((*place).clone()),
            _ => ReturnTie::Unknown,
        }
    } else {
        // A view only through a plain type parameter is none: a plain `T` is never a view,
        // only a `view T` is, and that one is counted above (D-0093). So `pop() -> T?`,
        // read in a generic body, holds no view.
        ReturnTie::None
    };
    Ok(effects)
}

impl CallEffects {
    fn unknown_kill(&mut self, place: Option<&Place>) {
        match place {
            Some(place) => self.kills.push(Kill { place: place.clone(), clause: None }),
            None => self.incomplete = true,
        }
    }
}

fn mutable_input(ty: &Ty) -> bool {
    matches!(
        ty,
        Ty::Ref { mutable: true, .. }
            | Ty::Ptr { mutable: true, .. }
            | Ty::Slice { mutable: true, .. }
    )
}

pub(crate) fn points(ty: &Ty) -> bool {
    // A closure points at what it captured (spec §7.8).
    matches!(
        ty,
        Ty::Ref { .. }
            | Ty::Ptr { .. }
            | Ty::Slice { .. }
            | Ty::Str
            | Ty::CStr
            | Ty::Fn { view: true, .. }
    )
}

/// A pointer `or` turns into a reference: `^T`, `own ^T`, C's `^cstr`, and the text and slice
/// pointers `^str` and `^[]T` (spec §5.2, §5.6).
fn or_pointer(ty: &Ty) -> bool {
    match ty {
        Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr => true,
        // Not `(&T)?`, a reference or nothing: it is never untied, since only safe code makes
        // one (T-0323). Nor `(&str)?` and `(&[]T)?`, which are the same for text and a slice:
        // they were `^str` and `^[]T`, pointers, before D-0138 (T-0572).
        _ => false,
    }
}

/// Whether an argument of type `ty`, taken by value, stands for what it views, which is the
/// caller's: a reference, a view struct, or a tuple, an array or an optional holding one, `(&T)?`,
/// `(&T, i32)`, `[2]&T` (spec §6.7, T-1343). Asked of the caller, of the callee's own body and of
/// the report alike: each once knew fewer of them, and what one missed was followed by none.
pub(crate) fn given_views(ty: &Ty, table: &TypeTable) -> bool {
    points(ty)
        || table.placed_as_view(ty)
        || matches!(ty, Ty::Tuple(_) | Ty::Array { .. } | Ty::Optional(_) | Ty::Each(_))
            && dz_check::ties::holds_view(table, ty, false)
}

/// What the element `e` is of, and its index: of an array or a slice, or of a container of the
/// standard library, whose `index` does nothing but find it (T-1547).
pub(crate) fn element_of(
    res: &dz_resolve::Resolution,
    body: &dz_hir::Body,
    e: dz_hir::ExprId,
) -> Option<(dz_hir::ExprId, dz_hir::ExprId)> {
    use dz_hir::{Callee, ExprKind};
    let std = |ty: &Ty| matches!(ty.peeled_refs(), Ty::Named { sym, .. } if res.symbol(*sym).module == res.prelude);
    match &body.expr(e).kind {
        ExprKind::Index { base, index } => Some((*base, *index)),
        ExprKind::Call { callee: Callee::Method { recv, name, .. }, args }
            if matches!(name.as_str(), "index" | "index_mut") && std(body.ty(*recv)) =>
        {
            let [index] = args[..] else { return None };
            Some((*recv, index))
        }
        _ => None,
    }
}

/// Whether a value of `ty` may hold a view somewhere inside it, other than through a
/// pointer field, which stays unchecked (spec §6.7). A type parameter may.
pub(crate) fn contains_views(ty: &Ty, table: &TypeTable) -> bool {
    dz_check::ties::holds_view(table, ty, true)
}

/// The narrowest set of places describing a collection of effects, in first-occurrence
/// order. Repeated effects and descendants already covered by a whole-place kill add
/// nothing. This does not merge siblings: killing both fields need not kill inline
/// storage belonging to their enclosing value.
pub fn minimal(places: &[Place]) -> Vec<Place> {
    let mut out: Vec<Place> = Vec::new();
    for place in places {
        if out.iter().any(|p| p.covers(place)) {
            continue;
        }
        out.retain(|p| !place.covers(p));
        out.push(place.clone());
    }
    out
}

/// Clause disagreements, with indices into the supplied effects so the body walker can
/// retain the original spans and offer one complete replacement clause.
///
/// A clause is the most a body may kill (spec §6.7, D-0135), so the one disagreement is a
/// kill it leaves out. A path the body never kills, or one wider than what dies, is a
/// promise the body keeps: DZ0416 and DZ0417 said otherwise until r174.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Mismatch {
    Missing { actual: usize },
}

/// Compare an exact body summary with its clause (spec §6.7). Call only once the body
/// analysis is complete, so a kill the walk could not follow is not taken for none.
pub fn compare(declared: &[Place], actual: &[Place]) -> Vec<Mismatch> {
    let one = |places: &[Place]| places.iter().map(|p| vec![p.clone()]).collect::<Vec<_>>();
    compare_ties(&one(declared), &one(actual))
}

/// [`compare`], over the ties each path names rather than the path as written ([`ties`]):
/// `s@text` and `s@text@items` are one clause when a `List<u8>` owns nothing else.
pub fn compare_ties(declared: &[Vec<Place>], actual: &[Vec<Place>]) -> Vec<Mismatch> {
    let mut out = Vec::new();
    // A clause says every kill, by the types it names.
    for (i, leaves) in actual.iter().enumerate() {
        if leaves.iter().any(|leaf| !declared.iter().flatten().any(|d| d.contains(leaf))) {
            out.push(Mismatch::Missing { actual: i });
        }
    }
    out
}

/// The ties `place` names, of type `root` at its local (spec §6.7: a path that ends
/// without a tie means every tie under it). Each is the memory behind a tied pointer, a
/// union's or optional's payload, the elements of a type with `[*]`, or what an unknown
/// type might own; a plain field names none. Clauses are compared over these.
pub fn ties(scope: &Scope<'_>, place: &Place, root: &Ty) -> Vec<Place> {
    // A reference or pointer parameter's place is what it points at.
    let mut ty = Some(root.peeled().clone());
    // Some field of a value (§13.6) names whatever ties each has: those of the value.
    if let Some(at) = place.walked() {
        let held = Place { local: place.local, steps: place.steps[..at].to_vec() };
        return ties(scope, &held, root);
    }
    for (i, step) in place.steps.iter().enumerate() {
        ty = match (ty, step) {
            // Memory is behind a pointer. This is what is behind a reference, made up where that has
            // the name of the slot the reference is kept in, and a clause names both by that.
            (Some(t), Step::Storage) if !matches!(t, Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                let slot = Place { local: place.local, steps: place.steps[..i].to_vec() };
                let named = ties(scope, &slot, root);
                return if named.is_empty() { vec![place.clone()] } else { named };
            }
            (Some(t), Step::Field(name)) => match field(scope, &t, name) {
                // Plain bytes a tie names, a short `String`'s text: memory named whole, so
                // a kill anywhere in it is a kill of it (T-0156).
                Some(next) if tied_bytes(scope, &t, name, &next) => {
                    let held = Place { local: place.local, steps: place.steps[..=i].to_vec() };
                    return vec![canonical_place(scope.table, scope.res, root, &held)];
                }
                Some(next) => Some(next),
                // A field its type does not have, reached through a cast (a `^mut void`
                // read as a struct): no path can name it, so what holds it is the tie,
                // named whole, as a clause would write it.
                None => {
                    let held = Place { local: place.local, steps: place.steps[..i].to_vec() };
                    return vec![canonical_place(scope.table, scope.res, root, &held)];
                }
            },
            (Some(t), Step::Elements | Step::Element(_)) => match ties::elements(scope, &t) {
                // Entries that can only be iterated are named whole where a path ends at
                // them (spec §6.7). A path that goes on, a kill inside one,
                // `slots.get_mut(k).items.push(…)`, goes into the part of an entry a map
                // lets change, as a `List`'s does (T-0314); where the type says no such part,
                // it is a kill of the entries, which is all a clause can write (T-0306).
                Some(None) if i + 1 < place.steps.len() => {
                    match ties::entry_type(scope.table, &t) {
                        Some(entry) => Some(entry),
                        None => {
                            let held =
                                Place { local: place.local, steps: place.steps[..=i].to_vec() };
                            return vec![canonical_place(scope.table, scope.res, root, &held)];
                        }
                    }
                }
                found => found.flatten(),
            },
            _ => None,
        };
    }
    let mut out = Vec::new();
    match ty {
        // What a path through a `&mut` in a field names is what it refers to, which a write through
        // it, or a call that says `kills self.items`, ends. The reference owns nothing (T-1152).
        Some(Ty::Ref { mutable: true, inner }) if !place.steps.is_empty() => {
            collect_ties(scope, place, &inner, &mut out, 0)
        }
        Some(ty) => collect_ties(scope, place, &ty, &mut out, 0),
        // Memory named whole: the storage behind a pointer, or an iterable's entries.
        None => out.push(place.clone()),
    }
    // A field read through another type's tie is that tie: a `SlotMap`'s three lists are
    // its one `@items`.
    out.iter().map(|p| canonical_place(scope.table, scope.res, root, p)).collect()
}

/// Whether field `name` of `owner`, of type `ty`, is plain bytes a tie names: the value's
/// own memory, which a clause can name though it owns nothing, as a short `String` keeps
/// its text in place (T-0156). A tied field that is a pointer names what it points at, and
/// one that is a view or owns memory names that.
fn tied_bytes(scope: &Scope<'_>, owner: &Ty, name: &str, ty: &Ty) -> bool {
    let Ty::Named { sym, .. } = owner.peeled() else { return false };
    let Some(s) = scope.table.struct_sig(*sym) else { return false };
    s.fields.iter().any(|f| f.name == name && f.tie.is_some()) && plain_bytes(ty)
}

/// Whether `ty` is plain data: numbers, or an array of them, holding no pointer or view
/// and owning nothing.
fn plain_bytes(ty: &Ty) -> bool {
    match ty {
        Ty::Array { elem, .. } => plain_bytes(elem),
        Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char => true,
        _ => false,
    }
}

fn collect_ties(scope: &Scope<'_>, place: &Place, ty: &Ty, out: &mut Vec<Place>, depth: usize) {
    if depth > 6 {
        out.push(place.clone());
        return;
    }
    match ty {
        // What a `^mut void` points at may own anything, so it is named whole.
        Ty::Optional(_) | Ty::Param(_) | Ty::Assoc(_) | Ty::Void => out.push(place.clone()),
        Ty::Array { elem, .. } => {
            collect_ties(scope, &place.followed_by(&[Step::Elements]), elem, out, depth + 1)
        }
        Ty::Tuple(_) if body::moves_memory(ty, scope.table) => out.push(place.clone()),
        Ty::Named { sym, args } => match scope.table.get(*sym) {
            // A trait object: what it is may own anything, so it is named whole, as a type
            // parameter is. Naming nothing made a call through `&mut Trait` kill nothing,
            // and a view into the object survived it (T-0203).
            Some(dz_check::ItemSig::Trait(_)) => out.push(place.clone()),
            Some(dz_check::ItemSig::Union { .. }) => {
                if body::moves_memory(ty, scope.table) {
                    out.push(place.clone());
                }
            }
            // So may the member of a C type its tag says is there (D-0237).
            Some(dz_check::ItemSig::Struct(_)) if scope.table.tag_guards(*sym) => {
                out.push(place.clone());
            }
            // What a C++ object owns, no field of it shows (T-1147).
            Some(dz_check::ItemSig::Struct(s)) if s.cpp_owned => out.push(place.clone()),
            Some(dz_check::ItemSig::Struct(s)) => {
                let types = scope.table.field_types(*sym, args, &s.fields);
                // Ending a view struct with a `drop` ends what was got from it, wherever that
                // points (D-0226): written over whole, it is named whole, beside what it owns.
                let guard = scope.table.is_view_struct(*sym)
                    && (s.drop.is_some() || scope.table.base_has_drop(*sym));
                if guard {
                    out.push(place.clone());
                }
                // A `drop` freeing memory behind an untied `own` pointer owns something no
                // path inside it names, so the value is named whole.
                if s.drop.is_some()
                    && s.fields
                        .iter()
                        .zip(&types)
                        .any(|(f, t)| f.tie.is_none() && matches!(t, Ty::OwnPtr { .. }))
                {
                    out.push(place.clone());
                    return;
                }
                let mut seen = Vec::new();
                for (f, t) in s.fields.iter().zip(types) {
                    let name = canonical_field(scope.table, *sym, &f.name);
                    if seen.contains(&name) {
                        continue;
                    }
                    seen.push(name.clone());
                    let at = place.followed_by(&[Step::Field(name)]);
                    match t {
                        Ty::Ptr { .. } | Ty::OwnPtr { .. } if f.tie.is_some() => {
                            out.push(at.followed_by(&[Step::Storage]))
                        }
                        // An untied pointer is unchecked (§6.7).
                        Ty::Ptr { .. } | Ty::OwnPtr { .. } => {}
                        t if f.tie.is_some() && plain_bytes(&t) => out.push(at),
                        t => collect_ties(scope, &at, &t, out, depth + 1),
                    }
                }
                // Behind a pointer, the elements are not among the fields, so `[*]` is
                // reached through what `Index` or `Iterable` says (§6.7).
                match ties::elements(scope, ty) {
                    Some(Some(e)) => collect_ties(
                        scope,
                        &place.followed_by(&[Step::Elements]),
                        &e,
                        out,
                        depth + 1,
                    ),
                    // Entries that are values computed on the way, as a `String`'s
                    // characters are, are no memory of its own to name.
                    Some(None) => {
                        let item = ties::iterated(scope, ty);
                        if item.is_none_or(|t| {
                            points(&t)
                                || contains_views(&t, scope.table)
                                || body::moves_memory(&t, scope.table)
                        }) {
                            out.push(place.followed_by(&[Step::Elements]))
                        }
                    }
                    None => {}
                }
            }
            _ => {}
        },
        _ => {}
    }
}
