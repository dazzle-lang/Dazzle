//! Where each allocation goes: a scope's region, the caller's result placement, or the heap
//! (spec §14.6, T-0117 stages 1 and 2, T-0119).
//!
//! A **site** is a call to a **result function**: one whose value owns memory and which
//! takes, out of sight, where to build it — a hidden last parameter, `_dz_result` in the C++
//! ([`result_functions`] says which take one). That is every constructor whose struct keeps
//! an allocator, `std`'s containers among them (`List<T>()`, `String(…)`, `HashMap`,
//! `HashSet`, `SlotMap`, `Path`, `Box`), which store it as `#placement`, and every function
//! returning such a value (`String::from`). Inside one, a site whose value is returned is
//! built there ([`Decision::Result`]); at a call, the caller passes its region, its own
//! result placement, or the heap, decided the same way for every site.
//!
//! Two more calls are sites that always keep the heap, so they are shown: `Rc(…)`, which a
//! `Weak` can outlive, and a call to the program's own function that takes an allocator
//! parameter left at `Allocators::Global`, since what it does with it is out of sight here.
//!
//! Each site is decided in two steps, per body and from nothing but that body and the
//! signatures it calls, so the editor, `dz placements` and codegen read one answer:
//!
//! 1. **The proposer** (the prototype's stage-1 rule, `dz_cpp/src/regions.rs` at the tag
//!    `regions-prototype`) proposes the region of block `B` for `let x = site` in `B` when
//!    every later use of `x` leaves it where it is: borrowed, indexed, sliced, measured,
//!    walked by a `for`, assigned to, a method's receiver, a field read, or copied.
//! 2. **The region check** walks the body's ties again with the proposals as facts
//!    ([`crate::ties::analyse_regions`]) and sends every placement it refuses to the heap,
//!    its finding as the reason. It shares no rule with the proposer: it is the safety net
//!    the prototype lacked, and a placement both accept is one the tie analysis can follow.
//!
//! Regions are per block, and a value is proposed for the block of the `let` that keeps it,
//! so a placed allocation runs once per entry of its block: the loop rule (T-0117), which
//! the check enforces.
//!
//! **A value assigned to a local** goes where the local lives, as a `let`'s does, and a
//! tuple `let` is followed as a `let` of each part (T-0146). On every pass of a loop the
//! local outlives, `s = String(…)` keeps the heap, since each pass drops the one before. The
//! exception is a local that grows from itself ([`crate::storing::grown_by`]): every
//! assignment holds what it replaces, `lhs = Binary{ lhs: Box(move(lhs)), … }`, so each
//! pass's nodes stay held, and a parser's tree is built in the region of its statement.
//!
//! **A value stored into a container** goes where the container lives (T-0145): an
//! argument a method stores into its receiver ([`crate::storing`]), when the receiver is a
//! local of the body, is proposed for that local's block, or for the result placement when
//! the container is returned. The loop rule has one exception there: a value built on every
//! pass and stored at once, by a method that keeps it, into a container that keeps
//! everything, may go into a region the loop does not end, since the region then grows no
//! faster than the container. The check follows the value into the container and back out:
//! an element taken out, or the container lent as `&mut`, carries it.
//!
//! A copy of a placed value carries no region: copying out of a region builds on the heap
//! (T-0117 step 3, `List::copy` and `HashMap::copy`). Both steps rely on that library rule.
//! `return x` is never a copy, since C++ moves a local it returns.
//!
//! The reasons are what the editor and `dz placements` print after `region: ` and `heap: `,
//! so they are worded here, short and naming the program's own code.

mod escapes;
mod homes;
mod propose;
mod stored;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use dz_ast::Dispatch;
use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, Body, BodyOwner, Callee, ExprId, Hir, LocalId, StmtId};
use dz_project::ModuleId;
use dz_resolve::{Resolution, SymbolId};
use dz_span::{FileId, Span};

use crate::ties::{analyse_regions, Refusal, RegionRefusal};

/// Every body's sites, by the body's owner. A body with no site has no entry.
#[derive(Clone, Debug, Default)]
pub struct Placements {
    bodies: HashMap<BodyOwner, BodyPlacement>,
    /// Each trait default an implementation inherits, and the trait's body whose placement
    /// its copy is emitted with ([`Placements::inherit_defaults`]).
    inherited: HashMap<BodyOwner, BodyOwner>,
    /// The functions that take a hidden result placement ([`result_functions`]).
    results: HashSet<BodyOwner>,
    /// The bodies a build that places only some left out ([`Partly`]).
    left_out: HashSet<BodyOwner>,
    /// Whether the C of one of those was asked for ([`Placements::missed`]).
    missed: std::sync::Arc<std::sync::atomic::AtomicBool>,
    /// The by-value parameters that stay in the call ([`Staying`]).
    staying: Staying,
    /// The fields whose owner keeps an arena for them (T-0120).
    arenas: crate::arenas::OwnerArenas,
    /// The functions that build their result wholly where it is placed
    /// ([`crate::release::skipped_drops`]).
    pub(crate) whole: HashSet<BodyOwner>,
    /// The methods that may put into `self` a value they were not given
    /// ([`crate::release::skipped_drops`]).
    pub(crate) adders: HashSet<BodyOwner>,
}

impl Placements {
    /// The fields whose owner keeps an arena for them, reset when they are cleared
    /// (spec §14.6, T-0120).
    pub fn arenas(&self) -> &crate::arenas::OwnerArenas {
        &self.arenas
    }

    pub fn body(&self, owner: &BodyOwner) -> Option<&BodyPlacement> {
        self.bodies.get(owner).or_else(|| self.bodies.get(self.inherited.get(owner)?))
    }

    /// [`Placements::body`], for writing the body's C: a body that was left out is noted, since
    /// without its placement every value it makes would go to the heap ([`Placements::missed`]).
    pub fn body_for_code(&self, owner: &BodyOwner) -> Option<&BodyPlacement> {
        let left_out = |o: &BodyOwner| self.left_out.contains(o);
        if left_out(owner) || self.inherited.get(owner).is_some_and(left_out) {
            self.missed.store(true, std::sync::atomic::Ordering::Relaxed);
        }
        self.body(owner)
    }

    /// Whether the C of a body that this placed nothing in was asked for: what was written is
    /// wrong, and is written again with every body placed (T-1545).
    pub fn missed(&self) -> bool {
        self.missed.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&BodyOwner, &BodyPlacement)> {
        self.bodies.iter()
    }

    /// Whether the function `owner` takes a hidden result placement: its declaration has
    /// one more parameter than it writes, and every call passes one (stage 2).
    pub fn takes_result(&self, owner: &BodyOwner) -> bool {
        self.results.contains(owner)
    }

    /// A line for each function `of` holds that takes a hidden result placement.
    pub(crate) fn results_of(&self, of: impl Fn(&BodyOwner) -> bool) -> Vec<String> {
        self.results.iter().filter(|o| of(o)).map(|o| format!("result {o:?}")).collect()
    }

    /// The by-value parameters that stay in the call.
    pub fn staying(&self) -> &Staying {
        &self.staying
    }

    /// Record that `locals` of `owner`'s body are dropped by their region's release, and
    /// which of its sites built them ([`crate::release::skipped_drops`]).
    pub(crate) fn mark_skipped(
        &mut self,
        owner: &BodyOwner,
        locals: Vec<LocalId>,
        sites: &[ExprId],
    ) {
        let Some(body) = self.bodies.get_mut(owner) else { return };
        for s in &mut body.sites {
            if sites.contains(&s.call) {
                s.drop_skipped = true;
            }
        }
        body.skipped = locals;
    }

    /// Record that `locals` of `owner`'s generic body are dropped by their region's release
    /// in each instance whose type for them is one the region frees whole (T-0147), which
    /// the instance's code decides ([`crate::release::instance_skips_drop`]).
    pub(crate) fn mark_skipped_per_instance(
        &mut self,
        owner: &BodyOwner,
        locals: Vec<LocalId>,
        sites: &[ExprId],
    ) {
        let Some(body) = self.bodies.get_mut(owner) else { return };
        for s in &mut body.sites {
            if sites.contains(&s.call) {
                s.drop_skipped = true;
                s.per_instance = true;
            }
        }
        body.per_instance = locals;
    }
}

/// The function a call calls, as a body's owner: what [`Placements::takes_result`] and
/// [`Placements::body`] are asked about. `None` for a call through a function value.
pub fn callee_owner(res: &Resolution, callee: &Callee) -> Option<(SymbolId, BodyOwner)> {
    Some(match callee {
        Callee::Fn { sym, .. } => (*sym, BodyOwner::Fn(*sym)),
        Callee::Ctor { owner, index } => (*owner, BodyOwner::Ctor { owner: *owner, index: *index }),
        Callee::Assoc { owner, name, .. } | Callee::BaseMethod { owner, name, .. } => {
            (*owner, BodyOwner::Method { owner: *owner, name: name.clone() })
        }
        Callee::Method { owner, name, .. } => {
            let o = if res.symbol(*owner).kind == dz_resolve::SymbolKind::Trait {
                BodyOwner::TraitDefaults { owner: *owner, name: name.clone() }
            } else {
                BodyOwner::Method { owner: *owner, name: name.clone() }
            };
            (*owner, o)
        }
        // Like a trait method: the trait's signature, which every implementation keeps.
        Callee::TraitFn { trait_sym, name, .. } => {
            (*trait_sym, BodyOwner::TraitDefaults { owner: *trait_sym, name: name.clone() })
        }
        Callee::Value(_) => return None,
    })
}

/// Whether a call makes a handle several may hold, `Rc(value)`: its value lives as long as the
/// last of them.
pub(crate) fn counts_handles(res: &Resolution, callee: &Callee) -> bool {
    let Callee::Ctor { owner, .. } = callee else { return false };
    let s = res.symbol(*owner);
    s.module == res.prelude && matches!(s.name.as_str(), "Rc" | "Weak")
}

/// Whether type `ty` is a handle several may hold: what is behind it lives as long as the last.
pub(crate) fn is_shared_handle(res: &Resolution, ty: &Ty) -> bool {
    let mut ty = ty.peeled_refs();
    while let Ty::Optional(t) | Ty::Fallible(t) = ty {
        ty = t.peeled_refs();
    }
    ty.named().is_some_and(|sym| {
        let s = res.symbol(sym);
        s.module == res.prelude && matches!(s.name.as_str(), "Rc" | "Weak")
    })
}

/// Whether a call is `std`'s `Box(value)`, whose first argument becomes the box's own
/// contents: it lives where the box lives, as a struct literal's fields live where the
/// struct does (spec §14.6, "a `Box`'s contents go where the `Box` goes").
pub(crate) fn boxes_argument(res: &Resolution, callee: &Callee) -> bool {
    match callee {
        Callee::Ctor { owner, .. } => {
            let s = res.symbol(*owner);
            s.name == "Box" && s.module == res.prelude
        }
        _ => false,
    }
}

/// Whether `parent` holds `e`'s value as its own, so `e`'s memory lives where `parent`'s
/// does: a `move`, an `or` (its operand or its fallback), a struct or union literal, a
/// tuple, an array, and the value a `Box` is made of. The proposer and the region check
/// climb the same chain.
pub(crate) fn holds_part(body: &Body, res: &Resolution, parent: ExprId, e: ExprId) -> bool {
    match &body.expr(parent).kind {
        hir::ExprKind::Move(_)
        | hir::ExprKind::StructLit { .. }
        | hir::ExprKind::UnionVariant { .. }
        | hir::ExprKind::Tuple(_)
        | hir::ExprKind::ArrayLit(_) => true,
        hir::ExprKind::Or { operand, clause } => {
            *operand == e || matches!(clause, hir::OrClause::Value(v) if *v == e)
        }
        hir::ExprKind::Call { callee, args } => {
            args.first() == Some(&e) && boxes_argument(res, callee)
        }
        // `error(…)` fails with the `Error` the checker built, which goes where the
        // `return` it is in sends it (spec §9.2, T-0617).
        hir::ExprKind::Builtin { name, .. } => name == "error",
        _ => false,
    }
}

/// Every expression's parent, as [`crate::storing::children`] gives them, with one more
/// edge each from a block's value to the `switch`, `if`, `if let`, `or` or plain block it
/// is the value of, marked `true`: that one holds the value whole, moved out of its block,
/// as the proposer's `valued_by` follows it (T-0334). A formatting macro's body is not one.
pub(crate) fn value_parents(body: &Body) -> HashMap<ExprId, (ExprId, bool)> {
    let mut up = HashMap::new();
    for i in 0..body.exprs.len() as u32 {
        let p = ExprId(i);
        for c in crate::storing::children(body, p) {
            up.insert(c, (p, false));
        }
        if matches!(body.ty(p), Ty::Void | Ty::Never | Ty::Error) {
            continue;
        }
        let mut valued = |b: BlockId| {
            if let Some(&s) = body.block(b).stmts.last() {
                if let hir::StmtKind::Expr(v) = body.stmt(s).kind {
                    up.insert(v, (p, true));
                }
            }
        };
        match &body.expr(p).kind {
            hir::ExprKind::Block(b) => valued(*b),
            hir::ExprKind::If { then, else_branch, .. }
            | hir::ExprKind::IfLet { then, else_branch, .. } => {
                valued(*then);
                if let Some(b) = else_branch {
                    valued(*b);
                }
            }
            hir::ExprKind::Switch { arms, default, .. } => {
                for arm in arms {
                    valued(arm.body);
                }
                if let Some(b) = default {
                    valued(*b);
                }
            }
            hir::ExprKind::Or { clause: hir::OrClause::Block { body: b, .. }, .. } => valued(*b),
            _ => {}
        }
    }
    up
}

/// What holds `e`'s value as its own, climbed as far as anything does: through
/// [`holds_part`], and out of a block to the expression it is the value of
/// ([`value_parents`]). The loop rules of the region check climb this way, as the proposer
/// does, so the check accepts what the proposer places (T-0563).
pub(crate) fn held_top(
    body: &Body,
    res: &Resolution,
    up: &HashMap<ExprId, (ExprId, bool)>,
    mut e: ExprId,
) -> ExprId {
    while let Some(&(p, valued)) = up.get(&e) {
        if !valued && !holds_part(body, res, p, e) {
            break;
        }
        e = p;
    }
    e
}

/// Whether `site` makes the message of an `error(…)`, which only the `return` it is in ever
/// holds (spec §9.2).
pub(crate) fn is_error_message(
    body: &Body,
    res: &Resolution,
    up: &HashMap<ExprId, (ExprId, bool)>,
    site: ExprId,
) -> bool {
    if site.0 as usize >= body.exprs.len() {
        return false;
    }
    let mut e = formatted_by(body, site).unwrap_or(site);
    while let Some(&(p, valued)) = up.get(&e) {
        if matches!(&body.expr(p).kind, hir::ExprKind::Builtin { name, .. } if name == "error") {
            return true;
        }
        if !valued && !holds_part(body, res, p, e) {
            return false;
        }
        e = p;
    }
    false
}

/// Whether `e` is a field of `self`, by fields alone: `m_items`, `self.a.b`. What a
/// constructor builds there lives where the value it makes is placed.
pub(crate) fn self_field(body: &Body, e: ExprId) -> bool {
    fn root(body: &Body, e: ExprId) -> bool {
        match body.expr(e).kind {
            hir::ExprKind::Local(l) => body.local(l).name == "self",
            hir::ExprKind::Deref(inner) => {
                matches!(body.expr(inner).kind, hir::ExprKind::Local(l) if body.local(l).name == "self")
            }
            hir::ExprKind::Field { base, .. } => root(body, base),
            _ => false,
        }
    }
    matches!(body.expr(e).kind, hir::ExprKind::Field { base, .. } if root(body, base))
}

/// Whether a fallible call whose value is an `inner` builds nothing but its error, whatever its instance:
/// a `T` may be a type that owns memory. [`keeps_allocator`] says that it keeps none, since that is asked of
/// a signature, and answered so here `return read<T>() or return none` put what it returned in its own region,
/// which ends with it (T-1594).
pub(crate) fn builds_only_error(table: &TypeTable, res: &Resolution, inner: &Ty) -> bool {
    let refers = matches!(inner, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. });
    refers || !inner.has_params() && !inner.mentions_self() && !keeps_allocator(table, res, inner)
}

/// Whether `call` is a fallible call whose value owns no memory under `or return`: it
/// builds only its error, and only on the path that hands it on and leaves the body, so it
/// adds to its placement at most once however many passes its loop has run (T-0617). Asked
/// by the proposer and by the region check alike, so the two agree.
pub(crate) fn error_returned_at_once(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    call: ExprId,
) -> bool {
    let Ty::Fallible(inner) = body.ty(call) else { return false };
    if !builds_only_error(table, res, inner) {
        return false;
    }
    body.exprs.iter().any(|x| match &x.kind {
        hir::ExprKind::Or { operand, clause: hir::OrClause::Value(v) } => {
            *operand == call && matches!(body.expr(*v).kind, hir::ExprKind::Return(None))
        }
        _ => false,
    })
}

/// Whether the site `call` is the value of a `return`, or a part of that value: made at most
/// once however many passes its loop has run, since the `return` leaves the loop, as
/// `return format!(…)` does in a search for the first thing wrong (T-0309). Not when the
/// returned expression may leave another way, by a `break` or a `continue` under it
/// (`f() or continue`): that makes the value and stays in the loop. Asked by the proposer
/// and by the region check alike, so the two agree (T-0397).
pub(crate) fn returned_at_once(body: &Body, res: &Resolution, call: ExprId) -> bool {
    let mut parent: HashMap<ExprId, ExprId> = HashMap::new();
    for i in 0..body.exprs.len() as u32 {
        for c in crate::storing::children(body, ExprId(i)) {
            parent.insert(c, ExprId(i));
        }
    }
    let mut top = formatted_by(body, call).unwrap_or(call);
    while let Some(&p) = parent.get(&top) {
        if !holds_part(body, res, p, top) {
            break;
        }
        top = p;
    }
    let returned = parent
        .get(&top)
        .is_some_and(|p| matches!(body.expr(*p).kind, hir::ExprKind::Return(Some(v)) if v == top));
    if !returned {
        return let_returned_at_once(body, top);
    }
    let mut under = vec![top];
    while let Some(e) = under.pop() {
        if matches!(body.expr(e).kind, hir::ExprKind::Break(_) | hir::ExprKind::Continue(_)) {
            return false;
        }
        under.extend(crate::storing::children(body, e));
    }
    true
}

/// Whether `value` is a `let`'s, and the same block returns that local with nothing between
/// that could go on to the loop's next pass: `let mut out = format!(…)`, grown, then
/// `return out` (T-0138). The pass that makes it always returns it, so it is made at most
/// once, as [`returned_at_once`]'s `return format!(…)` is. Any `break` or `continue` written
/// between them, an inner loop's too, counts against it.
fn let_returned_at_once(body: &Body, value: ExprId) -> bool {
    for block in &body.blocks {
        let Some(at) = block.stmts.iter().position(|s| {
            matches!(body.stmt(*s).kind, hir::StmtKind::Let { local: Some(_), init: Some(v) } if v == value)
        }) else {
            continue;
        };
        let hir::StmtKind::Let { local: Some(local), .. } = body.stmt(block.stmts[at]).kind else {
            return false;
        };
        let start = body.stmt(block.stmts[at]).span.start;
        let returns = block.stmts[at + 1..].iter().find(|s| {
            let hir::StmtKind::Expr(e) = body.stmt(**s).kind else { return false };
            let hir::ExprKind::Return(Some(v)) = body.expr(e).kind else { return false };
            matches!(body.expr(v).kind, hir::ExprKind::Local(l) if l == local)
        });
        let Some(ret) = returns else { return false };
        let end = body.stmt(*ret).span.end;
        return !body.exprs.iter().any(|e| {
            matches!(e.kind, hir::ExprKind::Break(_) | hir::ExprKind::Continue(_))
                && e.span.start >= start
                && e.span.end <= end
        });
    }
    false
}

/// When `e` is the text a `format!` builds — the first `let` of the macro's body, moved
/// out as its last statement (`dz_check`'s lowering) — the macro's own expression, whose
/// value the text is.
pub(crate) fn formatted_by(body: &Body, e: ExprId) -> Option<ExprId> {
    (0..body.exprs.len() as u32).map(ExprId).find(|f| format_text(body, *f) == Some(e))
}

/// When `f` is a `format!`, the site that builds its text: the init of the first `let` of
/// the macro's body, when its last statement moves that local out. The inverse of
/// [`formatted_by`].
pub(crate) fn format_text(body: &Body, f: ExprId) -> Option<ExprId> {
    let hir::ExprKind::Formatted { body: block, .. } = body.expr(f).kind else { return None };
    let stmts = &body.block(block).stmts;
    let (first, last) = (stmts.first()?, stmts.last()?);
    let hir::StmtKind::Let { local: Some(text), init: Some(init) } = body.stmt(*first).kind else {
        return None;
    };
    let hir::StmtKind::Expr(tail) = body.stmt(*last).kind else { return None };
    let hir::ExprKind::Move(moved) = body.expr(tail).kind else { return None };
    matches!(body.expr(moved).kind, hir::ExprKind::Local(l) if l == text).then_some(init)
}

/// The functions that take a hidden result placement (spec §14.6, T-0117 stage 2): each
/// whose result keeps an allocator ([`keeps_allocator`]), looking through `?`, decided
/// from signatures alone so that a declaration and every call agree:
///
/// - a free function, or a struct's or union's method that is neither `virtual` nor
///   `override`, that takes no allocator parameter of its own (a stage 1 site already says
///   where it builds);
/// - a trait's method, decided by the trait's signature, so every implementation (its
///   `ImplMethod` body, and the default `dz_mono` copies into it), the trait object's
///   vtable slot and a call through a bound all take one or none alike;
/// - a `virtual` method and every `override` of it, decided by the signature of the base
///   that declares it `virtual` (T-0141), since they share one C++ signature: a call
///   through the base and one on the derived type take one or none alike, and a base whose
///   result is its type parameter (`-> T`) gives none to an override returning a `String`.
///
/// A function type takes one by the same rule ([`keeps_allocator`] on its result), so a
/// function value is called like a function; where the function it names takes none,
/// codegen adapts it.
pub fn result_functions(hir: &Hir, table: &TypeTable, res: &Resolution) -> HashSet<BodyOwner> {
    let keeps = Keeps::of(res);
    let holds = |t: &Ty| holds_allocator(table, keeps, t, &mut Vec::new());
    let mut out = HashSet::new();

    let mut traits: HashSet<SymbolId> =
        table.impls().iter().map(|i| i.trait_ref.trait_sym).collect();
    for (_, body) in hir.bodies() {
        if let BodyOwner::TraitDefaults { owner, .. } | BodyOwner::Method { owner, .. } =
            &body.owner
        {
            if res.symbol(*owner).kind == dz_resolve::SymbolKind::Trait {
                traits.insert(*owner);
            }
        }
    }
    for t in traits {
        let Some(s) = table.methods_sig(t) else { continue };
        for (name, sig) in &s.methods {
            if !(sig.fallible && keeps.error.is_some()) && !holds(&sig.ret) {
                continue;
            }
            out.insert(BodyOwner::TraitDefaults { owner: t, name: name.clone() });
            out.insert(BodyOwner::Method { owner: t, name: name.clone() });
            for (idx, imp) in table.impls().iter().enumerate() {
                if imp.trait_ref.trait_sym == t {
                    out.insert(BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() });
                }
            }
        }
    }

    for (_, body) in hir.bodies() {
        // A constructor builds into wherever its value is placed (round 3), when a field
        // keeps an allocator: it takes that placement and builds its fields there.
        if let BodyOwner::Ctor { owner, .. } = &body.owner {
            let fields = table.struct_sig(*owner).map(|s| s.fields.as_slice()).unwrap_or(&[]);
            let boxed = Some(*owner) == keeps.boxed;
            if (boxed || fields.iter().any(|f| holds(&f.ty)))
                && allocator_param(res, body).is_none()
            {
                out.insert(body.owner.clone());
            }
            continue;
        }
        // A field's default builds into wherever its struct is placed, as a constructor
        // does, when the field keeps an allocator and the default builds something:
        // `from: ^mut Allocator = null` allocates nothing, so it has nothing to place (T-0398).
        if let BodyOwner::FieldDefault { owner, index } = &body.owner {
            let builds = body.exprs.iter().any(|e| {
                matches!(e.kind, hir::ExprKind::Call { .. } | hir::ExprKind::StructLit { .. })
            });
            if builds
                && table
                    .struct_sig(*owner)
                    .and_then(|s| s.fields.get(*index))
                    .is_some_and(|f| holds(&f.ty))
            {
                out.insert(body.owner.clone());
            }
            continue;
        }
        // A `copy` builds into wherever the copy is placed, as a constructor does (T-0140).
        if let BodyOwner::Copy(owner) = &body.owner {
            if placed_copy_kind(table, res, *owner) == Some(PlacedCopy::Written) {
                out.insert(body.owner.clone());
            }
            continue;
        }
        let sig = match &body.owner {
            BodyOwner::Fn(sym) => match table.get(*sym) {
                Some(ItemSig::Fn(sig)) => sig,
                _ => continue,
            },
            BodyOwner::Method { owner, name }
                if res.symbol(*owner).kind != dz_resolve::SymbolKind::Trait =>
            {
                match table.methods_sig(*owner).and_then(|s| s.methods.get(name)) {
                    Some(sig) => sig,
                    None => continue,
                }
            }
            _ => continue,
        };
        // A `virtual` method and its overrides are decided below, together.
        let fails = sig.fallible && keeps.error.is_some();
        if sig.dispatch != Dispatch::Static
            || !(fails || holds(&body.ret))
            || allocator_param(res, body).is_some()
        {
            continue;
        }
        out.insert(body.owner.clone());
    }

    // A `virtual` method and its overrides share one C++ signature, so the base that
    // declares it `virtual` decides for all of them, as a trait's signature does for its
    // implementations (T-0141). A body-less `virtual` has no body to find, so every
    // struct's own methods are read from its signature.
    // An allocator parameter of its own, as `allocator_param` finds in a body.
    let allocator = |t: &Ty| {
        matches!(t, Ty::Ptr { inner, .. }
            if matches!(&**inner, Ty::Named { sym, .. } if Some(*sym) == keeps.allocator))
    };
    for (i, s) in res.symbols.iter().enumerate() {
        if s.kind != dz_resolve::SymbolKind::Struct {
            continue;
        }
        let sym = SymbolId(i as u32);
        let Some(sig) = table.struct_sig(sym).filter(|s| s.polymorphic) else { continue };
        for (key, m) in &sig.methods {
            if m.dispatch == Dispatch::Static {
                continue;
            }
            let Some(root) = virtual_root(table, sym, key, m) else { continue };
            let fails = root.fallible && keeps.error.is_some();
            if (fails || holds(&root.ret))
                && !root.params.iter().any(|p| p.has_default && allocator(&p.ty))
            {
                out.insert(BodyOwner::Method { owner: sym, name: key.clone() });
            }
        }
    }
    out
}

/// The `virtual` declaration that method `key` of struct `sym` is, or overrides: the one
/// whose signature it shares (spec §7.3). An `override` replaces the nearest base's method
/// of its name, itself perhaps an `override`, so the chain is climbed to the `virtual`.
fn virtual_root<'t>(
    table: &'t TypeTable,
    sym: SymbolId,
    key: &str,
    m: &'t dz_check::FnSig,
) -> Option<&'t dz_check::FnSig> {
    if m.dispatch == Dispatch::Virtual {
        return Some(m);
    }
    let name = key.split('#').next().unwrap_or(key);
    table.with_bases(sym).into_iter().skip(1).find_map(|b| {
        let bsig = table.struct_sig(b)?;
        let theirs = bsig.methods.get(bsig.overloads.get(name)?.first()?)?;
        (theirs.dispatch == Dispatch::Virtual).then_some(theirs)
    })
}

/// How a struct's copy is built in a placement (T-0140), when it can be.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlacedCopy {
    /// Its own `copy`, which takes the placement as a result function does and reads it
    /// as `#placement`: `List`, `HashMap`.
    Written,
    /// Field by field, each field that keeps an allocator copied into the placement, the
    /// rest as C++ copies them: `String`, `Path`, `HashSet`, a program's own struct of them.
    Memberwise,
}

/// Whether struct `sym` has a copy that builds in a placement, and how (T-0140): one whose
/// fields keep an allocator, written by the program (no base, no `virtual` method, not a
/// `view struct`), with a `copy` of its own or neither `copy` nor `drop`. Its C++ has one
/// more constructor, `T(::dz::copy_tag, const T&, ^mut Allocator)`; the plain copy
/// constructor builds on the heap. Decided from the declaration, so codegen and every
/// instance agree; whether a given instance can be copied at all is [`placed_copy`]'s.
pub fn placed_copy_kind(table: &TypeTable, res: &Resolution, sym: SymbolId) -> Option<PlacedCopy> {
    let s = table.struct_sig(sym)?;
    if s.opaque
        || s.is_union
        || s.cpp_owned
        || s.polymorphic
        || s.base.is_some()
        || table.is_view_struct(sym)
    {
        return None;
    }
    let keeps = Keeps::of(res);
    // A `Box` keeps its allocator in its allocation, not in a field.
    if keeps.boxed != Some(sym)
        && !s.fields.iter().any(|f| holds_allocator(table, keeps, &f.ty, &mut Vec::new()))
    {
        return None;
    }
    match (&s.copy, &s.drop) {
        (Some(_), _) => Some(PlacedCopy::Written),
        (None, None) => Some(PlacedCopy::Memberwise),
        (None, Some(_)) => None,
    }
}

/// Whether a copy of `ty` can be built in a placement rather than on the heap (T-0140): it
/// is copyable, keeps an allocator, and its struct has a placed copy ([`placed_copy_kind`]);
/// built field by field, every field that keeps an allocator is placed too, so the whole
/// copy is where it is placed.
pub fn placed_copy(table: &TypeTable, res: &Resolution, ty: &Ty) -> bool {
    let Ty::Named { sym, args } = ty else { return false };
    // Asked of every place a body reads, so once for each type (T-0291).
    let Some(known) = table.kept::<KnownCopies>() else { return find_placed_copy(table, res, ty) };
    if let Some((_, answer)) =
        known.0.borrow().get(sym).and_then(|l| l.iter().find(|(a, _)| a == args))
    {
        return *answer;
    }
    let answer = find_placed_copy(table, res, ty);
    known.0.borrow_mut().entry(*sym).or_default().push((args.clone(), answer));
    answer
}

/// [`placed_copy`]'s answers, by symbol and type arguments.
#[derive(Default)]
struct KnownCopies(RefCell<HashMap<SymbolId, Vec<Answer>>>);

/// One instance's type arguments, and its answer.
type Answer = (Vec<Ty>, bool);

fn find_placed_copy(table: &TypeTable, res: &Resolution, ty: &Ty) -> bool {
    fn go(table: &TypeTable, res: &Resolution, ty: &Ty, seen: &mut Vec<Ty>) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        if seen.contains(ty) || !table.copyable(ty) || !keeps_allocator(table, res, ty) {
            return false;
        }
        seen.push(ty.clone());
        match placed_copy_kind(table, res, *sym) {
            Some(PlacedCopy::Written) => true,
            Some(PlacedCopy::Memberwise) => {
                let Some(s) = table.struct_sig(*sym) else { return false };
                table
                    .field_types(*sym, args, &s.fields)
                    .iter()
                    .all(|f| !keeps_allocator(table, res, f) || go(table, res, f, seen))
            }
            None => false,
        }
    }
    go(table, res, ty, &mut Vec::new())
}

/// The module a body belongs to.
pub fn owner_module(table: &TypeTable, res: &Resolution, owner: &BodyOwner) -> ModuleId {
    let sym = match owner {
        BodyOwner::Fn(s)
        | BodyOwner::Copy(s)
        | BodyOwner::Drop(s)
        | BodyOwner::Const(s)
        | BodyOwner::Static(s) => *s,
        BodyOwner::Method { owner, .. }
        | BodyOwner::Ctor { owner, .. }
        | BodyOwner::AssocConst { owner, .. }
        | BodyOwner::FieldDefault { owner, .. }
        | BodyOwner::PayloadDefault { owner, .. }
        | BodyOwner::TraitDefaults { owner, .. } => *owner,
        BodyOwner::ImplMethod { imp, .. } => return table.impls()[*imp as usize].module,
        BodyOwner::Closure { parent, .. } => return owner_module(table, res, parent),
    };
    res.symbol(sym).module
}

/// The by-value parameters that stay in the call: the function only reads, borrows, copies
/// or drops what it is given there, or hands it to another such parameter, so the value is
/// gone when the call returns. A value passed to one may be in its caller's region, and
/// frees into it when the callee drops it: nothing changes in how the call is made.
///
/// Inferred from bodies, only for a call that reaches one known body: a free function, or a
/// struct's or union's method that is neither `virtual` nor `override`. It is a summary of
/// each module's functions, as a `kills` clause is a part of a signature, but inferred and
/// not written: worked out module by module in dependency order ([`staying_params`]), each
/// from the module's own bodies and the summaries of the modules it depends on, so a call
/// into another of the program's modules relies on it as one within the module does
/// (T-0142).
#[derive(Clone, Debug, Default)]
pub struct Staying {
    params: HashMap<BodyOwner, (ModuleId, Vec<usize>)>,
    /// The by-value parameters a method stores into `self` (T-0145): each with whether
    /// every call keeps it, never dropping it ([`crate::storing`]).
    stored: HashMap<BodyOwner, (ModuleId, Vec<(usize, bool)>)>,
    /// The by-value parameters a constructor moves into a field of `self` and uses nowhere
    /// else (T-0671): each is an owned part of the value constructed, as a struct literal's
    /// field is, so its argument lives where that value does. A constructor has no result
    /// type to write `in p@home` on (D-0097), so it is read from the body.
    ctor_kept: HashMap<BodyOwner, (ModuleId, Vec<usize>)>,
    /// The inputs whose memory a function of the program's may keep somewhere its signature
    /// does not name, `None` its `self` (T-0997): a caller builds what it hands in there on the
    /// heap ([`crate::ties::analyse_leaving`]). `std`'s signatures are trusted to say all.
    left: HashMap<BodyOwner, (ModuleId, Vec<Option<usize>>)>,
    /// The same for calls that name no one body, from the whole program (T-0997).
    dispatched: Dispatched,
}

/// What may leave by a call that does not say which body it runs ([`Staying::left`]): the sum
/// over every body it may run, whichever module each is in. A rebuild that places only some
/// modules compares it whole ([`Placements::shared`]).
#[derive(Clone, Debug, Default, PartialEq)]
struct Dispatched {
    /// By a trait's method, or a `virtual` one and its overrides.
    methods: std::collections::BTreeMap<String, Vec<Option<usize>>>,
    /// By a function value, by position among its arguments.
    values: Vec<Option<usize>>,
    /// The types whose `drop`, or method of a trait of `std`'s, lets part of them leave: code
    /// runs these with no call written, so a body with such a value places nothing.
    unseen: std::collections::BTreeSet<SymbolId>,
}

impl Dispatched {
    fn key(owner: &BodyOwner) -> Option<String> {
        match owner {
            BodyOwner::TraitDefaults { owner, name } => Some(format!("{owner:?} {name}")),
            // A `virtual` method and its overrides, by name alone, as `#[no_heap]` reads them.
            BodyOwner::Method { name, .. } => Some(format!("virtual {name}")),
            _ => None,
        }
    }

    fn add(to: &mut Vec<Option<usize>>, inputs: impl IntoIterator<Item = Option<usize>>) {
        for i in inputs {
            if !to.contains(&i) {
                to.push(i);
            }
        }
        to.sort();
    }

    /// Read from what each body lets leave, `left`.
    fn of(
        hir: &Hir,
        table: &TypeTable,
        res: &Resolution,
        left: &HashMap<BodyOwner, (ModuleId, Vec<Option<usize>>)>,
    ) -> Dispatched {
        let mut out = Dispatched::default();
        if left.is_empty() {
            return out;
        }
        for (owner, (_, inputs)) in left {
            match owner {
                BodyOwner::ImplMethod { imp, name } => {
                    let Some(imp) = table.impls().get(*imp as usize) else { continue };
                    let trait_sym = imp.trait_ref.trait_sym;
                    if inputs.contains(&None) && res.symbol(trait_sym).module == res.prelude {
                        out.unseen.extend(imp.self_ty.named());
                    }
                    let method = BodyOwner::TraitDefaults { owner: trait_sym, name: name.clone() };
                    if let Some(key) = Dispatched::key(&method) {
                        let of = out.methods.entry(key).or_default();
                        Dispatched::add(of, inputs.iter().copied());
                    }
                }
                BodyOwner::Method { owner: on, name } => {
                    let default = res.symbol(*on).kind == dz_resolve::SymbolKind::Trait;
                    let method = match default {
                        true => BodyOwner::TraitDefaults { owner: *on, name: name.clone() },
                        false => owner.clone(),
                    };
                    let dispatched = default
                        || owner_sig(table, owner).is_some_and(|s| s.dispatch != Dispatch::Static);
                    if let (true, Some(key)) = (dispatched, Dispatched::key(&method)) {
                        let of = out.methods.entry(key).or_default();
                        Dispatched::add(of, inputs.iter().copied());
                    }
                }
                BodyOwner::Drop(sym) => {
                    out.unseen.insert(*sym);
                }
                BodyOwner::Closure { .. } => {
                    Dispatched::add(&mut out.values, inputs.iter().copied());
                }
                _ => {}
            }
        }
        for body in hir.bodies().flat_map(|(_, b)| b.with_closures()) {
            for e in &body.exprs {
                match &e.kind {
                    hir::ExprKind::FnItem { sym, .. } => {
                        if let Some((_, inputs)) = left.get(&BodyOwner::Fn(*sym)) {
                            Dispatched::add(&mut out.values, inputs.iter().copied());
                        }
                    }
                    // A method's value takes its `self` first.
                    hir::ExprKind::MethodItem { owner, name, .. } => {
                        let method = BodyOwner::Method { owner: *owner, name: name.clone() };
                        let of_trait =
                            BodyOwner::TraitDefaults { owner: *owner, name: name.clone() };
                        let own = left.get(&method).map(|(_, i)| i.as_slice()).unwrap_or_default();
                        let any = Dispatched::key(&of_trait).and_then(|k| out.methods.get(&k));
                        let any = any.map(Vec::as_slice).unwrap_or_default();
                        let shifted: Vec<_> =
                            own.iter().chain(any).map(|i| Some(i.map_or(0, |i| i + 1))).collect();
                        Dispatched::add(&mut out.values, shifted);
                    }
                    _ => {}
                }
            }
        }
        out
    }

    fn is_empty(&self) -> bool {
        self.methods.is_empty() && self.values.is_empty() && self.unseen.is_empty()
    }
}

impl Staying {
    /// Whether argument `arg` of a constructor call from a body in `module` becomes a field
    /// of the value constructed, and nothing else ([`Staying::ctor_kept`]): the call's
    /// result is in that argument's home, as if the constructor said `in arg@home`.
    pub(crate) fn ctor_keeps(
        &self,
        res: &Resolution,
        module: ModuleId,
        callee: &Callee,
        arg: usize,
    ) -> bool {
        if !matches!(callee, Callee::Ctor { .. }) {
            return false;
        }
        let Some((_, owner)) = callee_owner(res, callee) else { return false };
        self.ctor_kept
            .get(&owner)
            .is_some_and(|(m, params)| summarised_before(*m, module) && params.contains(&arg))
    }

    /// Whether what a call from a body in `module` hands `callee`'s input `input`, its `self`
    /// when `None`, may leave in the call for somewhere no clause names ([`Staying::left`]).
    pub(crate) fn leaves(
        &self,
        body: &Body,
        res: &Resolution,
        module: ModuleId,
        callee: &Callee,
        args: &[ExprId],
        input: Option<usize>,
    ) -> bool {
        let any = &self.dispatched;
        let Some((sym, owner)) = callee_owner(res, callee) else {
            return any.values.contains(&input);
        };
        // `std` calls the function it is handed on what it is lent, `xs.each(f)`.
        if res.symbol(sym).module == res.prelude && args.iter().any(|a| self.passes_on(body, *a)) {
            return true;
        }
        let dispatched = !any.methods.is_empty()
            && Dispatched::key(&owner)
                .and_then(|k| any.methods.get(&k))
                .is_some_and(|inputs| inputs.contains(&input));
        dispatched
            || self
                .left
                .get(&owner)
                .is_some_and(|(m, inputs)| summarised_before(*m, module) && inputs.contains(&input))
    }

    /// Whether argument `arg` is a function that lets something it is given leave: the one
    /// written there, or for a value from elsewhere, any the program makes a value of.
    fn passes_on(&self, body: &Body, arg: ExprId) -> bool {
        if !matches!(body.ty(arg).peeled_refs(), Ty::Fn { .. }) {
            return false;
        }
        let mut at = arg;
        while let hir::ExprKind::Move(e) | hir::ExprKind::Ref { place: e, .. } = body.expr(at).kind
        {
            at = e;
        }
        let owner = match &body.expr(at).kind {
            hir::ExprKind::FnItem { sym, .. } => BodyOwner::Fn(*sym),
            hir::ExprKind::Closure { index, .. } => {
                BodyOwner::Closure { parent: Box::new(body.owner.clone()), index: *index }
            }
            _ => return !self.dispatched.values.is_empty(),
        };
        self.left.contains_key(&owner)
    }

    /// Whether `body` has a value whose memory code it does not call may take
    /// ([`Dispatched::unseen`]).
    pub(crate) fn taken_unseen(&self, body: &Body, table: &TypeTable) -> bool {
        let unseen = &self.dispatched.unseen;
        if unseen.is_empty() {
            return false;
        }
        body.with_closures().into_iter().any(|b| {
            let mut types = b.locals.iter().map(|l| &l.ty).chain(b.exprs.iter().map(|e| &e.ty));
            types.any(|t| crate::rc_writes::holds_any(table, t.peeled_refs(), unseen))
        })
    }

    /// Whether argument `arg` of a method call from a body in `module` is stored into the
    /// receiver, and if so whether every call keeps it (T-0145). Relied on for a callee in
    /// `module` or one summarised before it ([`summarised_before`]), as [`Self::stays`] is:
    /// `std`'s containers, and the program's own modules (T-0142).
    pub(crate) fn stores(
        &self,
        res: &Resolution,
        module: ModuleId,
        callee: &Callee,
        arg: usize,
    ) -> Option<bool> {
        if !matches!(callee, Callee::Method { .. }) {
            return None;
        }
        let (_, owner) = callee_owner(res, callee)?;
        let (m, params) = self.stored.get(&owner)?;
        if !summarised_before(*m, module) {
            return None;
        }
        params.iter().find(|(i, _)| *i == arg).map(|(_, always)| *always)
    }

    /// Whether parameter `index` of `owner`, `self` not counted, is stored into `self`.
    pub fn param_stored(&self, owner: &BodyOwner, index: usize) -> bool {
        self.stored.get(owner).is_some_and(|(_, params)| params.iter().any(|(i, _)| *i == index))
    }

    /// Whether parameter `index` of `owner` is stored into `self` on every call, and never
    /// dropped instead.
    pub fn param_kept(&self, owner: &BodyOwner, index: usize) -> bool {
        self.stored.get(owner).is_some_and(|(_, params)| params.contains(&(index, true)))
    }

    /// Whether argument `arg` of the call to `callee` with `args`, from `body` in `module`,
    /// stays in the call. Relied on for a callee in `module`, `std` (T-0334) or another of
    /// the program's modules that `module` depends on (T-0142): every module summarised
    /// before it ([`summarised_before`]). A trait's method on a concrete receiver,
    /// `out += format!(…)`, is the implementation's that it runs ([`staying_owner`]).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn stays(
        &self,
        table: &TypeTable,
        res: &Resolution,
        body: &Body,
        module: ModuleId,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
    ) -> bool {
        let Some(owner) = staying_owner(table, res, body, callee, args, arg) else {
            return false;
        };
        self.params
            .get(&owner)
            .is_some_and(|(m, params)| summarised_before(*m, module) && params.contains(&arg))
    }

    /// Whether parameter `index` of `owner`, `self` not counted, stays in the call.
    pub fn param_stays(&self, owner: &BodyOwner, index: usize) -> bool {
        self.params.get(owner).is_some_and(|(_, params)| params.contains(&index))
    }

    /// The parameters of `body` that stay in the call, as its locals, in order: what the
    /// editor names on hover (T-0336). The summary counts parameters without `self`, and
    /// this maps them back as [`staying_params`] does, so the two cannot disagree.
    pub fn staying_locals(&self, table: &TypeTable, body: &Body) -> Vec<LocalId> {
        let Some((_, params)) = self.params.get(&body.owner) else { return Vec::new() };
        let written = owner_sig(table, &body.owner).map_or(0, |s| s.params.len());
        let offset = body.params.len().saturating_sub(written);
        params.iter().filter_map(|i| body.params.get(i + offset).copied()).collect()
    }
}

/// Whether a body in `caller` may rely on the summary of a function in `callee`
/// ([`Staying`]): its own module's, or one summarised before it. Modules are numbered in
/// dependency order (`dz_project`'s `order_in_layers`): the prelude's layer first, then
/// each of the program's modules after every module it depends on, and a cycle is an error
/// before anything is placed. So everything a body can call is in its module or a lower
/// one, which [`staying_params`] and [`crate::storing::storing_params`] summarise first, and
/// a module's placement never reads the summary of one that depends on it.
pub(crate) fn summarised_before(callee: ModuleId, caller: ModuleId) -> bool {
    callee <= caller
}

/// The body whose parameters [`Staying`] answers for a call: the callee's own, or, for a
/// trait's method called on a concrete receiver, the method of the one implementation that
/// applies to the receiver and takes argument `arg` as the type it is given (`String`'s
/// `AddAssign<String>`, not its `AddAssign<&str>`). None where that is not exactly one: a
/// generic receiver, or an implementation's parameter written with a type parameter.
fn staying_owner(
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    callee: &Callee,
    args: &[ExprId],
    arg: usize,
) -> Option<BodyOwner> {
    let (_, owner) = callee_owner(res, callee)?;
    let BodyOwner::TraitDefaults { owner: trait_sym, name } = owner else { return Some(owner) };
    let Callee::Method { recv, .. } = callee else { return None };
    let recv = body.ty(*recv).peeled_refs();
    let given = body.ty(*args.get(arg)?);
    let mut found = table.impls().iter().enumerate().filter(|(_, imp)| {
        imp.trait_ref.trait_sym == trait_sym
            && table.impl_applies(imp, recv).is_some()
            && imp
                .methods
                .get(&name)
                .and_then(|m| m.params.get(arg))
                .is_some_and(|p| p.ty == *given)
    });
    let (imp, _) = found.next()?;
    if found.next().is_some() {
        return None;
    }
    Some(BodyOwner::ImplMethod { imp: imp as u32, name })
}

/// What a summary is read under: an implementation's method is found through its trait's
/// ([`staying_owner`]).
fn summary_of(table: &TypeTable, owner: &BodyOwner) -> BodyOwner {
    match owner {
        BodyOwner::ImplMethod { imp, name } => match table.impls().get(*imp as usize) {
            Some(i) => {
                BodyOwner::TraitDefaults { owner: i.trait_ref.trait_sym, name: name.clone() }
            }
            None => owner.clone(),
        },
        _ => owner.clone(),
    }
}

/// The summaries what is read of `body` may depend on: of what it calls, and of the functions
/// it makes values of. In the order it has them, each once.
fn summaries_read(body: &Body, res: &Resolution) -> Vec<BodyOwner> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for b in body.with_closures() {
        for e in &b.exprs {
            let owner = match &e.kind {
                hir::ExprKind::Call { callee, .. } => callee_owner(res, callee).map(|(_, o)| o),
                hir::ExprKind::FnItem { sym, .. } => Some(BodyOwner::Fn(*sym)),
                hir::ExprKind::Closure { index, .. } => {
                    Some(BodyOwner::Closure { parent: Box::new(b.owner.clone()), index: *index })
                }
                _ => None,
            };
            out.extend(owner.filter(|o| seen.insert(o.clone())));
        }
    }
    out
}

/// When each summary last changed and each body was last read, so that a body is read again only
/// after one it reads changed.
struct Settling {
    reads: HashMap<BodyOwner, Vec<BodyOwner>>,
    clock: usize,
    changed: HashMap<BodyOwner, usize>,
}

impl Settling {
    /// Whether `owner` is to be read, now noted in `read` as done.
    fn due(&self, owner: &BodyOwner, read: &mut HashMap<BodyOwner, usize>) -> bool {
        let due = self.is_due(owner, read);
        if due {
            read.insert(owner.clone(), self.clock);
        }
        due
    }

    fn is_due(&self, owner: &BodyOwner, read: &HashMap<BodyOwner, usize>) -> bool {
        read.get(owner).is_none_or(|at| self.changed_since(owner, *at))
    }

    /// Whether a summary that `owner` reads changed after `at`.
    fn changed_since(&self, owner: &BodyOwner, at: usize) -> bool {
        let of = self.reads.get(owner).into_iter().flatten();
        of.filter_map(|o| self.changed.get(o)).any(|c| *c > at)
    }

    fn change(&mut self, table: &TypeTable, owner: &BodyOwner) {
        self.clock += 1;
        self.changed.insert(summary_of(table, owner), self.clock);
    }

    /// `bodies`, each after those it calls where nothing recurses, so one reading does.
    fn callees_first<'a>(&self, bodies: &[&'a Body]) -> Vec<&'a Body> {
        let index: HashMap<&BodyOwner, usize> =
            bodies.iter().enumerate().map(|(i, b)| (&b.owner, i)).collect();
        let mut met = vec![false; bodies.len()];
        let mut out = Vec::with_capacity(bodies.len());
        for first in 0..bodies.len() {
            let mut stack = vec![(first, 0)];
            while let Some((i, next)) = stack.pop() {
                if next == 0 && std::mem::replace(&mut met[i], true) {
                    continue;
                }
                let reads = self.reads.get(&bodies[i].owner).map_or(&[][..], Vec::as_slice);
                match reads.get(next) {
                    Some(o) => {
                        stack.push((i, next + 1));
                        stack.extend(index.get(o).filter(|c| !met[**c]).map(|c| (*c, 0)));
                    }
                    None => out.push(bodies[i]),
                }
            }
        }
        out
    }
}

/// Which by-value parameters stay in the call ([`Staying`]). Every parameter that keeps an
/// allocator is claimed, and a claim is withdrawn when the proposer sees the parameter leave
/// or the region check refuses it, the parameter checked as a region of the caller's that
/// the body may not return, store or pass on. Withdrawing one can withdraw others that hand
/// it on, so this repeats until nothing changes; claims only shrink, so it ends.
///
/// Module by module, in dependency order ([`summarised_before`]): a module's claims are
/// settled reading only its own and those of the modules settled before it, so each
/// module's summary is a function of its own bodies and its dependencies' summaries, as its
/// signatures are of its declarations and its dependencies' (T-0142). A call can hand a
/// parameter on only within its module or to one below, so this is the answer settling
/// every module at once would give, and a module whose bodies changed changes the
/// placements of those above it only through its summary.
///
/// With [`Proposer::Everything`] only the region check withdraws a claim, so it can be
/// tested alone.
fn staying_params(hir: &Hir, table: &TypeTable, res: &Resolution, proposer: Proposer) -> Staying {
    let mut bodies: HashMap<BodyOwner, &Body> = HashMap::new();
    let mut keepers: HashMap<ModuleId, Vec<&Body>> = HashMap::new();
    let mut reads: HashMap<BodyOwner, Vec<BodyOwner>> = HashMap::new();
    let mut by_module: std::collections::BTreeMap<ModuleId, Vec<(BodyOwner, Vec<usize>)>> =
        std::collections::BTreeMap::new();
    for (_, body) in hir.bodies() {
        let sig = match &body.owner {
            BodyOwner::Fn(sym) => match table.get(*sym) {
                Some(ItemSig::Fn(sig)) => sig,
                _ => continue,
            },
            BodyOwner::Method { owner, name }
                if res.symbol(*owner).kind != dz_resolve::SymbolKind::Trait =>
            {
                match table.methods_sig(*owner).and_then(|s| s.methods.get(name)) {
                    Some(sig) => sig,
                    None => continue,
                }
            }
            // An implementation's method, which a call on a concrete receiver reaches
            // ([`staying_owner`]).
            BodyOwner::ImplMethod { .. } => match owner_sig(table, &body.owner) {
                Some(sig) => sig,
                None => continue,
            },
            _ => continue,
        };
        if sig.dispatch != Dispatch::Static {
            continue;
        }
        let offset = usize::from(sig.takes_self.is_some());
        let params: Vec<usize> = (0..sig.params.len())
            .filter(|i| {
                body.params.get(i + offset).is_some_and(|l| {
                    let ty = &body.local(*l).ty;
                    !matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                        && keeps_allocator(table, res, ty)
                })
            })
            .collect();
        if !params.is_empty() {
            let module = owner_module(table, res, &body.owner);
            by_module.entry(module).or_default().push((body.owner.clone(), params));
            bodies.insert(body.owner.clone(), body);
        }
    }
    // Whether a parameter stays in the call does not depend on owner arenas.
    let no_arenas = crate::arenas::OwnerArenas::default();
    // The modules settled so far, and the claims of the one being settled.
    let mut known = Staying::default();
    // The program's own bodies a call by name runs, for what each may keep out of sight.
    for body in hir.bodies().flat_map(|(_, b)| b.with_closures()) {
        let called = matches!(
            body.owner,
            BodyOwner::Fn(_)
                | BodyOwner::Method { .. }
                | BodyOwner::Ctor { .. }
                | BodyOwner::ImplMethod { .. }
                | BodyOwner::Drop(_)
                | BodyOwner::Closure { .. }
        );
        let module = owner_module(table, res, &body.owner);
        if called && module != res.prelude {
            by_module.entry(module).or_default();
            keepers.entry(module).or_default().push(body);
            reads.insert(body.owner.clone(), summaries_read(body, res));
        }
    }
    for (owner, body) in &bodies {
        reads.entry(owner.clone()).or_insert_with(|| summaries_read(body, res));
    }
    let mut settling = Settling { reads, clock: 0, changed: HashMap::new() };
    for bodies in keepers.values_mut() {
        *bodies = settling.callees_first(bodies);
    }
    // A module's summaries read only those before it, but for what a call that names no one body
    // may keep, which is the whole program's: worked out from the round before, and again until
    // it says nothing new. Nearly always nothing leaves by one, and there is one round.
    loop {
        let (mut claims_read, mut left_read) = (HashMap::new(), HashMap::new());
        for (&module, claims) in &mut by_module {
            for (owner, params) in claims.iter() {
                known.params.insert(owner.clone(), (module, params.clone()));
            }
            loop {
                let mut withdrawn: Vec<usize> = Vec::new();
                for (at, (owner, params)) in claims.iter_mut().enumerate() {
                    if params.is_empty() || !settling.due(owner, &mut claims_read) {
                        continue;
                    }
                    let body = bodies[&*owner];
                    let offset =
                        body.params.len() - owner_sig(table, owner).map_or(0, |s| s.params.len());
                    let had = params.len();
                    if proposer == Proposer::Rules {
                        let cx = Cx::new(table, res, body, false, &known, &no_arenas);
                        params.retain(|i| {
                            matches!(cx.escape_of(body.params[i + offset], 0), Escape::Stays)
                        });
                    }
                    if !params.is_empty() {
                        let locals: Vec<LocalId> =
                            params.iter().map(|i| body.params[i + offset]).collect();
                        let refused =
                            analyse_regions(body, table, res, &[], &[], &[], &locals, &[], &known);
                        let mut kept = refused.iter().map(Option::is_none);
                        params.retain(|_| kept.next().unwrap_or(false));
                    }
                    if params.len() != had {
                        withdrawn.push(at);
                    }
                }
                // Every body of the round read the same claims; the next reads what it withdrew.
                for at in &withdrawn {
                    let (owner, params) = &claims[*at];
                    if params.is_empty() {
                        known.params.remove(owner);
                    } else {
                        known.params.insert(owner.clone(), (module, params.clone()));
                    }
                    settling.change(table, owner);
                }
                if !withdrawn.is_empty() {
                    continue;
                }
                // What each body may keep out of sight, read with the claims as they are: a claim
                // withdrawn lets more leave, and what leaves withdraws claims, so both only move
                // one way and this ends (T-0997).
                let mut more = false;
                let keepers = keepers.get(&module).map_or(&[][..], Vec::as_slice);
                // Each at once as things are now, which is what most are read as: one whose
                // callees change below, before its turn, is read again there.
                let at_once: Vec<&Body> = keepers
                    .iter()
                    .filter(|b| settling.is_due(&b.owner, &left_read))
                    .copied()
                    .collect();
                let started = settling.clock;
                let of_each = dz_span::share::on_each(
                    &at_once,
                    |b| b.exprs.len(),
                    |b| inputs_left(b, table, res, &known),
                );
                let mut found: HashMap<&BodyOwner, Vec<Option<usize>>> =
                    at_once.iter().map(|b| &b.owner).zip(of_each).collect();
                for body in keepers {
                    if !settling.due(&body.owner, &mut left_read) {
                        continue;
                    }
                    let left = match found.remove(&body.owner) {
                        Some(left) if !settling.changed_since(&body.owner, started) => left,
                        _ => inputs_left(body, table, res, &known),
                    };
                    let had = known.left.get(&body.owner).map_or(0, |(_, l)| l.len());
                    if left.len() > had {
                        known.left.insert(body.owner.clone(), (module, left));
                        settling.change(table, &body.owner);
                        more = true;
                    }
                }
                if !more {
                    break;
                }
            }
            claims.retain(|(_, params)| !params.is_empty());
        }
        let dispatched = Dispatched::of(hir, table, res, &known.left);
        if dispatched == known.dispatched {
            break;
        }
        known.dispatched = dispatched;
    }
    for (_, body) in hir.bodies() {
        if !matches!(body.owner, BodyOwner::Ctor { .. }) {
            continue;
        }
        let Some(sig) = owner_sig(table, &body.owner) else { continue };
        let offset = body.params.len().saturating_sub(sig.params.len());
        let kept: Vec<usize> = (0..sig.params.len())
            .filter(|i| {
                body.params.get(i + offset).is_some_and(|l| {
                    let ty = &body.local(*l).ty;
                    !matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                        && keeps_allocator(table, res, ty)
                        && moved_into_self_only(body, *l)
                })
            })
            .collect();
        if !kept.is_empty() {
            let module = owner_module(table, res, &body.owner);
            known.ctor_kept.insert(body.owner.clone(), (module, kept));
        }
    }
    known
}

/// The inputs of `body` whose memory it may keep somewhere its signature does not name, by their
/// position among its arguments, `None` its `self` ([`Staying::left`]).
fn inputs_left(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    known: &Staying,
) -> Vec<Option<usize>> {
    let written = owner_sig(table, &body.owner).map_or(0, |s| s.params.len());
    // A closure's captures come first. It may kill none of them (§7.8), so none leaves.
    let closure = matches!(body.owner, BodyOwner::Closure { .. });
    let offset = if closure { body.captures } else { body.params.len() - written };
    crate::ties::analyse_leaving(body, table, res, known)
        .into_iter()
        .filter_map(|(l, _)| body.params.iter().position(|p| *p == l))
        .filter(|i| !closure || *i >= offset)
        .map(|i| i.checked_sub(offset))
        .collect()
}

/// Whether a constructor's parameter `l` is used once, as the whole value of a plain
/// assignment to a field of `self` that is one of the body's own statements, so it is kept
/// on every call and handed nowhere else (T-0671). Under a branch or a loop, or read again,
/// it is not.
fn moved_into_self_only(body: &Body, l: LocalId) -> bool {
    let uses: Vec<ExprId> = (0..body.exprs.len() as u32)
        .map(ExprId)
        .filter(|e| matches!(body.expr(*e).kind, hir::ExprKind::Local(x) if x == l))
        .collect();
    let [only] = uses[..] else { return false };
    body.block(body.root).stmts.iter().any(|s| match body.stmt(*s).kind {
        hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. } => {
            let value = match body.expr(value).kind {
                hir::ExprKind::Move(inner) => inner,
                _ => value,
            };
            value == only && self_field(body, target)
        }
        _ => false,
    })
}

/// Whether a function returning `ty` takes a result placement, and a function type with
/// that result passes one: `ty` keeps an allocator, through its fields, `?` or `!`.
pub fn keeps_allocator(table: &TypeTable, res: &Resolution, ty: &Ty) -> bool {
    holds_allocator(table, Keeps::of(res), ty, &mut Vec::new())
}

/// What [`holds_allocator`] looks for: a pointer to an `Allocator`, or a `Box`, whose
/// allocator is in its allocation, the word before its value (D-0104).
#[derive(Clone, Copy)]
struct Keeps {
    allocator: Option<SymbolId>,
    boxed: Option<SymbolId>,
    /// `std`'s `Error`, which a fallible function's failure is.
    error: Option<SymbolId>,
}

impl Keeps {
    fn of(res: &Resolution) -> Self {
        Keeps {
            allocator: res.lookup(res.prelude, "Allocator"),
            boxed: res.lookup(res.prelude, "Box"),
            error: res.lookup(res.prelude, "Error"),
        }
    }
}

/// A function's signature by its body's owner, `self` not among its parameters.
pub fn owner_sig<'t>(table: &'t TypeTable, owner: &BodyOwner) -> Option<&'t dz_check::FnSig> {
    match owner {
        BodyOwner::Fn(sym) => match table.get(*sym)? {
            ItemSig::Fn(sig) => Some(sig),
            _ => None,
        },
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            table.methods_sig(*owner)?.methods.get(name)
        }
        BodyOwner::ImplMethod { imp, name } => table.impls().get(*imp as usize)?.methods.get(name),
        BodyOwner::Ctor { owner, index } => table.struct_sig(*owner)?.ctors.get(*index),
        _ => None,
    }
}

/// Whether a value of `ty` keeps an allocator, in a field or a field's field: what a
/// placement can be handed. `List`, `String`, `HashMap` and what holds them do; a
/// `Formatter` or a `File` needs a drop but allocates nothing. A type parameter is taken
/// not to: a function returning a bare `T` hands back a value that exists already (`pop`,
/// `get`, `take`), and whether it takes a placement must not depend on the instance, since
/// every instance is called the same way. `seen` stops a type that holds itself through a
/// pointer.
fn holds_allocator(table: &TypeTable, keeps: Keeps, ty: &Ty, seen: &mut Vec<Ty>) -> bool {
    match ty {
        Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
            matches!(&**inner, Ty::Named { sym, .. } if Some(*sym) == keeps.allocator)
        }
        Ty::Named { sym, .. } if Some(*sym) == keeps.boxed => true,
        Ty::Optional(inner) => holds_allocator(table, keeps, inner, seen),
        // Its failure is an `Error`, whose message keeps one (spec §9.2, T-0617).
        Ty::Fallible(inner) => keeps.error.is_some() || holds_allocator(table, keeps, inner, seen),
        Ty::Array { elem, .. } => holds_allocator(table, keeps, elem, seen),
        Ty::Tuple(parts) => parts.iter().any(|t| holds_allocator(table, keeps, t, seen)),
        Ty::Named { sym, args } => {
            if seen.contains(ty) {
                return false;
            }
            seen.push(ty.clone());
            let fields = match table.get(*sym) {
                Some(ItemSig::Struct(s)) => table.field_types(*sym, args, &s.fields),
                Some(ItemSig::Union { variants, .. }) => {
                    variants.iter().flat_map(|v| table.payload_types(*sym, args, v)).collect()
                }
                _ => Vec::new(),
            };
            fields.iter().any(|t| holds_allocator(table, keeps, t, seen))
        }
        _ => false,
    }
}

/// The parameter of `body` that defaults to `Allocators::Global`, by index, `self` not
/// counted.
fn allocator_param(res: &Resolution, body: &Body) -> Option<usize> {
    body.param_defaults.iter().position(|d| {
        d.is_some_and(|d| {
            matches!(
                &body.expr(d).kind,
                hir::ExprKind::AssocConst { owner, name }
                    if name == "Global" && res.symbol(*owner).name == "Allocators"
            )
        })
    })
}

/// One body's sites, in source order.
#[derive(Clone, Debug)]
pub struct BodyPlacement {
    pub file: FileId,
    pub sites: Vec<Site>,
    /// The sites the proposer placed and the region check sent to the heap.
    demoted: Vec<ExprId>,
    /// The locals whose drop is left to their region's release (T-0118).
    skipped: Vec<LocalId>,
    /// The locals of a generic body whose drop is left to their region's release in each
    /// instance whose type for them the region frees whole (T-0147).
    per_instance: Vec<LocalId>,
}

impl BodyPlacement {
    /// Every decision, as text, without the file's id, which moves when a file is added
    /// before it: what a build compares to tell whether this body's C could differ from
    /// the last build's (T-0198). Nor where a site is: the C reads a site by its call, and
    /// a body's lines reach the C through its module's sources and, for a generic one,
    /// through its module's interface. A generic body is every module's, so a line added
    /// above one would otherwise redo every module (T-0650).
    pub fn fingerprint(&self) -> String {
        let sites: Vec<String> = self
            .sites
            .iter()
            .map(|s| {
                let decision = match &s.decision {
                    Decision::Heap { why, at: _ } => format!("Heap {why:?}"),
                    d => format!("{d:?}"),
                };
                let Site { call, span: _, callee, arg, decision: _, drop_skipped, per_instance } =
                    s;
                format!("{call:?} {callee:?} {arg} {decision} {drop_skipped} {per_instance}")
            })
            .collect();
        format!("{sites:?}\n{:?}\n{:?}\n{:?}", self.demoted, self.skipped, self.per_instance)
    }

    /// This, for an instance whose `#for` loops are written out (spec §13.6): what was
    /// decided of a call or a local in a loop's block, decided of each copy of it.
    pub fn with_copies(&self, copies: &hir::unroll::Copies) -> BodyPlacement {
        let mut out = self.clone();
        for s in &self.sites {
            for call in copies.of_expr(s.call) {
                let mut s = Site { call, ..s.clone() };
                match &mut s.decision {
                    Decision::Region { block, .. } | Decision::Shared { block, .. } => {
                        *block = copies.block_beside(call, *block)
                    }
                    Decision::Home { container: e, .. } | Decision::Arena { owner: e, .. } => {
                        *e = copies.expr_beside(call, *e)
                    }
                    // A local declared in the loop is another in each copy, which the
                    // call alone does not say: the heap, as before T-0398.
                    Decision::Turn { block, name, .. } => {
                        if copies.block_beside(call, *block) != *block {
                            let why = format!("assigned to `{name}` on every pass of a loop");
                            s.decision = Decision::Heap { why, at: None };
                        }
                    }
                    Decision::Result { .. } | Decision::Heap { .. } => {}
                }
                out.sites.push(s);
            }
        }
        out.demoted.extend(self.demoted.iter().flat_map(|e| copies.of_expr(*e)));
        out.skipped.extend(self.skipped.iter().flat_map(|l| copies.of_local(*l)));
        out.per_instance.extend(self.per_instance.iter().flat_map(|l| copies.of_local(*l)));
        out
    }

    /// The blocks that declare a region, each once, in id order.
    pub fn region_blocks(&self) -> Vec<BlockId> {
        let mut blocks: Vec<BlockId> = self
            .sites
            .iter()
            .filter_map(|s| match s.decision {
                Decision::Region { block, .. } => Some(block),
                Decision::Result { .. }
                | Decision::Home { .. }
                | Decision::Arena { .. }
                | Decision::Shared { .. }
                | Decision::Turn { .. }
                | Decision::Heap { .. } => None,
            })
            .collect();
        blocks.sort_by_key(|b| b.0);
        blocks.dedup();
        blocks
    }

    /// The blocks that declare a shared region (T-0521), each once, in id order.
    pub fn shared_blocks(&self) -> Vec<BlockId> {
        let mut blocks: Vec<BlockId> = self
            .sites
            .iter()
            .filter_map(|s| match s.decision {
                Decision::Shared { block, .. } => Some(block),
                _ => None,
            })
            .collect();
        blocks.sort_by_key(|b| b.0);
        blocks.dedup();
        blocks
    }

    /// The locals with two regions used in turn (T-0398), each with the block that declares it
    /// and them, each once, in id order.
    pub fn turns(&self) -> Vec<(BlockId, LocalId)> {
        let mut locals: Vec<(BlockId, LocalId)> = self
            .sites
            .iter()
            .filter_map(|s| match s.decision {
                Decision::Turn { block, local, .. } => Some((block, local)),
                _ => None,
            })
            .collect();
        locals.sort_by_key(|(_, l)| l.0);
        locals.dedup();
        locals
    }

    /// For a call placed in a region: where its placement is passed in the callee's
    /// parameters (not counting `self`), and the region's block.
    pub fn region_for(&self, call: ExprId) -> Option<(usize, BlockId)> {
        match self.placed(call)? {
            (arg, Placed::Region(block)) => Some((arg, block)),
            (
                _,
                Placed::Result
                | Placed::Home(..)
                | Placed::Arena { .. }
                | Placed::Shared(_)
                | Placed::Turn(_),
            ) => None,
        }
    }

    /// For a call placed anywhere but the heap: where its placement is passed in the
    /// callee's parameters (not counting `self`; for a result function, the hidden one
    /// past the last it writes), and where the memory comes from.
    pub fn placed(&self, call: ExprId) -> Option<(usize, Placed)> {
        self.sites.iter().find(|s| s.call == call).and_then(|s| match s.decision {
            Decision::Region { block, .. } => Some((s.arg, Placed::Region(block))),
            Decision::Shared { block, .. } => Some((s.arg, Placed::Shared(block))),
            Decision::Result { .. } => Some((s.arg, Placed::Result)),
            Decision::Home { container, via, .. } => Some((s.arg, Placed::Home(container, via))),
            Decision::Arena { owner, field, .. } => Some((s.arg, Placed::Arena { owner, field })),
            Decision::Turn { local, .. } => Some((s.arg, Placed::Turn(local))),
            Decision::Heap { .. } => None,
        })
    }

    /// The calls the proposer placed and the region check refused.
    pub fn demoted(&self) -> &[ExprId] {
        &self.demoted
    }

    /// Whether `local`'s drop is skipped: everything it owns is in its block's region,
    /// which frees it all at once, and its drop would do nothing but free (T-0118).
    pub fn skips_drop(&self, local: LocalId) -> bool {
        self.skipped.contains(&local)
    }

    /// Whether `local`, in a generic body, has its drop skipped in an instance whose type
    /// for it the region frees whole: [`crate::release::instance_skips_drop`] says which.
    pub fn skips_drop_per_instance(&self, local: LocalId) -> bool {
        self.per_instance.contains(&local)
    }
}

/// One call that allocates, placed by the compiler.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Site {
    pub call: ExprId,
    pub span: Span,
    /// The callee as a reader names it: `List<Node>`, `String::from`.
    pub callee: String,
    /// Where the placement is passed in the callee's parameters, not counting `self`: for
    /// a result function, the hidden one past the last it writes.
    pub arg: usize,
    pub decision: Decision,
    /// The value is dropped by its region's release, not by its drop (T-0118).
    pub drop_skipped: bool,
    /// In a generic body, only in an instance whose drop of the value only frees (T-0147).
    pub per_instance: bool,
}

impl Site {
    /// What the editor's hint and `dz placements` print: the decision, and whether the drop
    /// of what it built is skipped, "region: `main`; drop skipped".
    pub fn label(&self) -> String {
        let label = self.decision.label();
        if self.per_instance {
            format!("{label}; drop skipped in an instance whose drop only frees")
        } else if self.drop_skipped {
            format!("{label}; drop skipped")
        } else {
            label
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Decision {
    /// In the region of `block`, released when it ends. `scope` says which, for a reader:
    /// "`update`", "each pass of a loop in `main`".
    Region { block: BlockId, scope: String },
    /// Returned, so built wherever the function's caller keeps its result: the body's
    /// hidden result placement. `function` names the function, for a reader.
    Result { function: String },
    /// In the home of a container this body was lent, read from the container at run time
    /// (D-0097, T-0200 stage 4): the value is handed to it by a call whose `sends` says so.
    /// `container` is the receiver, and `name` names it for a reader.
    Home { container: ExprId, via: Option<usize>, name: String },
    /// In the arena the value `owner` keeps for its field `field` (by index), reset when
    /// that field is cleared (T-0120): the value is stored into it. `name` names the owner
    /// and `field_name` the field, for a reader.
    Arena { owner: ExprId, field: usize, name: String, field_name: String },
    /// In the shared region of `block`, released when it ends: it would be in that block's
    /// region, but it is lent to another thread (spec §22.12), and a region is grown by its
    /// own thread only. Any thread may allocate in a shared region (T-0521, a prototype).
    Shared { block: BlockId, scope: String },
    /// In the one of two regions that `local`'s value is not in (T-0398): the value is assigned to
    /// the whole of `local` on a pass of a loop that `local` outlives, which drops the value
    /// before it and empties the region that was in. `block` declares `local` and both regions,
    /// and `name` names it for a reader.
    Turn { block: BlockId, local: LocalId, name: String },
    /// On the heap, and why; `at` is the use that decided it, where there is one.
    Heap { why: String, at: Option<Span> },
}

impl Decision {
    /// What the editor's hint and `dz placements` print: "region: `update`", "result:
    /// where `evens`' caller keeps it", "heap: stored in `self.items`". One spelling, so
    /// the two cannot disagree.
    pub fn label(&self) -> String {
        match self {
            Decision::Region { scope, .. } => format!("region: {scope}"),
            Decision::Result { function } => format!("result: where {function}'s caller keeps it"),
            Decision::Home { name, .. } => format!("home: where `{name}` lives"),
            Decision::Arena { name, field_name, .. } => {
                format!("arena: `{name}`'s for `{field_name}`, reset when it is cleared")
            }
            Decision::Turn { name, .. } => {
                format!("region: one of two used in turn by `{name}`")
            }
            Decision::Shared { scope, .. } => {
                format!("shared region: {scope}, lent to another thread")
            }
            Decision::Heap { why, .. } => format!("heap: {why}"),
        }
    }
}

/// Where a placed call's memory comes from, for codegen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placed {
    /// The region of this block.
    Region(BlockId),
    /// The shared region of this block (T-0521).
    Shared(BlockId),
    /// The body's own hidden result placement.
    Result,
    /// The allocator a container keeps, reached from this expression by [`home_path`]; with a
    /// field, the container that this field of the view struct refers to (T-1435).
    Home(ExprId, Option<usize>),
    /// The arena the value `owner` keeps for its field `field`, by index (T-0120).
    Arena { owner: ExprId, field: usize },
    /// The one of this local's two regions that its value is not in (T-0398).
    Turn(LocalId),
}

/// Which proposals the region check is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proposer {
    /// The proposer's rule: what [`place`] does.
    Rules,
    /// Every site in `std`'s placeable calls, in the region of the innermost block around
    /// it, so the region check alone decides. For testing the check: the fixed rules (`Rc`,
    /// the program's own functions, a formatting macro's body) still apply.
    Everything,
}

/// Decide every site in the program, body by body.
pub fn place(hir: &Hir, table: &TypeTable, res: &Resolution) -> Placements {
    place_with(hir, table, res, Proposer::Rules)
}

/// Which bodies a build places when it places only some (T-0291): the bodies of the modules
/// an edit reached and every generic body. What the others' placement decided is what the
/// last build recorded of them, which a build relies on only while nothing they read has
/// changed ([`crate::release::answers`]).
pub struct Partly<'a> {
    /// Whether `body` is placed.
    pub places: &'a dyn Fn(&Body) -> bool,
    /// For a function a call can build its result in, whose body is not placed: whether
    /// the last build found that it does, wholly ([`crate::release::skipped_drops`]).
    pub whole: &'a dyn Fn(&BodyOwner) -> bool,
}

/// [`place`] for the bodies `partly` picks, or every body.
pub fn place_partly(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    partly: Option<&Partly<'_>>,
) -> Placements {
    place_inner(hir, table, res, Proposer::Rules, partly)
}

/// [`place`], with the proposals made by `proposer`.
pub fn place_with(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    proposer: Proposer,
) -> Placements {
    place_inner(hir, table, res, proposer, None)
}

fn place_inner(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    proposer: Proposer,
    partly: Option<&Partly<'_>>,
) -> Placements {
    // None of the three reads another, and the first is most of what placing one module takes.
    let staying = || {
        let mut staying = staying_params(hir, table, res, proposer);
        staying.stored = crate::storing::storing_params(hir, table, res, &staying);
        staying
    };
    let others =
        || (result_functions(hir, table, res), crate::arenas::owner_arenas(hir, table, res));
    let (staying, (results, arenas)) = dz_span::share::both(staying, others);
    let mut out = Placements::default();
    let bodies: Vec<&Body> = (hir.bodies().map(|(_, body)| body))
        .filter(|body| partly.is_none_or(|p| (p.places)(body)))
        .collect();
    if let Some(p) = partly {
        let left_out = hir.bodies().map(|(_, body)| body).filter(|body| !(p.places)(body));
        out.left_out = left_out.map(|body| body.owner.clone()).collect();
    }
    let cx = Inputs { hir, table, res, results: &results, staying: &staying, arenas: &arenas };
    let placed =
        dz_span::share::on_each(&bodies, |b| b.exprs.len(), |b| place_body(&cx, b, proposer));
    for (body, placed) in bodies.into_iter().zip(placed) {
        if let Some(placed) = placed {
            out.bodies.insert(body.owner.clone(), placed);
        }
    }
    out.results = results;
    out.staying = staying;
    out.arenas = arenas;
    crate::release::skipped_drops(hir, table, res, &mut out, partly);
    out.inherit_defaults(table, res);
    out
}

impl Placements {
    /// The functions that build their result wholly where it is placed.
    pub fn whole(&self) -> &HashSet<BodyOwner> {
        &self.whole
    }

    /// What placing one body reads of the others that is worked out from every body, the
    /// placed or not, each build: the functions that take a placement, the parameters that
    /// stay in a call or are stored, and the fields that keep an arena. One line each,
    /// unsorted. See [`crate::release::shared_answers`].
    pub(crate) fn shared(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        out.extend(self.results.iter().map(|o| format!("result {o:?}")));
        out.extend(self.staying.params.iter().map(|(o, p)| format!("stays {o:?} {p:?}")));
        out.extend(self.staying.stored.iter().map(|(o, p)| format!("stored {o:?} {p:?}")));
        out.extend(self.arenas.entries());
        if !self.staying.dispatched.is_empty() {
            out.push(format!("leaves {:?}", self.staying.dispatched));
        }
        out.extend(self.staying.left.iter().map(|(o, p)| format!("left {o:?} {p:?}")));
        out
    }

    /// Give each trait default an implementation inherits the trait body's placement, under
    /// the implementation's owner (T-0340). `dz_mono` emits the inherited default as a copy
    /// of the trait's body owned by `ImplMethod`, with the same expression and local ids, its
    /// types substituted. The trait's body is placed once for every implementation, as a
    /// generic body is for every instance: a value of type `Self`, typed there as the trait,
    /// holds no allocator, so it is never placed, and the copy builds it as it did before.
    /// Only `body` reads these, so a site is listed once, in the trait.
    fn inherit_defaults(&mut self, table: &TypeTable, res: &Resolution) {
        for (idx, imp) in table.impls().iter().enumerate() {
            let t = imp.trait_ref.trait_sym;
            if res.symbol(t).kind != dz_resolve::SymbolKind::Trait {
                continue;
            }
            let Some(spec) = table.struct_sig(t) else { continue };
            for name in &spec.method_keys {
                if !spec.methods[name].has_body || imp.methods.contains_key(name) {
                    continue;
                }
                let from = BodyOwner::Method { owner: t, name: name.clone() };
                let to = BodyOwner::ImplMethod { imp: idx as u32, name: name.clone() };
                if self.bodies.contains_key(&from) && !self.bodies.contains_key(&to) {
                    self.inherited.insert(to, from);
                }
            }
        }
    }
}

/// Where a site is proposed to go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    /// The region of this block.
    Block(BlockId),
    /// The body's own result placement: the value is returned.
    Result,
    /// The home of the container `recv`, under the input `input` (D-0097), or of the one that the
    /// field `via` of the view struct `recv` refers to (T-1435).
    Home { recv: ExprId, input: LocalId, via: Option<usize> },
    /// The arena the local `container`, the receiver `recv` of the call that stores the
    /// value, keeps for its field `field` (T-0120).
    Arena { container: LocalId, recv: ExprId, field: usize },
    /// The one of this local's two regions that its value is not in (T-0398), both declared in
    /// the local's block.
    Turn(LocalId, BlockId),
}

/// What placing a body reads besides the body itself.
struct Inputs<'a> {
    hir: &'a Hir,
    table: &'a TypeTable,
    res: &'a Resolution,
    results: &'a HashSet<BodyOwner>,
    staying: &'a Staying,
    arenas: &'a crate::arenas::OwnerArenas,
}

/// The fields from a value of type `ty` to an allocator it keeps, `m_allocator` last: how
/// the home of a container is reached at run time (D-0097). Every `std` type that owns memory
/// keeps one, or holds a part that does; a program's own type, through a field holding one.
/// Through references, never through a pointer or an element.
pub fn home_path(table: &TypeTable, ty: &Ty) -> Option<Vec<String>> {
    home_paths(table, ty, 1).into_iter().next()
}

/// Up to `most` of the paths [`home_path`] chooses from, in field order. A type that keeps
/// an allocator itself has that one path. For a struct that does not, each of its parts may
/// say: a part assigned later may come from a home that lives longer than the container's,
/// never shorter (D-0097), so any part's allocator is safe for the container's home, and the
/// one that is not the heap is the nearer. `take` leaves a field's list on the heap, so a
/// container whose first list was taken read as the heap's, and `ecs_frames`' command buffer
/// built every frame's lists there while its placement said its region (T-0564).
pub fn home_paths(table: &TypeTable, ty: &Ty, most: usize) -> Vec<Vec<String>> {
    fn go(table: &TypeTable, ty: &Ty, depth: usize, most: usize, out: &mut Vec<Vec<String>>) {
        if depth > 6 || out.len() >= most {
            return;
        }
        let Ty::Named { sym, args } = ty.peeled_refs() else { return };
        let Some(s) = table.struct_sig(*sym) else { return };
        let types = table.field_types(*sym, args, &s.fields);
        for (f, fty) in s.fields.iter().zip(&types) {
            if f.name == "m_allocator" && matches!(fty, Ty::Ptr { .. }) {
                out.push(vec![f.name.clone()]);
                return;
            }
        }
        for (f, fty) in s.fields.iter().zip(&types) {
            if matches!(fty, Ty::Named { .. }) {
                let mut inner = Vec::new();
                go(table, fty, depth + 1, most - out.len(), &mut inner);
                for mut rest in inner {
                    rest.insert(0, f.name.clone());
                    out.push(rest);
                }
                if out.len() >= most {
                    return;
                }
            }
        }
    }
    let mut out = Vec::new();
    if most > 0 {
        go(table, ty, 0, most, &mut out);
    }
    out
}

/// Where a site is proposed to go, or why it keeps the heap and where that was decided.
type Proposal = Result<Target, (String, Option<Span>)>;

/// Where a lent container's elements may go once a callee may have built them into its home
/// (D-0097).
enum Left {
    /// Into locals: the container may be in the region of this block, which they die with.
    Into(BlockId),
    /// Somewhere a region of this body cannot follow, and why.
    Elsewhere((String, Option<Span>)),
}

/// What a site's callee is, as far as placement cares.
struct Callable {
    /// Where the placement is passed, not counting `self`: a result function's hidden
    /// parameter, past the last it writes, or an allocator parameter's index.
    arg: usize,
    /// Declared in `std`.
    std: bool,
    /// A result function: its body builds only its result in the placement it is given,
    /// which the check holds it to, so the call can be placed whoever wrote it.
    result: bool,
    /// `Rc`, which a `Weak` can outlive (spec §14.6).
    rc: bool,
    name: String,
}

fn place_body(inputs: &Inputs, body: &Body, proposer: Proposer) -> Option<BodyPlacement> {
    let Inputs { hir, table, res, results, staying, arenas } = *inputs;
    let mut found = Vec::new();
    let mut copies = Vec::new();
    for i in 0..body.exprs.len() {
        let e = ExprId(i as u32);
        if let Some(c) = callable(hir, table, res, results, body, e) {
            found.push((e, c));
        } else if let Some(c) = placed_literal(table, res, results, body, e) {
            found.push((e, c));
        } else if let Some(c) = placed_defaults(body, e) {
            found.push((e, c));
        } else if copied(table, res, body, e) {
            copies.push(e);
        }
    }
    if found.is_empty() && copies.is_empty() {
        return None;
    }
    let mut cx = Cx::new(table, res, body, results.contains(&body.owner), staying, arenas);
    // What this body lets another thread change, followed through references by the tie
    // walk: on the heap, since two threads may grow it at once (spec §22.12). Walked only for
    // a body that has a `parallel` block or calls a function that `lends`.
    if lends_anything(table, body) {
        let a = crate::ties::analyse_body(body, table, res);
        cx.lent_complete = a.incomplete.is_empty();
        for (l, fields, at) in a.lent_places {
            cx.lent.entry(l).or_default().push((fields, at));
        }
        // A local lent where the walk said only that, not where in it: all of it.
        for (l, at) in a.lent {
            cx.lent.entry(l).or_insert_with(|| vec![(Vec::new(), at)]);
        }
    }
    // A copy is a site when it is taken by value somewhere a placement can follow it
    // (T-0140): what it builds is its own, wherever the value it copies lives.
    for e in copies {
        if cx.copied_by_value(e) {
            let name = format!("a copy of `{}`", place_name(res, body, Some(table), e));
            found.push((e, Callable { arg: 0, std: true, result: true, rc: false, name }));
        }
    }
    if found.is_empty() {
        return None;
    }
    found.sort_by_key(|(e, _)| (body.expr(*e).span.start, e.0));

    // Step 1: what is proposed, and why the rest is not.
    let mut decided: Vec<(ExprId, Callable, Proposal)> = Vec::new();
    // The sites whose value is lent and would be in a block's region: in its shared region.
    let mut shared: HashSet<ExprId> = HashSet::new();
    for (e, c) in found {
        cx.proposing.set(true);
        cx.lent_seen.set(None);
        let mut decision = cx.propose(e, &c, proposer);
        cx.proposing.set(false);
        if let Some(at) = cx.lent_seen.get() {
            match decision {
                Ok(Target::Block(_)) => {
                    shared.insert(e);
                }
                Ok(_) => decision = Err(("lent to another thread".to_owned(), Some(at))),
                Err(_) => {}
            }
        }
        decided.push((e, c, decision));
    }

    // Step 2: the region check, over every proposal at once. A result placement outlives
    // the body: it is checked as a region of the body's outermost block that its end
    // does not release, and that a `return` may take.
    let proposals: Vec<(ExprId, BlockId, bool)> = decided
        .iter()
        .filter_map(|(e, _, d)| match d {
            Ok(Target::Block(b)) => Some((*e, *b, false)),
            Ok(Target::Result) => Some((*e, body.root, true)),
            Ok(Target::Home { .. } | Target::Arena { .. } | Target::Turn(..)) | Err(_) => None,
        })
        .collect();
    // A home is the caller's, outside every region of the body: the check is told which
    // input each is under, and lets the value go only into that input (D-0097).
    let homes: Vec<(ExprId, LocalId)> = decided
        .iter()
        .filter_map(|(e, _, d)| match d {
            Ok(Target::Home { input, .. }) => Some((*e, *input)),
            _ => None,
        })
        .collect();
    // An owner arena is its container's owner's: the check lets the value go only into
    // that container (T-0120).
    let in_arenas: Vec<(ExprId, LocalId)> = decided
        .iter()
        .filter_map(|(e, _, d)| match d {
            Ok(Target::Arena { container, .. }) => Some((*e, *container)),
            _ => None,
        })
        .collect();
    // One of two regions used in turn is emptied as its local is assigned: the check lets
    // nothing but the local hold the value by then (T-0398).
    let in_turn: Vec<(ExprId, LocalId, BlockId)> = decided
        .iter()
        .filter_map(|(e, _, d)| match d {
            Ok(Target::Turn(local, block)) => Some((*e, *local, *block)),
            _ => None,
        })
        .collect();
    let none = proposals.is_empty() && homes.is_empty() && in_arenas.is_empty();
    let refusals = if none && in_turn.is_empty() {
        Vec::new()
    } else {
        analyse_regions(body, table, res, &proposals, &homes, &in_arenas, &[], &in_turn, staying)
    };
    let refused: HashMap<ExprId, RegionRefusal> = proposals
        .iter()
        .map(|(e, _, _)| *e)
        .chain(homes.iter().map(|(e, _)| *e))
        .chain(in_arenas.iter().map(|(e, _)| *e))
        .chain(in_turn.iter().map(|(e, _, _)| *e))
        .zip(refusals)
        .filter_map(|(e, r)| r.map(|r| (e, r)))
        .collect();

    let mut sites = Vec::new();
    let mut demoted = Vec::new();
    for (e, c, d) in decided {
        let decision = match d {
            Ok(target) => match refused.get(&e) {
                Some(r) => {
                    demoted.push(e);
                    Decision::Heap { why: cx.refusal(&r.why), at: Some(r.at) }
                }
                None => match target {
                    Target::Block(block) if shared.contains(&e) => {
                        Decision::Shared { block, scope: cx.scope(block) }
                    }
                    Target::Block(block) => Decision::Region { block, scope: cx.scope(block) },
                    Target::Result => Decision::Result { function: cx.function() },
                    Target::Turn(local, block) => {
                        Decision::Turn { block, local, name: body.local(local).name.clone() }
                    }
                    Target::Home { recv, via, .. } => {
                        Decision::Home { container: recv, via, name: cx.container_name(recv, via) }
                    }
                    Target::Arena { recv, field, .. } => Decision::Arena {
                        owner: recv,
                        field,
                        name: place_name(res, body, Some(table), recv),
                        field_name: cx.field_name(recv, field),
                    },
                },
            },
            Err((why, at)) => Decision::Heap { why, at },
        };
        let span = body.expr(e).span;
        sites.push(Site {
            call: e,
            span,
            callee: c.name,
            arg: c.arg,
            decision,
            drop_skipped: false,
            per_instance: false,
        });
    }
    Some(BodyPlacement {
        file: body.file,
        sites,
        demoted,
        skipped: Vec::new(),
        per_instance: Vec::new(),
    })
}

/// Whether `body` may lend memory to another thread: it has a `parallel` block, or calls a
/// function whose signature or function type `lends` (spec §22.12).
fn lends_anything(table: &TypeTable, body: &Body) -> bool {
    if body.stmts.iter().any(|s| {
        matches!(s.kind, hir::StmtKind::Parallel { .. } | hir::StmtKind::For { parallel: true, .. })
    }) {
        return true;
    }
    body.exprs.iter().any(|e| {
        let hir::ExprKind::Call { callee, .. } = &e.kind else { return false };
        match callee {
            Callee::Value(v) => matches!(
                body.ty(*v).peeled(),
                Ty::Fn { kills: dz_hir::ty::FnKills::Known { lends, .. }, .. } if !lends.is_empty()
            ),
            Callee::Fn { sym, .. } => {
                matches!(table.get(*sym), Some(ItemSig::Fn(sig)) if !sig.lends.is_empty())
            }
            // Any overload of the name, which is all a call needs to be walked.
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. } => table.methods_sig(*owner).is_some_and(|s| {
                let base = name.split('#').next().unwrap_or(name);
                s.methods.iter().any(|(k, m)| {
                    (k == name || k.split('#').next() == Some(base)) && !m.lends.is_empty()
                })
            }),
            _ => false,
        }
    })
}

/// `e`, when it is a site: a call to a result function, `std`'s `Rc(…)`, or a call whose
/// callee has a parameter defaulting to `Allocators::Global` that the call leaves out.
/// A struct literal that leaves out a field whose default takes its struct's placement
/// (T-0398), `Storage<T>{}`: a site, as a constructor's call is, whose placement those
/// defaults are built in.
fn placed_literal(
    table: &TypeTable,
    res: &Resolution,
    results: &HashSet<BodyOwner>,
    body: &Body,
    e: ExprId,
) -> Option<Callable> {
    let hir::ExprKind::StructLit { fields, .. } = &body.expr(e).kind else { return None };
    let Ty::Named { sym, .. } = body.ty(e).peeled() else { return None };
    let sig = table.struct_sig(*sym)?;
    let placed = fields.iter().enumerate().any(|(i, given)| {
        given.is_none()
            && sig.fields.get(i).is_some_and(|f| {
                let owner = f.declared_in.unwrap_or(*sym);
                results.contains(&BodyOwner::FieldDefault { owner, index: i })
            })
    });
    placed.then(|| Callable {
        arg: 0,
        std: true,
        result: true,
        rc: false,
        name: format!("{}{{…}}", res.symbol(*sym).name),
    })
}

/// `let x: T` for a type parameter `T` (T-0566): a site in every instance, placed as a
/// literal at its defaults is. An instance whose type keeps no allocator builds it as it
/// would anywhere, and the placement goes unused; one that keeps one builds it there, so
/// `take`'s emptied value is in the home of what it empties, not on the heap. A `view T` is
/// placed as a reference is, and has nothing to build.
fn placed_defaults(body: &Body, e: ExprId) -> Option<Callable> {
    let node = body.expr(e);
    let hir::ExprKind::Defaults = node.kind else { return None };
    let Ty::Param(p) = node.ty.peeled() else { return None };
    (!p.view).then(|| Callable {
        arg: 0,
        std: true,
        result: true,
        rc: false,
        name: format!("{}{{…}}", p.name),
    })
}

fn callable(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    results: &HashSet<BodyOwner>,
    body: &Body,
    e: ExprId,
) -> Option<Callable> {
    let node = body.expr(e);
    let hir::ExprKind::Call { callee, args } = &node.kind else { return None };
    let name = callee_name(res, body, callee, &node.ty);
    // A function value passes a placement when its type's result keeps an allocator: what
    // it calls is out of sight, but whatever it is takes one, adapted if need be.
    if let Callee::Value(v) = callee {
        let Ty::Fn { params, ret, .. } = body.ty(*v).peeled() else { return None };
        if !keeps_allocator(table, res, ret) {
            return None;
        }
        return Some(Callable { arg: params.len(), std: false, result: true, rc: false, name });
    }
    let (sym, owner) = callee_owner(res, callee)?;
    let s = res.symbol(sym);
    let std = s.module == res.prelude;
    if results.contains(&owner) {
        let arg = owner_sig(table, &owner).map(|sig| sig.params.len())?;
        return Some(Callable { arg, std, result: true, rc: false, name });
    }
    // `Rc(…)` takes no placement, since its value is always the heap's, but it allocates,
    // so it is shown as a site that keeps the heap.
    if std && s.name == "Rc" && matches!(callee, Callee::Ctor { .. }) {
        let arg = owner_sig(table, &owner).map(|sig| sig.params.len())?;
        return Some(Callable { arg, std, result: false, rc: true, name });
    }
    let callee_body = hir.find(&owner)?;
    let arg = allocator_param(res, callee_body)?;
    let left_out = match args.get(arg) {
        None => true,
        Some(a) => matches!(body.expr(*a).kind, hir::ExprKind::DefaultArg(_)),
    };
    if !left_out {
        return None;
    }
    Some(Callable { arg, std, result: false, rc: false, name })
}

/// Whether `e` reads a place by value without moving it, and the copy that makes can be
/// built in a placement ([`placed_copy`]).
fn copied(table: &TypeTable, res: &Resolution, body: &Body, e: ExprId) -> bool {
    matches!(
        body.expr(e).kind,
        hir::ExprKind::Local(_)
            | hir::ExprKind::Field { .. }
            | hir::ExprKind::TupleIndex { .. }
            | hir::ExprKind::Index { .. }
            | hir::ExprKind::Deref(_)
    ) && placed_copy(table, res, body.ty(e))
}

/// A callee as a reader names it.
fn callee_name(res: &Resolution, body: &Body, callee: &Callee, ty: &Ty) -> String {
    match callee {
        Callee::Fn { sym, .. } => res.symbol(*sym).name.clone(),
        Callee::Ctor { .. } => dz_check::type_name(res, ty),
        Callee::Assoc { owner, type_args, name, .. } => {
            let owner = Ty::Named { sym: *owner, args: type_args.clone() };
            format!("{}::{name}", dz_check::type_name(res, &owner))
        }
        Callee::TraitFn { self_ty, name, .. } => {
            format!("{}::{name}", dz_check::type_name(res, self_ty))
        }
        Callee::Method { recv, name, .. } | Callee::BaseMethod { recv, name, .. } => {
            format!("{}.{name}", place_name(res, body, None, *recv))
        }
        Callee::Value(_) => "a function value".to_owned(),
    }
}

/// A place as the program writes it: `self.items`, `names[…]`.
fn place_name(res: &Resolution, body: &Body, table: Option<&TypeTable>, e: ExprId) -> String {
    match &body.expr(e).kind {
        hir::ExprKind::Local(l) => body.local(*l).name.clone(),
        hir::ExprKind::Field { base, index } => {
            let field = table.and_then(|t| match body.ty(*base).peeled_refs() {
                Ty::Named { sym, .. } => {
                    t.struct_sig(*sym).and_then(|s| s.fields.get(*index)).map(|f| f.name.clone())
                }
                _ => None,
            });
            let field = field.unwrap_or_else(|| index.to_string());
            format!("{}.{field}", place_name(res, body, table, *base))
        }
        hir::ExprKind::TupleIndex { base, index } => {
            format!("{}.{index}", place_name(res, body, table, *base))
        }
        hir::ExprKind::Index { base, .. } => format!("{}[…]", place_name(res, body, table, *base)),
        hir::ExprKind::Deref(inner) => place_name(res, body, table, *inner),
        hir::ExprKind::Static(sym) => res.symbol(*sym).name.clone(),
        // `xs[i]` on a container is a call to its `Index` or `IndexMut` (spec §11).
        hir::ExprKind::Call { callee: Callee::Method { recv, name, .. }, .. }
            if name == "index" || name == "index_mut" =>
        {
            format!("{}[…]", place_name(res, body, table, *recv))
        }
        hir::ExprKind::Call { callee: Callee::Method { recv, name, .. }, .. } => {
            format!("{}.{name}()", place_name(res, body, table, *recv))
        }
        _ => "…".to_owned(),
    }
}

/// How a block is entered, for naming its region.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Root,
    Loop,
    If,
    Case,
    Or,
    Plain,
    /// A formatting macro's body, which C++ gets as a lambda: no region is declared there.
    Lambda,
}

/// What is around a node.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Up {
    Expr(ExprId),
    Stmt(StmtId),
    /// A constructor's `: Base(…)`, whose value becomes the fields it inherits.
    BaseInit,
}

/// One of a body's ids, which number its expressions, statements and blocks from zero.
trait BodyId: Copy {
    fn index(self) -> usize;
}

impl BodyId for ExprId {
    fn index(self) -> usize {
        self.0 as usize
    }
}

impl BodyId for StmtId {
    fn index(self) -> usize {
        self.0 as usize
    }
}

impl BodyId for BlockId {
    fn index(self) -> usize {
        self.0 as usize
    }
}

/// A map from a body's ids, kept as a list the id indexes: [`Cx::new`] records something
/// of nearly every node, and the proposer looks them up for every site: hashing each id
/// was two thirds of what making them cost (T-0291).
struct ById<K, V> {
    at: Vec<Option<V>>,
    id: std::marker::PhantomData<K>,
}

impl<K, V> Default for ById<K, V> {
    fn default() -> Self {
        ById { at: Vec::new(), id: std::marker::PhantomData }
    }
}

impl<K: BodyId, V> ById<K, V> {
    fn get(&self, k: &K) -> Option<&V> {
        self.at.get(k.index())?.as_ref()
    }

    fn insert(&mut self, k: K, v: V) {
        let i = k.index();
        if i >= self.at.len() {
            self.at.resize_with(i + 1, || None);
        }
        self.at[i] = Some(v);
    }
}

struct Cx<'a> {
    table: &'a TypeTable,
    res: &'a Resolution,
    body: &'a Body,
    up: ById<ExprId, Up>,
    expr_block: ById<ExprId, BlockId>,
    stmt_block: ById<StmtId, BlockId>,
    /// Each block's kind, the block around it, and the expression it is part of.
    blocks: ById<BlockId, (Kind, Option<BlockId>, Option<ExprId>)>,
    /// The body is a result function's: what it returns can be built where its caller
    /// keeps it.
    returns_result: bool,
    staying: &'a Staying,
    /// The body's module: [`Staying`] answers for a callee in it or in one it depends on.
    module: ModuleId,
    /// The fields whose owner keeps an arena for them (T-0120).
    arenas: &'a crate::arenas::OwnerArenas,
    /// The locals this body lets another thread change, each with the places under it that
    /// thread may grow, by the fields that lead there (empty for the whole local), and where
    /// (spec §22.12, T-0529): empty unless [`place_body`] walked the body's ties for them.
    lent: HashMap<LocalId, Vec<(Vec<String>, Span)>>,
    /// The struct literals the site being followed went up through, each as the field it is
    /// in, the value and the literal, innermost first: so a `let` of the outermost literal
    /// knows where under its local the site is (T-0529).
    fields_up: RefCell<Vec<(String, ExprId, ExprId)>>,
    /// Where under the local being followed the site is, by fields, set by the `let` that
    /// binds it for [`Self::escape_of_all`] to take: `None` where that is not known.
    site_under: RefCell<Option<Vec<String>>>,
    /// For each local being followed, innermost last, where under it the site is, as
    /// [`Self::site_under`] said: so a use of it in a `parallel` call knows (T-0529).
    following: RefCell<Vec<Option<Vec<String>>>>,
    /// Whether the tie walk that filled [`Self::lent`] followed the whole body, so that a
    /// place it does not name lent is not lent.
    lent_complete: bool,
    /// Whether a site is being proposed, and whether its value was found lent to another
    /// thread on the way, and where: a lent value goes where it would otherwise if that is a
    /// block's region, but into that block's shared region, which any thread may grow
    /// (spec §22.12, D-0161). Elsewhere it is the heap, as it was for every lent value.
    proposing: std::cell::Cell<bool>,
    lent_seen: std::cell::Cell<Option<Span>>,
    /// The bodies of `parallel for` loops, each pass of which runs on a thread of its own
    /// (spec §22.3), with the loop's span.
    passes: HashMap<BlockId, Span>,
    /// The expressions that read each local, `ExprKind::Local`, in id order: what the
    /// proposer's questions about a local walk, asked of every site, found once (T-0291).
    uses: HashMap<LocalId, Vec<ExprId>>,
    /// What [`crate::storing::keeps`] reads of the body, made when it is first asked about a
    /// container and kept for the others.
    walk: std::cell::OnceCell<crate::storing::Walk<'a>>,
}

/// What the uses of a local do with it.
enum Escape {
    /// It stays where it is: borrowed, copied, assigned to.
    Stays,
    /// It is returned, and stays otherwise.
    Returned,
    /// It is stored into the container in local `container`, by a method that stores the
    /// argument (T-0145), and stays otherwise. `direct` when it is the argument itself or a
    /// part of it, never held by a `let` on the way; `kept` when the method keeps it on
    /// every call. `call` is the call that stores it, as its argument `arg`.
    Into { container: LocalId, direct: bool, kept: bool, call: ExprId, arg: usize },
    /// It is handed, by a call whose `sends` says so, to the container `recv`, which is
    /// under the input `input`: a container this body was lent (D-0097). `direct` as for
    /// [`Escape::Into`]. `via` is the field of `recv` that refers to the container, where `recv`
    /// is a view struct ([`Cx::home_viewed`]).
    IntoHome { recv: ExprId, input: LocalId, via: Option<usize>, direct: bool },
    /// It is assigned to the whole of a local the body declares, which stays (T-0146): it
    /// lives where that local does.
    Held(LocalId),
    /// It is moved out as the value of a block nothing keeps, `f({ …; list })`: it lives in the
    /// region of the block that value is made in, as any temporary does (T-1574).
    Temporary(BlockId),
    /// It leaves, and why and where.
    Leaves((String, Option<Span>)),
}

/// Where a value goes that is both `a` and `b`: a failed call's value and the error its
/// `or` binds, built together (T-0617). Whichever stays where it is lets the other decide;
/// two that go somewhere must go to the same place, or the value keeps the heap.
fn both(a: Escape, b: Escape, at: Option<Span>) -> Escape {
    match (a, b) {
        (Escape::Leaves(why), _) | (_, Escape::Leaves(why)) => Escape::Leaves(why),
        (Escape::Stays, other) | (other, Escape::Stays) => other,
        (Escape::Returned, Escape::Returned) => Escape::Returned,
        (Escape::Held(x), Escape::Held(y)) if x == y => Escape::Held(x),
        (Escape::Temporary(x), Escape::Temporary(y)) if x == y => Escape::Temporary(x),
        _ => Escape::Leaves(("its value and its error go to different places".to_owned(), at)),
    }
}

impl<'a> Cx<'a> {
    fn new(
        table: &'a TypeTable,
        res: &'a Resolution,
        body: &'a Body,
        returns_result: bool,
        staying: &'a Staying,
        arenas: &'a crate::arenas::OwnerArenas,
    ) -> Self {
        let mut cx = Cx {
            table,
            res,
            body,
            returns_result,
            staying,
            arenas,
            module: owner_module(table, res, &body.owner),
            up: ById::default(),
            expr_block: ById::default(),
            stmt_block: ById::default(),
            blocks: ById::default(),
            lent: HashMap::new(),
            fields_up: RefCell::new(Vec::new()),
            site_under: RefCell::new(None),
            following: RefCell::new(Vec::new()),
            lent_complete: false,
            proposing: std::cell::Cell::new(false),
            lent_seen: std::cell::Cell::new(None),
            passes: HashMap::new(),
            uses: HashMap::new(),
            walk: std::cell::OnceCell::new(),
        };
        for (i, e) in body.exprs.iter().enumerate() {
            if let hir::ExprKind::Local(l) = e.kind {
                cx.uses.entry(l).or_default().push(ExprId(i as u32));
            }
        }
        for root in body.roots() {
            match root {
                hir::BodyRoot::Root(b) => cx.walk_block(b, Kind::Root, None, None),
                // Run before the block's region is opened, so what it makes goes where the
                // value being built does or to the heap ([`Self::propose`]).
                hir::BodyRoot::BaseInit(e) => cx.walk_expr(e, Up::BaseInit, body.root),
                // Emitted as a function of its own, which is told no place to build in: what
                // it makes keeps the heap, as what the walk has no entry for does.
                hir::BodyRoot::ParamDefault(..) => {}
                // Bodies of their own.
                hir::BodyRoot::Closure(_) | hir::BodyRoot::Lifted(_) => {}
            }
        }
        cx
    }

    // --- the proposer -----------------------------------------------------------------

    /// The name of field `index` of the struct `owner` is.
    fn field_name(&self, owner: ExprId, index: usize) -> String {
        let Ty::Named { sym, .. } = self.body.ty(owner).peeled_refs() else { return String::new() };
        self.table
            .struct_sig(*sym)
            .and_then(|s| s.fields.get(index))
            .map(|f| f.name.clone())
            .unwrap_or_default()
    }

    /// The block whose `let` declares `local`.
    fn declared_in(&self, local: LocalId) -> Option<BlockId> {
        (0..self.body.stmts.len() as u32).map(StmtId).find_map(|s| match self.body.stmt(s).kind {
            hir::StmtKind::Let { local: Some(l), .. } if l == local => {
                self.stmt_block.get(&s).copied()
            }
            _ => None,
        })
    }

    /// Whether a loop lies between block `inner` and block `outer` around it, `inner`
    /// counted and `outer` not; `None` when `outer` is not around `inner`.
    fn loop_between(&self, mut inner: BlockId, outer: BlockId) -> Option<bool> {
        let mut looped = false;
        loop {
            if inner == outer {
                return Some(looped);
            }
            let (kind, parent, _) = self.blocks.get(&inner)?;
            looped |= *kind == Kind::Loop;
            inner = (*parent)?;
        }
    }

    /// The local a method's receiver is a by-value field path of, when the body declares
    /// it with a `let`: `names` in `names.push(…)` and `store.names.push(…)`.
    fn receiver_local(&self, recv: ExprId) -> Option<LocalId> {
        match self.body.expr(recv).kind {
            hir::ExprKind::Local(l) => {
                let local = self.body.local(l);
                let by_value =
                    !matches!(local.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
                (by_value && self.declared_in(l).is_some()).then_some(l)
            }
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                if matches!(self.body.ty(base), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                {
                    return None;
                }
                self.receiver_local(base)
            }
            _ => None,
        }
    }

    /// The local `e` is a reference to, when `e` is a local reference the body declares as
    /// `let s = &mut bag` (or `&bag`, or as a trait object): a call through `s` is a call on
    /// `bag` (T-0202).
    fn reference_to(&self, e: ExprId) -> Option<LocalId> {
        let hir::ExprKind::Local(s) = self.body.expr(e).kind else { return None };
        if self.body.params.contains(&s) || !matches!(self.body.local(s).ty, Ty::Ref { .. }) {
            return None;
        }
        self.body.stmts.iter().find_map(|stmt| match stmt.kind {
            hir::StmtKind::Let { local: Some(l), init: Some(init) } if l == s => {
                match self.body.expr(init).kind {
                    hir::ExprKind::Ref { place, .. } => self.receiver_local(place),
                    _ => None,
                }
            }
            _ => None,
        })
    }

    /// Where the `Error` of `e` goes, when `e` is a fallible call whose value owns no
    /// memory, so the error is all it builds (spec §9.2, T-0617): where `{ e -> … }`'s
    /// binding goes, or nowhere, a temporary the clause drops. With `or return`, to the
    /// caller, in a loop too: it is built only as the body leaves
    /// ([`error_returned_at_once`]).
    fn error_fate(&self, e: ExprId) -> Option<(Escape, Option<(LocalId, BlockId)>)> {
        let Ty::Fallible(inner) = self.body.ty(e) else { return None };
        if !builds_only_error(self.table, self.res, inner) {
            return None;
        }
        let Some(Up::Expr(p)) = self.up.get(&e) else { return None };
        let hir::ExprKind::Or { operand, clause } = &self.body.expr(*p).kind else {
            return None;
        };
        if *operand != e {
            return None;
        }
        if let hir::OrClause::Value(v) = clause {
            if matches!(self.body.expr(*v).kind, hir::ExprKind::Return(None)) {
                return Some((Escape::Returned, None));
            }
        }
        Some(match clause {
            hir::OrClause::Block { binding: Some(b), body } => {
                (self.escape_of(*b, 1), Some((*b, *body)))
            }
            _ => (Escape::Stays, None),
        })
    }

    /// The outermost value holding `e`'s, through what moves it whole into another: a
    /// `move`, an `or` (its operand or its fallback), a struct or union literal, a tuple, an
    /// array, and the value a `Box` is made of.
    fn holder(&self, mut e: ExprId) -> ExprId {
        while let Some(Up::Expr(p)) = self.up.get(&e) {
            if self.holds(*p, e) {
                e = *p;
            } else {
                break;
            }
        }
        e
    }

    /// Whether `s` is the last statement of a block whose value is used.
    fn is_tail_value(&self, s: StmtId) -> bool {
        let Some(b) = self.stmt_block.get(&s) else { return false };
        if self.body.block(*b).stmts.last() != Some(&s) {
            return false;
        }
        match self.blocks.get(b) {
            Some((_, _, Some(by))) => {
                !matches!(self.body.ty(*by), Ty::Void | Ty::Never | Ty::Error)
            }
            _ => false,
        }
    }

    // --- words --------------------------------------------------------------------------

    /// [`Self::call_name`] as a reason says it: a name in backticks, but a call through a
    /// function value in words, "passed to a function value", which names nothing to quote.
    fn call_quoted(&self, call: ExprId) -> String {
        match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee: Callee::Value(_), .. } => "a function value".to_owned(),
            _ => format!("`{}`", self.call_name(call)),
        }
    }

    fn call_name(&self, call: ExprId) -> String {
        match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee, .. } => match callee {
                Callee::Method { recv, name, .. } | Callee::BaseMethod { recv, name, .. } => {
                    format!("{}.{name}", place_name(self.res, self.body, Some(self.table), *recv))
                }
                _ => callee_name(self.res, self.body, callee, self.body.ty(call)),
            },
            hir::ExprKind::Builtin { name, .. } | hir::ExprKind::Intrinsic { name, .. } => {
                name.clone()
            }
            _ => "…".to_owned(),
        }
    }

    /// The function the body is, as `region: ` names it.
    fn function(&self) -> String {
        let sym = |s: &SymbolId| self.res.symbol(*s).name.clone();
        match &self.body.owner {
            BodyOwner::Fn(s) => format!("`{}`", sym(s)),
            BodyOwner::Method { name, .. }
            | BodyOwner::TraitDefaults { name, .. }
            | BodyOwner::ImplMethod { name, .. } => format!("`{name}`"),
            BodyOwner::Ctor { owner, .. } => format!("the `{}` constructor", sym(owner)),
            BodyOwner::Copy(owner) => format!("`{}`'s copy", sym(owner)),
            BodyOwner::Drop(owner) => format!("`{}`'s drop", sym(owner)),
            BodyOwner::Const(s) | BodyOwner::Static(s) => format!("`{}`", sym(s)),
            BodyOwner::AssocConst { name, .. } => format!("`{name}`"),
            BodyOwner::FieldDefault { owner, .. } | BodyOwner::PayloadDefault { owner, .. } => {
                format!("`{}`", sym(owner))
            }
            BodyOwner::Closure { .. } => "the closure".to_owned(),
        }
    }

    /// Which region a block's is, for a reader.
    fn scope(&self, block: BlockId) -> String {
        let f = self.function();
        match self.blocks.get(&block).map(|(k, _, _)| *k) {
            Some(Kind::Root) | None => f,
            Some(Kind::Loop) => format!("each pass of a loop in {f}"),
            Some(Kind::If) => format!("an `if` in {f}"),
            Some(Kind::Case) => format!("a `case` in {f}"),
            Some(Kind::Or) => format!("an `or` block in {f}"),
            Some(Kind::Plain) | Some(Kind::Lambda) => format!("a block in {f}"),
        }
    }

    fn refusal(&self, why: &Refusal) -> String {
        match why {
            Refusal::Returned => "returned".to_owned(),
            Refusal::Stored(target) => {
                format!(
                    "stored in `{}`",
                    place_name(self.res, self.body, Some(self.table), *target)
                )
            }
            Refusal::Passed(call) => match self.body.expr(*call).kind {
                hir::ExprKind::Formatted { .. } => "passed to a formatting macro".to_owned(),
                _ => format!("passed to {}", self.call_quoted(*call)),
            },
            Refusal::Outlives(block) => format!("outlives {}", self.scope(*block)),
            Refusal::EveryPass => "made on every pass of a loop".to_owned(),
            Refusal::Replaced(local) => {
                format!("held by more than `{}` as it is replaced", self.body.local(*local).name)
            }
            Refusal::Unfollowed(what) => (*what).to_owned(),
        }
    }
}
