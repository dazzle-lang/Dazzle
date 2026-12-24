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

    pub fn iter(&self) -> impl Iterator<Item = (&BodyOwner, &BodyPlacement)> {
        self.bodies.iter()
    }

    /// Whether the function `owner` takes a hidden result placement: its declaration has
    /// one more parameter than it writes, and every call passes one (stage 2).
    pub fn takes_result(&self, owner: &BodyOwner) -> bool {
        self.results.contains(owner)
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
    if keeps_allocator(table, res, inner) {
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
    if !s.fields.iter().any(|f| holds_allocator(table, keeps, &f.ty, &mut Vec::new())) {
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
        let due = read.get(owner).is_none_or(|at| {
            let of = self.reads.get(owner).into_iter().flatten();
            of.filter_map(|o| self.changed.get(o)).any(|c| c > at)
        });
        if due {
            read.insert(owner.clone(), self.clock);
        }
        due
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
                            analyse_regions(body, table, res, &[], &[], &[], &locals, &known);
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
                for body in keepers.get(&module).into_iter().flatten() {
                    if !settling.due(&body.owner, &mut left_read) {
                        continue;
                    }
                    let left = inputs_left(body, table, res, &known);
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
pub(crate) fn owner_sig<'t>(
    table: &'t TypeTable,
    owner: &BodyOwner,
) -> Option<&'t dz_check::FnSig> {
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

    /// For a call placed in a region: where its placement is passed in the callee's
    /// parameters (not counting `self`), and the region's block.
    pub fn region_for(&self, call: ExprId) -> Option<(usize, BlockId)> {
        match self.placed(call)? {
            (arg, Placed::Region(block)) => Some((arg, block)),
            (_, Placed::Result | Placed::Home(_) | Placed::Arena { .. } | Placed::Shared(_)) => {
                None
            }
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
            Decision::Home { container, .. } => Some((s.arg, Placed::Home(container))),
            Decision::Arena { owner, field, .. } => Some((s.arg, Placed::Arena { owner, field })),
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
    Home { container: ExprId, name: String },
    /// In the arena the value `owner` keeps for its field `field` (by index), reset when
    /// that field is cleared (T-0120): the value is stored into it. `name` names the owner
    /// and `field_name` the field, for a reader.
    Arena { owner: ExprId, field: usize, name: String, field_name: String },
    /// In the shared region of `block`, released when it ends: it would be in that block's
    /// region, but it is lent to another thread (spec §22.12), and a region is grown by its
    /// own thread only. Any thread may allocate in a shared region (T-0521, a prototype).
    Shared { block: BlockId, scope: String },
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
    /// The allocator a container keeps, reached from this expression by [`home_path`].
    Home(ExprId),
    /// The arena the value `owner` keeps for its field `field`, by index (T-0120).
    Arena { owner: ExprId, field: usize },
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
    let results = result_functions(hir, table, res);
    let mut staying = staying_params(hir, table, res, proposer);
    staying.stored = crate::storing::storing_params(hir, table, res, &staying);
    let arenas = crate::arenas::owner_arenas(hir, table, res);
    let mut out = Placements::default();
    for (_, body) in hir.bodies() {
        if partly.is_some_and(|p| !(p.places)(body)) {
            continue;
        }
        let cx = Inputs { hir, table, res, results: &results, staying: &staying, arenas: &arenas };
        if let Some(placed) = place_body(&cx, body, proposer) {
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
    /// The home of the container `recv`, under the input `input` (D-0097).
    Home { recv: ExprId, input: LocalId },
    /// The arena the local `container`, the receiver `recv` of the call that stores the
    /// value, keeps for its field `field` (T-0120).
    Arena { container: LocalId, recv: ExprId, field: usize },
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
            Ok(Target::Home { .. } | Target::Arena { .. }) | Err(_) => None,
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
    let refusals = if proposals.is_empty() && homes.is_empty() && in_arenas.is_empty() {
        Vec::new()
    } else {
        analyse_regions(body, table, res, &proposals, &homes, &in_arenas, &[], staying)
    };
    let refused: HashMap<ExprId, RegionRefusal> = proposals
        .iter()
        .map(|(e, _, _)| *e)
        .chain(homes.iter().map(|(e, _)| *e))
        .chain(in_arenas.iter().map(|(e, _)| *e))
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
                    Target::Home { recv, .. } => Decision::Home {
                        container: recv,
                        name: place_name(res, body, Some(table), recv),
                    },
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
    /// [`Escape::Into`].
    IntoHome { recv: ExprId, input: LocalId, direct: bool },
    /// It is assigned to the whole of a local the body declares, which stays (T-0146): it
    /// lives where that local does.
    Held(LocalId),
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
        cx.walk_block(body.root, Kind::Root, None, None);
        cx
    }

    fn walk_block(&mut self, b: BlockId, kind: Kind, parent: Option<BlockId>, by: Option<ExprId>) {
        self.blocks.insert(b, (kind, parent, by));
        for s in self.body.block(b).stmts.clone() {
            self.walk_stmt(s, b);
        }
    }

    fn walk_stmt(&mut self, s: StmtId, b: BlockId) {
        self.stmt_block.insert(s, b);
        let up = Up::Stmt(s);
        match &self.body.stmt(s).kind {
            hir::StmtKind::Let { init, .. } => {
                if let Some(e) = init {
                    self.walk_expr(*e, up, b);
                }
            }
            hir::StmtKind::LetTuple { init, .. } => self.walk_expr(*init, up, b),
            hir::StmtKind::Assign { target, value, .. } => {
                self.walk_expr(*value, up, b);
                self.walk_expr(*target, up, b);
            }
            hir::StmtKind::Expr(e) => self.walk_expr(*e, up, b),
            hir::StmtKind::While { cond, body, .. } => {
                self.walk_expr(*cond, up, b);
                self.walk_block(*body, Kind::Loop, Some(b), None);
            }
            hir::StmtKind::For { subject, body, parallel, .. } => {
                self.walk_expr(*subject, up, b);
                if *parallel {
                    self.passes.insert(*body, self.body.stmt(s).span);
                }
                self.walk_block(*body, Kind::Loop, Some(b), None);
            }
            hir::StmtKind::Defer(inner) => self.walk_stmt(*inner, b),
            hir::StmtKind::Parallel { calls, .. } => {
                for c in calls.clone() {
                    self.walk_expr(c, up, b);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    /// The `parallel for` whose pass the block `b` is in, if it is in one, by the loop's span.
    /// The body of the innermost `parallel for` that block `b` is in, or is, and where the
    /// loop is.
    fn pass_block(&self, mut b: BlockId) -> Option<(BlockId, Span)> {
        loop {
            if let Some(at) = self.passes.get(&b) {
                return Some((b, *at));
            }
            b = self.blocks.get(&b)?.1?;
        }
    }

    /// The call of a `parallel` block that `e` is part of, if it is part of one.
    fn parallel_call(&self, e: ExprId) -> Option<ExprId> {
        let mut at = e;
        loop {
            match self.up.get(&at)? {
                Up::Expr(parent) => at = *parent,
                Up::Stmt(s) => {
                    return matches!(self.body.stmt(*s).kind, hir::StmtKind::Parallel { .. })
                        .then_some(at);
                }
            }
        }
    }

    /// Whether the use `e` of a local, lent `&mut` to the `parallel` call `call`, leaves the
    /// site being followed alone: the tie walk, which reads the call's `kills` clause, names
    /// nothing under the local that the call's thread may grow where the site is (spec
    /// §22.12, T-0529). `age(&mut w.units)` that kills nothing, or `add_names(&mut w.names)`
    /// for a site in `w.units`. Not for a value given by value, which the call then owns,
    /// nor where the walk gave up or the site's place in the local is not known.
    fn not_grown_by(&self, e: ExprId, call: ExprId) -> bool {
        let Some((x, used)) = self.fields_of_local(e) else { return false };
        if !self.lent_complete || self.up.get(&e) == Some(&Up::Expr(call)) {
            return false;
        }
        let following = self.following.borrow();
        let Some(Some(under)) = following.last() else { return false };
        let meets = |a: &[String], b: &[String]| a.starts_with(b) || b.starts_with(a);
        // `&mut w.names` does not reach a site in `w.units` at all.
        if !meets(&used, under) {
            return true;
        }
        let grown = self.lent.get(&x).map_or(&[][..], Vec::as_slice);
        !grown.iter().any(|(g, _)| meets(g, under))
    }

    /// The local `e` reads and the fields it goes through, `w.units`, by value: not through
    /// a reference or pointer, nor a tuple's element, which a path of fields cannot name.
    fn fields_of_local(&self, e: ExprId) -> Option<(LocalId, Vec<String>)> {
        let mut fields = Vec::new();
        let mut at = e;
        loop {
            match self.body.expr(at).kind {
                hir::ExprKind::Field { base, index } => {
                    let Ty::Named { sym, .. } = self.body.ty(base) else { return None };
                    fields.push(self.table.struct_sig(*sym)?.fields.get(index)?.name.clone());
                    at = base;
                }
                hir::ExprKind::Local(x) => {
                    fields.reverse();
                    return Some((x, fields));
                }
                _ => return None,
            }
        }
    }

    /// Whether the use `e` of a local, in the `parallel` call `call`, only lends it as `&`:
    /// `&x` or `&x.field`, an argument of the call itself. Another thread then reads it and
    /// builds nothing in it (spec §22.6).
    fn lent_shared_to(&self, e: ExprId, call: ExprId) -> bool {
        let mut at = e;
        loop {
            let Some(Up::Expr(parent)) = self.up.get(&at) else { return false };
            match self.body.expr(*parent).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. }
                    if base == at =>
                {
                    at = *parent
                }
                hir::ExprKind::Ref { mutable: false, .. } => {
                    return self.up.get(parent) == Some(&Up::Expr(call));
                }
                _ => return false,
            }
        }
    }

    fn walk_expr(&mut self, e: ExprId, up: Up, b: BlockId) {
        self.up.insert(e, up);
        self.expr_block.insert(e, b);
        let here = Up::Expr(e);
        let kind = self.body.expr(e).kind.clone();
        let sub = |cx: &mut Self, x: ExprId| cx.walk_expr(x, here, b);
        match kind {
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Len(base)
            | hir::ExprKind::DataPtr(base)
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Move(base)
            | hir::ExprKind::Spread { base, .. }
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Unary { operand: base, .. }
            | hir::ExprKind::Cast { operand: base, .. } => sub(self, base),
            hir::ExprKind::Index { base, index } => {
                sub(self, base);
                sub(self, index);
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                sub(self, base);
                for x in [start, end].into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                sub(self, lhs);
                sub(self, rhs);
            }
            hir::ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                for x in fields.into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::Expand { over, pattern, .. } => {
                for o in over {
                    sub(self, o);
                }
                sub(self, pattern);
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Expanded(parts)
            | hir::ExprKind::Closure { env: parts, .. }
            | hir::ExprKind::Builtin { args: parts, .. }
            | hir::ExprKind::Intrinsic { args: parts, .. } => {
                for x in parts {
                    sub(self, x);
                }
            }
            hir::ExprKind::Call { callee, args } => {
                match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        sub(self, recv)
                    }
                    Callee::Value(v) => sub(self, v),
                    _ => {}
                }
                for x in args {
                    sub(self, x);
                }
            }
            hir::ExprKind::Block(block) => self.walk_block(block, Kind::Plain, Some(b), Some(e)),
            hir::ExprKind::If { cond, then, else_branch } => {
                sub(self, cond);
                self.walk_block(then, Kind::If, Some(b), Some(e));
                if let Some(other) = else_branch {
                    self.walk_block(other, Kind::If, Some(b), Some(e));
                }
            }
            hir::ExprKind::IfLet { operand, then, else_branch, .. } => {
                sub(self, operand);
                self.walk_block(then, Kind::If, Some(b), Some(e));
                if let Some(other) = else_branch {
                    self.walk_block(other, Kind::If, Some(b), Some(e));
                }
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                sub(self, subject);
                for arm in arms {
                    for v in arm.values {
                        sub(self, v);
                    }
                    self.walk_block(arm.body, Kind::Case, Some(b), Some(e));
                }
                if let Some(d) = default {
                    self.walk_block(d, Kind::Case, Some(b), Some(e));
                }
            }
            hir::ExprKind::Guarded { init, value, .. } => {
                sub(self, init);
                sub(self, value);
            }
            hir::ExprKind::Formatted { args, body, .. } => {
                for x in args {
                    sub(self, x);
                }
                self.walk_block(body, Kind::Lambda, Some(b), Some(e));
            }
            hir::ExprKind::Or { operand, clause } => {
                sub(self, operand);
                match clause {
                    hir::OrClause::Value(v) => sub(self, v),
                    hir::OrClause::Block { body, .. } => {
                        self.walk_block(body, Kind::Or, Some(b), Some(e))
                    }
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => {}
                }
            }
            hir::ExprKind::Return(Some(v)) => sub(self, v),
            _ => {}
        }
    }

    // --- the proposer -----------------------------------------------------------------

    /// Where `e` is proposed to go — a block's region, or the body's result placement when
    /// it is returned — or why it keeps the heap.
    ///
    /// What a pass of a `parallel for` makes runs on a worker, which grows only its own
    /// regions: those of the blocks inside the pass, opened by the worker for each pass and
    /// freed as it ends (spec §22.6, T-0624). Anything kept further out, in a region of the
    /// thread that started the loop or of an outer pass's worker, in the function's result
    /// or in a container's home, keeps the heap.
    fn propose(&self, e: ExprId, c: &Callable, proposer: Proposer) -> Proposal {
        let proposal = self.propose_anywhere(e, c, proposer);
        let Some(&block) = self.expr_block.get(&e) else { return proposal };
        let Some((pass, at)) = self.pass_block(block) else { return proposal };
        match proposal {
            Ok(Target::Block(b)) if self.pass_block(b).map(|(p, _)| p) == Some(pass) => {
                Ok(Target::Block(b))
            }
            Ok(_) => Err(("kept outside a pass of `parallel for`".to_owned(), Some(at))),
            Err(why) => Err(why),
        }
    }

    fn propose_anywhere(&self, e: ExprId, c: &Callable, proposer: Proposer) -> Proposal {
        if !c.std && !c.result {
            return Err((format!("made inside `{}`", c.name), None));
        }
        if c.rc {
            return Err(("a `Weak` can outlive the scope".to_owned(), None));
        }
        let what = match &self.body.owner {
            BodyOwner::Const(_) | BodyOwner::AssocConst { .. } => Some("a constant's value"),
            BodyOwner::Static(_) => Some("a static's value"),
            // A field's default is built where the struct it is a field of is, which is
            // where that struct's constructor or default was placed (T-0398): the default is
            // the field's value, made once for each struct.
            BodyOwner::FieldDefault { .. } if self.returns_result && self.is_body_value(e) => {
                return Ok(Target::Result)
            }
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. } => {
                Some("a field's default")
            }
            _ => None,
        };
        if let Some(what) = what {
            return Err((what.to_owned(), None));
        }
        let Some(&block) = self.expr_block.get(&e) else {
            // A parameter's default or a base constructor's argument: evaluated by a
            // caller, or before the body.
            return Err(("not inside the body's blocks".to_owned(), None));
        };
        // Made for a call that runs on another thread (spec §22.6).
        if let Some(call) = self.parallel_call(e) {
            let at = Some(self.body.expr(call).span);
            return Err(("given to a call in `parallel`".to_owned(), at));
        }
        // `format!`'s text is the macro's value, so it goes where that value goes. The
        // lambda C++ gets captures by reference, so it reaches the region outside it.
        let formatted = self.formatted_text(e, block);
        let (e, block) = formatted.unwrap_or((e, block));
        if self.blocks.get(&block).is_some_and(|(k, _, _)| *k == Kind::Lambda) {
            return Err(("inside a formatting macro".to_owned(), None));
        }
        if proposer == Proposer::Everything {
            return Ok(Target::Block(block));
        }
        // A fallible call whose value owns nothing builds only its `Error` (T-0617).
        if let Some((error, binding)) = self.error_fate(e) {
            return match error {
                Escape::Returned => self.result_target(block, e),
                // Stored by the clause's first statements, as surely as an error is made.
                Escape::Into { container, kept, call, arg, .. } => {
                    let direct = binding.is_some_and(|(b, clause)| {
                        crate::storing::stored_in_order(
                            self.body,
                            b,
                            &self.body.block(clause).stmts,
                        )
                        .is_some_and(|(c, _)| c == call)
                    });
                    let arena = self.arena_target(container, call, arg, block, e);
                    self.or_arena(arena, self.stored_target(container, block, direct, kept))
                }
                other => self.kept_in(other, block, e),
            };
        }
        // What holds the site's value — `make() or …`, `Store{ names: List() }`,
        // `Box(Node{ … })` — places it: a value's owned parts live where it lives. So does
        // the `switch` or `if` it is the value of (T-0334).
        let held = self.holder(e);
        let (top, block) = self.valued_by(held, block);
        // An arm's value is made on that arm's path only, so it is never stored as surely
        // as an argument is.
        let arm = top != held;
        match self.up.get(&top) {
            Some(Up::Stmt(s)) => match &self.body.stmt(*s).kind {
                hir::StmtKind::Let { local: Some(x), init: Some(init) } if *init == top => {
                    let local = self.body.local(*x);
                    if local.ty != *self.body.ty(top) {
                        let ty = dz_check::type_name(self.res, &local.ty);
                        return Err((format!("kept as `{ty}`"), Some(local.span)));
                    }
                    let block = self.stmt_block.get(s).copied().unwrap_or(block);
                    // Where in `x` the site is, so only what is lent there sends it on
                    // (T-0529). An arm's value is the whole of what `top` gives.
                    *self.site_under.borrow_mut() = Some(self.fields_within(e, held));
                    self.kept_in(self.escape_of(*x, 0), block, top)
                }
                hir::StmtKind::Let { .. } => Err(("not kept by `let`".to_owned(), None)),
                // `let (name, tree) = parser.statement() or …`: each part is a `let` of its
                // own, and the tuple goes where they all do (T-0146).
                hir::StmtKind::LetTuple { locals, init } if *init == top => {
                    let block = self.stmt_block.get(s).copied().unwrap_or(block);
                    let locals: Vec<LocalId> = locals.iter().flatten().copied().collect();
                    self.kept_in(self.escape_of_all(&locals, 0), block, top)
                }
                hir::StmtKind::Assign { target, value, op, .. } if *value == top => {
                    // A constructor or a `copy` building a field of the value it makes:
                    // where that value is placed (round 3, T-0140).
                    let ctor =
                        matches!(self.body.owner, BodyOwner::Ctor { .. } | BodyOwner::Copy(_));
                    if ctor
                        && self.returns_result
                        && *op == hir::AssignOp::Assign
                        && self_field(self.body, *target)
                    {
                        return Ok(Target::Result);
                    }
                    let name = place_name(self.res, self.body, Some(self.table), *target);
                    // A whole local of the body: the value lives where the local does, as
                    // a `let`'s would. On every pass of a loop the local outlives only when
                    // the local grows from itself, so nothing a pass makes dies (T-0146).
                    if let (Some(y), hir::AssignOp::Assign) = (self.assigned_local(*target), op) {
                        let outer = self.declared_in(y).unwrap_or(self.body.root);
                        let grows = crate::storing::grown_by(self.body, self.table, self.res, top)
                            == Some(y);
                        if grows || self.loop_between(block, outer) == Some(false) {
                            return match self.escape_of(y, 1) {
                                Escape::Stays => Ok(Target::Block(outer)),
                                other => self.kept_in(other, block, top),
                            };
                        }
                    }
                    // A field of a local of the body, reached through fields and parts by
                    // value: the value lives where the local does, under the same rule.
                    // Outside a loop the local outlives, it is assigned at most once in
                    // the local's life, so what it replaces stays only that long.
                    if let (Some(y), hir::AssignOp::Assign) = (self.field_root(*target), op) {
                        let outer = self.declared_in(y).unwrap_or(self.body.root);
                        if self.loop_between(block, outer) == Some(false) {
                            return match self.escape_of(y, 1) {
                                Escape::Stays => Ok(Target::Block(outer)),
                                other => self.kept_in(other, block, top),
                            };
                        }
                    }
                    let why = if self.in_loop(block) {
                        format!("assigned to `{name}` on every pass of a loop")
                    } else {
                        format!("assigned to `{name}`, which is not a local of this body nor a field of one")
                    };
                    Err((why, Some(self.body.stmt(*s).span)))
                }
                _ => self.temporary(top, block, arm),
            },
            _ => self.temporary(top, block, arm),
        }
    }

    /// Whether the copy `e` makes is taken by value where the proposer and the region
    /// check both follow a value (T-0140): a `let`'s value, an argument, a part of a struct
    /// or union literal, a tuple or an array, what is returned (a local returned is moved,
    /// never copied), or, in a `copy`, what is assigned to a field of `self`.
    fn copied_by_value(&self, e: ExprId) -> bool {
        // The value of a block, `default { name.clone() }`, is taken where the `switch` or
        // `if` it is the value of is (T-0334).
        let (top, _) =
            self.valued_by(e, self.expr_block.get(&e).copied().unwrap_or(self.body.root));
        if top != e {
            return self.copied_by_value(top);
        }
        match self.up.get(&e) {
            Some(Up::Stmt(s)) => match self.body.stmt(*s).kind {
                hir::StmtKind::Let { init: Some(init), .. } => init == e,
                // `kept = other.clone()`: a value assigned to a local lives where the local
                // lives, a copy as much as a call's result (spec §14.6, T-0604).
                hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. } => {
                    value == e
                        && (matches!(self.body.expr(target).kind, hir::ExprKind::Local(_))
                            || matches!(self.body.owner, BodyOwner::Copy(_))
                                && self_field(self.body, target))
                }
                _ => false,
            },
            Some(Up::Expr(p)) => match &self.body.expr(*p).kind {
                hir::ExprKind::StructLit { .. }
                | hir::ExprKind::UnionVariant { .. }
                | hir::ExprKind::Tuple(_)
                | hir::ExprKind::ArrayLit(_) => true,
                hir::ExprKind::Call { args, .. } => args.contains(&e),
                // `return x` moves `x`; `return x.clone()` copies it (T-0895).
                hir::ExprKind::Return(Some(_)) => {
                    self.body.is_clone(e)
                        || !matches!(self.body.expr(e).kind, hir::ExprKind::Local(_))
                }
                _ => false,
            },
            None => false,
        }
    }

    /// When `e` is the text a `format!` builds, the macro's own expression and the block it
    /// sits in, which place the text as they would any value ([`formatted_by`]).
    fn formatted_text(&self, e: ExprId, block: BlockId) -> Option<(ExprId, BlockId)> {
        let (Kind::Lambda, _, Some(by)) = *self.blocks.get(&block)? else { return None };
        (formatted_by(self.body, e)? == by).then_some((by, *self.expr_block.get(&by)?))
    }

    /// The block value `top`, made in `block`, is: the `switch`, `if`, `or` or plain block
    /// whose last statement it is, and the block that one is in, followed out through as
    /// many as are nested and through what holds each ([`Self::holder`]). The value is
    /// moved out of its block whole, so it lives where the expression it is the value of
    /// does (T-0334). A formatting macro's body is not followed: [`Self::formatted_text`]
    /// places its text.
    fn valued_by(&self, mut top: ExprId, mut block: BlockId) -> (ExprId, BlockId) {
        while let Some(Up::Stmt(s)) = self.up.get(&top) {
            if !matches!(self.body.stmt(*s).kind, hir::StmtKind::Expr(x) if x == top)
                || !self.is_tail_value(*s)
            {
                break;
            }
            let Some(b) = self.stmt_block.get(s) else { break };
            let Some(&(kind, _, Some(by))) = self.blocks.get(b) else { break };
            let Some(&outer) = self.expr_block.get(&by) else { break };
            if kind == Kind::Lambda {
                break;
            }
            (top, block) = (self.holder(by), outer);
        }
        (top, block)
    }

    /// A value no `let` keeps: placed when it is what the body returns, or what a method
    /// stores into a container (T-0145). `block` is where it is made. `format!`'s text
    /// comes here as the macro's value, which is the text itself, moved out of the macro:
    /// stored at once, it is stored directly (T-0149).
    ///
    /// One that only stays — a receiver, an argument a callee does not keep, a value the
    /// statement drops — goes in the region of `block`, which holds it until the block ends
    /// rather than the statement (T-0334): in a loop, that is a pass's region, so a pass's
    /// temporaries die with it. A `while` condition runs on every pass but outside the
    /// pass's block, so what it makes keeps the heap. `arm` when `e` is the value of a
    /// `switch` or `if` that an arm's value was followed out to ([`Self::valued_by`]).
    fn temporary(&self, e: ExprId, block: BlockId, arm: bool) -> Proposal {
        // The value `e` makes, a copy site's included.
        match self.fate_as(e, 0, false) {
            Escape::Returned => Ok(Target::Result),
            Escape::Into { container, direct, kept, call, arg } => {
                let arena = self.arena_target(container, call, arg, block, e);
                self.or_arena(arena, self.stored_target(container, block, direct && !arm, kept))
            }
            Escape::IntoHome { recv, input, direct } => {
                self.home_target(recv, input, direct && !arm)
            }
            Escape::Held(y) => self.held_target(y, block, e),
            Escape::Leaves(found) => Err(found),
            Escape::Stays => match self.statement_of(e) {
                Some(s) if matches!(self.body.stmt(s).kind, hir::StmtKind::While { .. }) => {
                    let at = Some(self.body.stmt(s).span);
                    Err(("made by a `while` condition, on every pass".to_owned(), at))
                }
                _ if self.lent_in_statement(e) => self.lent_from_branch(e, block),
                _ => Ok(Target::Block(block)),
            },
        }
    }

    /// Whether `e`, or what a call makes of it, is lent with a written `&` or as a slice before its
    /// statement ends: it then lives to the end of the block that statement is in (spec §6.5).
    fn lent_in_statement(&self, mut e: ExprId) -> bool {
        while let Some(Up::Expr(p)) = self.up.get(&e) {
            if matches!(
                self.body.expr(*p).kind,
                hir::ExprKind::Ref { temporary: false, .. } | hir::ExprKind::SliceRange { .. }
            ) {
                return true;
            }
            e = *p;
        }
        false
    }

    /// Where a lent value made in `block` goes. The last line of a block whose value is used is no
    /// statement of its own, but part of the one the block is in, so in
    /// `let v = if c { look(&make()) } else { 0 }` what is lent outlives the branch, and its region
    /// is of the block the `let` is in (T-0986).
    fn lent_from_branch(&self, mut e: ExprId, mut block: BlockId) -> Proposal {
        while let Some(s) = self.statement_of(e) {
            if matches!(self.body.stmt(s).kind, hir::StmtKind::While { .. }) {
                let at = Some(self.body.stmt(s).span);
                return Err(("made by a `while` condition, on every pass".to_owned(), at));
            }
            if !self.is_tail_value(s) {
                break;
            }
            let Some(&(_, _, Some(by))) = self.stmt_block.get(&s).and_then(|b| self.blocks.get(b))
            else {
                break;
            };
            let Some(&outer) = self.expr_block.get(&by) else { break };
            (e, block) = (by, outer);
        }
        Ok(Target::Block(block))
    }

    /// Whether `e` is the value an initialiser's body is, or a part of it held by literals
    /// and moves: its one statement, in its root block.
    fn is_body_value(&self, mut e: ExprId) -> bool {
        loop {
            match self.up.get(&e) {
                Some(Up::Expr(p)) if holds_part(self.body, self.res, *p, e) => e = *p,
                Some(Up::Stmt(s)) => {
                    let root = self.body.block(self.body.root);
                    return root.stmts.as_slice() == [*s]
                        && matches!(self.body.stmt(*s).kind, hir::StmtKind::Expr(v) if v == e);
                }
                _ => return false,
            }
        }
    }

    /// The statement `e` is part of, within its own block.
    fn statement_of(&self, mut e: ExprId) -> Option<StmtId> {
        loop {
            match self.up.get(&e)? {
                Up::Expr(p) => e = *p,
                Up::Stmt(s) => return Some(*s),
            }
        }
    }

    /// Where a value made in `block` and kept by a `let` goes, given what becomes of it:
    /// `block`'s region when it stays there, the result placement when it is returned, a
    /// container's or another local's place when it moves into one. `top` is the value.
    fn kept_in(&self, escape: Escape, block: BlockId, top: ExprId) -> Proposal {
        if matches!(escape, Escape::Stays | Escape::Returned) {
            match self.built_and_left(top, block) {
                Some(Left::Elsewhere(found)) => return Err(found),
                Some(Left::Into(outer)) if matches!(escape, Escape::Stays) => {
                    return Ok(Target::Block(outer))
                }
                Some(Left::Into(_)) => {
                    return Err(("its elements sent into a local".to_owned(), None))
                }
                None => {}
            }
        }
        match escape {
            Escape::Stays => Ok(Target::Block(block)),
            Escape::Returned => self.result_target(block, top),
            // Held by a `let` first: stored directly only when the store is as sure as a
            // call's argument is.
            Escape::Into { container, kept, call, arg, .. } => {
                let arena = self.arena_target(container, call, arg, block, top);
                let direct = self.surely_stored(top, container);
                self.or_arena(arena, self.stored_target(container, block, direct, kept))
            }
            Escape::IntoHome { recv, input, .. } => {
                let direct = self.surely_stored_into(top, recv);
                self.home_target(recv, input, direct)
            }
            Escape::Held(y) => self.held_target(y, block, top),
            Escape::Leaves(found) => Err(found),
        }
    }

    /// Where a value made in `block`, kept by a local and returned, goes: where the caller
    /// keeps the result, which outlives every loop of this body. So a value made on every
    /// pass of one goes there only when the pass that makes it returns it
    /// ([`returned_at_once`], [`error_returned_at_once`]), or when the local holding it grows from it
    /// ([`crate::storing::grown_by`]) and is declared outside every loop, so each pass's
    /// value is still held at the next; otherwise the passes that do not return it drop it
    /// with the caller's region still growing. The region check's rule
    /// (`Refusal::EveryPass`), asked here so the proposer offers nothing it refuses (T-0397).
    fn result_target(&self, block: BlockId, top: ExprId) -> Proposal {
        if !self.in_loop(block)
            || returned_at_once(self.body, self.res, top)
            || error_returned_at_once(self.body, self.table, self.res, top)
        {
            return Ok(Target::Result);
        }
        let grown = crate::storing::grown_by(self.body, self.table, self.res, top)
            .and_then(|y| self.declared_in(y))
            .is_some_and(|at| !self.in_loop(at));
        if grown {
            return Ok(Target::Result);
        }
        Err(("made on every pass of a loop".to_owned(), None))
    }

    /// Where a value made in `block` goes when it ends up assigned to the local `y`
    /// (T-0146): the region of `y`'s block, or of `block` when that one is further out. On
    /// every pass of a loop `y` outlives, only when `y` grows from itself, holding each
    /// pass's value in its next ([`crate::storing::grown_by`]); otherwise the value it
    /// replaces would die with the region still growing.
    fn held_target(&self, y: LocalId, block: BlockId, top: ExprId) -> Proposal {
        let name = self.body.local(y).name.clone();
        let Some(at) = self.declared_in(y) else {
            return Err((format!("stored in `{name}`, which is not a `let` of this body"), None));
        };
        let region = if self.loop_between(block, at).is_some() {
            at
        } else if self.loop_between(at, block).is_some() {
            block
        } else {
            return Err((format!("moved to `{name}`"), None));
        };
        if self.loop_between(block, region) == Some(true)
            && crate::storing::grown_by(self.body, self.table, self.res, top) != Some(y)
        {
            return Err((format!("moved to `{name}` on every pass of a loop"), None));
        }
        Ok(Target::Block(region))
    }

    fn in_loop(&self, mut block: BlockId) -> bool {
        loop {
            match self.blocks.get(&block) {
                Some((Kind::Loop, _, _)) => return true,
                Some((_, Some(parent), _)) => block = *parent,
                _ => return false,
            }
        }
    }

    /// What the uses of `x` do with it: the first that takes it from where it is, in source
    /// order; else whether one returns it. `depth` bounds following one local into the
    /// next.
    fn escape_of(&self, x: LocalId, depth: u32) -> Escape {
        self.escape_of_all(&[x], depth)
    }

    /// [`Self::escape_of`] for the locals a tuple `let` binds, which together hold the
    /// tuple: where the first that leaves takes it, or else where they all go.
    fn escape_of_all(&self, xs: &[LocalId], depth: u32) -> Escape {
        // Lent to another thread, through a `parallel` block or a function that `lends` it,
        // however it got there: two threads may grow it at once (spec §22.12). Only where it
        // is under what that thread may grow, when the `let` that bound it said where it is
        // in the local: `w.units` stays when only `w.names` is grown there (T-0529).
        let under = self.site_under.borrow_mut().take();
        let meets = |grown: &Vec<String>| match &under {
            Some(at) => at.starts_with(grown) || grown.starts_with(at),
            None => true,
        };
        let lent = xs.iter().find_map(|x| {
            self.lent.get(x)?.iter().find(|(grown, _)| meets(grown)).map(|(_, at)| *at)
        });
        if let Some(at) = lent {
            if !self.proposing.get() {
                return Escape::Leaves(("lent to another thread".to_owned(), Some(at)));
            }
            self.lent_seen.set(Some(at));
        }
        self.following.borrow_mut().push(under);
        let fate = self.escape_of_uses(xs, depth);
        self.following.borrow_mut().pop();
        fate
    }

    /// Where the uses of `xs` take the value they hold, for [`Self::escape_of_all`].
    fn escape_of_uses(&self, xs: &[LocalId], depth: u32) -> Escape {
        let mut uses: Vec<ExprId> = self.uses_of_all(xs);
        uses.sort_by_key(|e| (self.body.expr(*e).span.start, e.0));
        let mut returned = false;
        let mut into = None;
        for u in uses {
            // Moved into the local's own next value, `lhs = Binary{ lhs: Box(move(lhs)), … }`:
            // it stays where the local is (T-0146).
            if self.held_by_itself(u) {
                continue;
            }
            match self.fate(u, depth) {
                Escape::Stays => {}
                Escape::Returned => returned = true,
                Escape::Into { container, direct, kept, call, arg } => match into {
                    // Stored into two containers, or into one twice: on different paths, or
                    // one a copy. Neither is followed.
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::Into { container, direct, kept, call, arg }),
                },
                Escape::IntoHome { recv, input, direct } => match into {
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::IntoHome { recv, input, direct }),
                },
                Escape::Held(y) => match into {
                    Some(Escape::Held(z)) if z == y => {}
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::Held(y)),
                },
                Escape::Leaves(found) => return Escape::Leaves(found),
            }
        }
        match (returned, into) {
            // Kept by a local on one path and returned on another: the result placement
            // outlives the local.
            (true, Some(Escape::Held(_))) => Escape::Returned,
            (true, Some(_)) => Escape::Leaves(("returned and stored".to_owned(), None)),
            (true, None) => Escape::Returned,
            (false, Some(into)) => into,
            (false, None) => Escape::Stays,
        }
    }

    /// The expressions that read any of `xs`, in id order.
    fn uses_of_all(&self, xs: &[LocalId]) -> Vec<ExprId> {
        let mut uses: Vec<ExprId> = xs.iter().flat_map(|x| self.uses_of(*x)).copied().collect();
        uses.sort_by_key(|e| e.0);
        uses.dedup();
        uses
    }

    /// [`crate::storing::keeps`] of the local `container`.
    fn keeps(&self, container: LocalId) -> bool {
        let walk = self.walk.get_or_init(|| crate::storing::Walk::new(self.body));
        crate::storing::keeps_in(walk, self.table, self.res, container)
    }

    /// The expressions that read `x`, in id order.
    fn uses_of(&self, x: LocalId) -> &[ExprId] {
        self.uses.get(&x).map_or(&[], Vec::as_slice)
    }

    /// Whether the use `u` of a local is held by the value assigned to that same local.
    fn held_by_itself(&self, u: ExprId) -> bool {
        let hir::ExprKind::Local(x) = self.body.expr(u).kind else { return false };
        let top = self.holder(u);
        let Some(Up::Stmt(s)) = self.up.get(&top) else { return false };
        matches!(self.body.stmt(*s).kind,
            hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. }
            if value == top && matches!(self.body.expr(target).kind, hir::ExprKind::Local(l) if l == x))
    }

    /// Where the container a `let` keeps as `top`, in `block`, must be (D-0097), when a
    /// function of the program's own it is lent `&mut` may build into its home, which is then
    /// where its elements are, and one leaves: taken out by a call whose result is `in` its
    /// home and moved on, or handed on by a callee's `sends`. When every element leaves by a
    /// `sends` into locals of blocks around `block`, with no loop between, it may be in the
    /// region of the outermost of them, which they die with ([`Left::Into`]); otherwise it
    /// outlives this body's regions ([`Left::Elsewhere`]).
    ///
    /// Lent to any function, `std`'s too, that hands it back `in` its home, `take(&mut x)`,
    /// with the result moved on, it outlives them as well (T-0392).
    fn built_and_left(&self, top: ExprId, block: BlockId) -> Option<Left> {
        let Some(Up::Stmt(s)) = self.up.get(&top) else { return None };
        let hir::StmtKind::Let { local: Some(x), .. } = self.body.stmt(*s).kind else {
            return None;
        };
        let mut built: Option<String> = None;
        let mut left: Option<(String, Option<Span>)> = None;
        let mut taken_out: Option<(String, Option<Span>)> = None;
        let mut into_blocks: Vec<BlockId> = Vec::new();
        for i in 0..self.body.exprs.len() as u32 {
            let call = ExprId(i);
            let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
                continue;
            };
            let recv = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
                _ => None,
            };
            let on_x = |e: ExprId| {
                let e = match self.body.expr(e).kind {
                    hir::ExprKind::Ref { mutable: true, place, .. } => place,
                    _ => e,
                };
                self.receiver_local(e) == Some(x) || self.reference_to(e) == Some(x)
            };
            let lent: Vec<Option<String>> = recv
                .into_iter()
                .map(|r| on_x(r).then(|| "self".to_owned()))
                .chain(args.iter().enumerate().map(|(i, a)| on_x(*a).then(|| i.to_string())))
                .collect();
            // An argument's value handed back `in` its home and moved on, `take(&mut tmp)`:
            // the result is what `x` held, and it leaves with what was placed for it, whoever
            // wrote the callee, so its signature says so, not its body (T-0392).
            if self.taken_args(call).into_iter().any(|a| self.lent_root(a, 0) == Some(x)) {
                taken_out.get_or_insert((
                    format!("taken out by {} and moved on", self.call_quoted(call)),
                    Some(self.body.expr(call).span),
                ));
            }
            if lent.iter().all(Option::is_none) {
                continue;
            }
            // A call through a function value reads the type's clauses, and may be any
            // function of the program's own (T-0202).
            let value_sig;
            let (sig, program) = match callee {
                Callee::Value(v) => {
                    let Ty::Fn { params, ret, kills, .. } = self.body.ty(*v) else { continue };
                    value_sig = dz_check::ties::fn_type_sig(params, ret, kills);
                    (&value_sig, true)
                }
                _ => {
                    let Some((owner_sym, _)) = callee_owner(self.res, callee) else { continue };
                    let Some(sig) = self.callee_sig(callee) else { continue };
                    (sig, self.res.symbol(owner_sym).module != self.res.prelude)
                }
            };
            let names: Vec<String> = lent
                .iter()
                .flatten()
                .map(|k| match k.as_str() {
                    "self" => "self".to_owned(),
                    i => sig.params[i.parse::<usize>().unwrap_or(0)].name.clone(),
                })
                .collect();
            let mutates_self = recv.is_some_and(on_x) && sig.takes_self == Some(true);
            if program && (mutates_self || args.iter().any(|a| on_x(*a))) {
                built.get_or_insert_with(|| self.call_quoted(call));
            }
            let span = Some(self.body.expr(call).span);
            for send in sig.sends.iter().filter(|s| names.contains(&s.what.root.name)) {
                // Into a local container, which keeps them as long as it lives: its block.
                let to = if send.to.root.name == "self" {
                    recv
                } else {
                    sig.params
                        .iter()
                        .position(|p| p.name == send.to.root.name)
                        .and_then(|i| args.get(i).copied())
                };
                let to = to.map(|e| match self.body.expr(e).kind {
                    hir::ExprKind::Ref { place, .. } => place,
                    _ => e,
                });
                let into = to
                    .and_then(|e| self.receiver_local(e))
                    .and_then(|d| self.declared_in(d))
                    .filter(|b| self.loop_between(block, *b) == Some(false));
                match into {
                    Some(b) => into_blocks.push(b),
                    None => {
                        let why = format!("its elements sent on by {}", self.call_quoted(call));
                        left.get_or_insert((why, span));
                    }
                }
            }
            if sig.ret_home.iter().any(|p| names.contains(&p.root.name))
                && !matches!(self.fate(call, 1), Escape::Stays)
            {
                left.get_or_insert((
                    format!("taken out by {} and moved on", self.call_quoted(call)),
                    span,
                ));
            }
        }
        let Some(built) = built else {
            return taken_out.map(Left::Elsewhere);
        };
        if let Some((why, at)) = left.or(taken_out) {
            return Some(Left::Elsewhere((
                format!("lent to {built}, which may build in it, and {why}"),
                at,
            )));
        }
        // The outermost block any element goes into: the others are inside it.
        into_blocks.into_iter().min_by_key(|b| self.depth_of(*b)).map(Left::Into)
    }

    /// How many blocks enclose `block`.
    fn depth_of(&self, block: BlockId) -> usize {
        let mut depth = 0;
        let mut at = block;
        while let Some((_, Some(parent), _)) = self.blocks.get(&at) {
            depth += 1;
            at = *parent;
        }
        depth
    }

    /// The signature `callee` is called by.
    fn callee_sig(&self, callee: &Callee) -> Option<&dz_check::FnSig> {
        match callee {
            Callee::Fn { sym, .. } => match self.table.get(*sym)? {
                dz_check::ItemSig::Fn(sig) => Some(sig),
                _ => None,
            },
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. } => {
                self.table.methods_sig(*owner)?.methods.get(name)
            }
            _ => None,
        }
    }

    /// The input a call's receiver is under, when the call hands its argument `arg` to the
    /// receiver by its `sends` clause (`sends v to self`), the receiver is a path of a
    /// parameter or `self` through fields alone, and its type keeps an allocator to build in
    /// ([`home_path`]): a container this body was lent, whose home a value may be built in
    /// (D-0097, T-0150).
    fn home_receiver(&self, recv: ExprId, callee: &Callee, arg: usize) -> Option<LocalId> {
        if self.receiver_local(recv).is_some() {
            return None;
        }
        let mut e = recv;
        let input = loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(&l) => break l,
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => e = base,
                _ => return None,
            }
        };
        let (_, owner) = callee_owner(self.res, callee)?;
        let BodyOwner::Method { owner, name } = owner else { return None };
        let sig = self.table.methods_sig(owner)?.methods.get(&name)?;
        let param = &sig.params.get(arg)?.name;
        let sends = sig.sends.iter().any(|s| {
            s.what.root.name == *param && s.what.steps.is_empty() && s.to.root.name == "self"
        });
        (sends && home_path(self.table, self.body.ty(recv)).is_some()).then_some(input)
    }

    /// The same for a function, which hands argument `arg` to another of its parameters by
    /// its `sends` clause (T-0566): `replace(x, v)`, `sends v to x`, builds `v` in the home
    /// of what `x` lends, when the argument given for `x` is a path of a parameter of this
    /// body. Its type may be a type parameter, whose home an instance reads if its type
    /// keeps one (`dz_c`'s `home_placement`), and builds on the heap if not.
    fn home_argument(
        &self,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
    ) -> Option<(ExprId, LocalId)> {
        let Callee::Fn { .. } = callee else { return None };
        let sig = self.callee_sig(callee)?;
        let param = &sig.params.get(arg)?.name;
        let to = sig.sends.iter().find(|s| {
            s.what.root.name == *param && s.what.steps.is_empty() && s.to.steps.is_empty()
        })?;
        let j = sig.params.iter().position(|p| p.name == to.to.root.name)?;
        let recv = *args.get(j)?;
        let mut e = recv;
        let input = loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(&l) => break l,
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => e = base,
                _ => return None,
            }
        };
        let ty = self.body.ty(recv);
        let generic = matches!(ty.peeled_refs(), Ty::Param(p) if !p.view);
        (generic || home_path(self.table, ty).is_some()).then_some((recv, input))
    }

    /// A value given to the container `recv`'s home: there, when it is given on every call
    /// of this body that makes it, so the home holds no more than the container keeps.
    fn home_target(&self, recv: ExprId, input: LocalId, direct: bool) -> Proposal {
        if direct {
            Ok(Target::Home { recv, input })
        } else {
            let name = place_name(self.res, self.body, Some(self.table), recv);
            Err((format!("passed to `{name}` on only some paths"), None))
        }
    }

    /// Whether the value `top` a `let` keeps is moved, as surely as an argument, into a call
    /// on the receiver `recv` ([`crate::storing::stored_after_let`]).
    fn surely_stored_into(&self, top: ExprId, recv: ExprId) -> bool {
        let Some((call, i)) = crate::storing::stored_after_let(self.body, top) else {
            return false;
        };
        match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee: Callee::Method { recv: r, .. }, .. } => *r == recv,
            hir::ExprKind::Call { callee: callee @ Callee::Fn { .. }, args } => {
                self.home_argument(callee, args, i).is_some_and(|(r, _)| r == recv)
            }
            _ => false,
        }
    }

    /// Whether the value `top`, which a `let` keeps, reaches `container` on every pass as
    /// surely as a value passed straight to the storing method: a later statement of the
    /// `let`'s own block moves the local into it, and nothing between them ends the pass
    /// (`break`, `continue`) or gives the local a new value, dropping this one while the
    /// region keeps its memory. A list built over several statements and then pushed,
    /// `let mut path = List(); …; paths.push(move(path))`, then goes where `paths` lives,
    /// as `paths.push(List())` would. A `return` ends every pass, so it does not count.
    fn surely_stored(&self, top: ExprId, container: LocalId) -> bool {
        let Some((call, arg)) = crate::storing::stored_after_let(self.body, top) else {
            return false;
        };
        let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
            return false;
        };
        match callee {
            Callee::Method { recv, .. } if self.receiver_local(*recv) == Some(container) => true,
            // `keep(&mut names, name)`, `sends name to names` (T-0579).
            _ => self.sends_into(callee, args, arg) == Some(container),
        }
    }

    /// The local `target` is, when it is a whole local this body declares by value with a
    /// `let`: what an assignment's value may be followed into, as a `let`'s is.
    fn assigned_local(&self, target: ExprId) -> Option<LocalId> {
        let hir::ExprKind::Local(y) = self.body.expr(target).kind else { return None };
        let by_value =
            !matches!(self.body.local(y).ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        (by_value && self.declared_in(y).is_some()).then_some(y)
    }

    /// The local of the body whose field or part `target` is, through fields and parts by
    /// value, as the region check's `local_root` follows it.
    fn field_root(&self, target: ExprId) -> Option<LocalId> {
        let mut e = target;
        let mut through = false;
        loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                    if matches!(
                        self.body.ty(base),
                        Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                    ) {
                        return None;
                    }
                    through = true;
                    e = base;
                }
                hir::ExprKind::Local(y) if through => {
                    let l = self.body.local(y);
                    if l.name == "self" || self.body.params.contains(&y) {
                        return None;
                    }
                    return self.assigned_local(e);
                }
                _ => return None,
            }
        }
    }

    /// Where a value stored into `container` is proposed to go (T-0145): where the
    /// container lives, which is its `let`'s block, or the body's result placement when the
    /// container is what a result function returns. `site` is the block the value is made
    /// in. A value made on every pass of a loop that block is outside of goes there only
    /// when it is stored directly, by a method that keeps it, into a container that keeps
    /// everything ([`crate::storing::keeps`]); otherwise the region would grow with every
    /// pass, past what the container holds.
    fn stored_target(
        &self,
        container: LocalId,
        site: BlockId,
        direct: bool,
        kept: bool,
    ) -> Proposal {
        let name = self.body.local(container).name.clone();
        let Some(block) = self.declared_in(container) else {
            return Err((format!("stored in `{name}`, which is not a `let` of this body"), None));
        };
        let target = match self.escape_of(container, 0) {
            Escape::Stays => Target::Block(block),
            Escape::Returned => Target::Result,
            Escape::Into { .. } | Escape::IntoHome { .. } | Escape::Held(_) => {
                return Err((format!("stored in `{name}`, which is stored in turn"), None))
            }
            Escape::Leaves((why, at)) => return Err((format!("stored in `{name}`: {why}"), at)),
        };
        if let Some((why, at)) = self.lets_go(container) {
            return Err((format!("{why} `{name}`"), at));
        }
        let outer = match target {
            Target::Block(b) => b,
            Target::Result | Target::Home { .. } | Target::Arena { .. } => self.body.root,
        };
        match self.loop_between(site, outer) {
            None => Err((format!("made before `{name}`'s block"), None)),
            Some(false) => Ok(target),
            Some(true) if direct && kept && self.keeps(container) => Ok(target),
            Some(true) => Err((format!("stored in `{name}` on every pass of a loop"), None)),
        }
    }

    /// When argument `e` of a call is stored into the call's receiver, a container this body
    /// declares (T-0145): which, and how ([`Escape::Into`]). `depth` is how many `let`s
    /// the value has passed through on its way here. A method that may drop what it is
    /// given keeps it at `call` when it adds a key just looked up and not found
    /// ([`crate::storing::adds_new`]).
    fn stored_by(
        &self,
        call: ExprId,
        callee: &Callee,
        args: &[ExprId],
        e: ExprId,
        depth: u32,
    ) -> Option<Escape> {
        let i = args.iter().position(|a| *a == e)?;
        if let Callee::Method { recv, .. } = callee {
            if let Some(input) = self.home_receiver(*recv, callee, i) {
                return Some(Escape::IntoHome { recv: *recv, input, direct: depth == 0 });
            }
        }
        if let Some((recv, input)) = self.home_argument(callee, args, i) {
            return Some(Escape::IntoHome { recv, input, direct: depth == 0 });
        }
        // Inferred from the callee's body, where it also says whether every call keeps it;
        // for a call that reaches no one body, the callee's `sends` says it is stored, but not
        // that it is always kept (D-0097).
        let kept = match self.staying.stores(self.res, self.module, callee, i) {
            Some(kept) => kept,
            None if crate::ties::sends_to_self(self.table, callee, i) => false,
            None => return self.sent_to_argument(call, callee, args, i, depth),
        } || crate::storing::adds_new(self.body, self.res, call);
        let Callee::Method { recv, .. } = callee else { return None };
        let container = self.receiver_local(*recv)?;
        Some(Escape::Into { container, direct: depth == 0, kept, call, arg: i })
    }

    /// Where argument `i` goes when the callee's `sends` hands it to another argument, a
    /// local of this body lent `&mut`: `keep(&mut names, name)` with `sends name to names`
    /// stores `name` in `names` (spec §6.7, D-0097, T-0579). Stored, as a method's `sends v
    /// to self` is, but not said to be kept on every call.
    fn sent_to_argument(
        &self,
        call: ExprId,
        callee: &Callee,
        args: &[ExprId],
        i: usize,
        depth: u32,
    ) -> Option<Escape> {
        let container = self.sends_into(callee, args, i)?;
        let kept = crate::storing::adds_new(self.body, self.res, call);
        Some(Escape::Into { container, direct: depth == 0, kept, call, arg: i })
    }

    /// The local of this body that the callee's `sends` hands argument `i` to: the one the
    /// argument it names is `&mut` of. Only a whole parameter sent to a whole one, `sends
    /// name to names` or `to names@items`, whose memory is all the local's.
    fn sends_into(&self, callee: &Callee, args: &[ExprId], i: usize) -> Option<LocalId> {
        let sig = self.callee_sig(callee)?;
        let param = sig.params.get(i)?.name.as_str();
        let to = sig.sends.iter().find_map(|s| {
            let whole = s.what.module.is_empty() && s.what.steps.is_empty();
            let into = s.to.module.is_empty()
                && s.to.steps.iter().all(|t| matches!(t, dz_ast::TieStep::Tie(_)));
            (whole && into && s.what.root.name == param).then_some(s.to.root.name.as_str())
        })?;
        let j = sig.params.iter().position(|p| p.name == to)?;
        let hir::ExprKind::Ref { mutable: true, place, .. } = self.body.expr(*args.get(j)?).kind
        else {
            return None;
        };
        self.receiver_local(place)
    }

    /// Whether the call's result is `in` the memory of the parameter `e` is given to by
    /// value: `longer(a, b) -> String in (a@home, b@home)` returns one of them, so each
    /// goes where the result does (spec §6.7, T-0579).
    fn result_in(&self, callee: &Callee, args: &[ExprId], e: ExprId) -> bool {
        let Some(i) = args.iter().position(|a| *a == e) else { return false };
        if self.staying.ctor_keeps(self.res, self.module, callee, i) {
            return true;
        }
        let Some(sig) = self.callee_sig(callee) else { return false };
        let Some(param) = sig.params.get(i) else { return false };
        let by_value = !matches!(param.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        by_value && sig.ret_home.iter().any(|t| t.module.is_empty() && t.root.name == param.name)
    }

    /// A value stored into a container whose owner keeps an arena for it (T-0120): built
    /// there, whether it is stored on every pass or only on some, since resetting the
    /// arena frees what was not kept as well. `top` is the value, made in `block`.
    ///
    /// Only when the call is on the owner itself, a local of this body whose struct is this
    /// module's (whose own bodies decided the arena), and nothing could clear the container
    /// while the value is outside it: the owner is never lent `&mut`, and no use of it but
    /// the storing call lies between where the value is made and the end of its block. A
    /// reset there would free the value under it.
    fn arena_target(
        &self,
        container: LocalId,
        call: ExprId,
        arg: usize,
        block: BlockId,
        top: ExprId,
    ) -> Option<Proposal> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, name, .. }, .. } =
            &self.body.expr(call).kind
        else {
            return None;
        };
        let recv = *recv;
        if !matches!(self.body.expr(recv).kind, hir::ExprKind::Local(l) if l == container) {
            return None;
        }
        let Ty::Named { sym, .. } = &self.body.local(container).ty else { return None };
        if self.res.symbol(*sym).module != self.module {
            return None;
        }
        let field = self.arenas.stored_by(*sym, name, arg)?;
        let owner = self.body.local(container).name.clone();
        let (start, end) = (self.body.expr(top).span.start, self.body.block(block).span.end);
        for i in 0..self.body.exprs.len() as u32 {
            let e = ExprId(i);
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if l == container && e != recv => {
                    let span = self.body.expr(e).span;
                    if span.start >= start && span.start < end {
                        let why = format!(
                            "stored in `{owner}`, used before it is: clearing it there would \
                             reset the arena it keeps"
                        );
                        return Some(Err((why, Some(span))));
                    }
                }
                hir::ExprKind::Ref { mutable: true, place, .. }
                    if self.receiver_local(place) == Some(container) =>
                {
                    let why = format!(
                        "stored in `{owner}`, lent as `&mut`: whoever borrows it may clear it \
                         and reset the arena it keeps"
                    );
                    return Some(Err((why, Some(self.body.expr(e).span))));
                }
                _ => {}
            }
        }
        Some(Ok(Target::Arena { container, recv, field: field.index }))
    }

    /// The owner arena's proposal when there is one, else `fallback`: what the container's
    /// own place gives. An arena refused by the caller's use of the owner gives its reason
    /// only where the fallback keeps the heap too, so it never costs a value its region.
    fn or_arena(&self, arena: Option<Proposal>, fallback: Proposal) -> Proposal {
        match (arena, fallback) {
            (Some(Ok(target)), _) => Ok(target),
            (Some(Err(why)), Err(_)) => Err(why),
            (_, fallback) => fallback,
        }
    }

    /// The name of field `index` of the struct `owner` is.
    fn field_name(&self, owner: ExprId, index: usize) -> String {
        let Ty::Named { sym, .. } = self.body.ty(owner).peeled_refs() else { return String::new() };
        self.table
            .struct_sig(*sym)
            .and_then(|s| s.fields.get(index))
            .map(|f| f.name.clone())
            .unwrap_or_default()
    }

    /// Whether what is stored into `container` can leave it for somewhere a region cannot
    /// follow (T-0145): the container lent as `&mut`, or an element taken back out (a
    /// `&mut self` method returning something that owns memory: `pop`, `remove`) and then
    /// not kept here, or by a function handing an element it is lent back `in` its home,
    /// `take(&mut xs[0])` (T-0392). Why, as "…" before the container's name, and where.
    fn lets_go(&self, container: LocalId) -> Option<(String, Option<Span>)> {
        for i in 0..self.body.exprs.len() as u32 {
            let call = ExprId(i);
            if self.taken_args(call).into_iter().any(|a| self.element_root(a, 0) == Some(container))
            {
                let name = self.call_quoted(call);
                return Some((
                    format!("taken out by {name} from"),
                    Some(self.body.expr(call).span),
                ));
            }
        }
        for &u in self.uses_of(container) {
            let mut top = u;
            while let Some(Up::Expr(p)) = self.up.get(&top) {
                let place = matches!(self.body.expr(*p).kind,
                    hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. }
                    if base == top);
                if !place {
                    break;
                }
                top = *p;
            }
            let Some(Up::Expr(p)) = self.up.get(&top) else { continue };
            let span = Some(self.body.expr(*p).span);
            match &self.body.expr(*p).kind {
                hir::ExprKind::Ref { mutable: true, .. } => {
                    // Lent to a call whose clauses say all that leaves keeps it, unless they
                    // say something does (D-0097).
                    let mut kept = false;
                    if let Some(Up::Expr(call)) = self.up.get(p) {
                        if let hir::ExprKind::Call { callee, args } = &self.body.expr(*call).kind {
                            if let Some(i) = args.iter().position(|a| a == p) {
                                if crate::ties::lend_keeps(
                                    self.body, self.table, self.res, *call, i,
                                ) {
                                    let param = self
                                        .callee_sig(callee)
                                        .and_then(|s| s.params.get(i).map(|p| p.name.clone()));
                                    let leaves = self.callee_sig(callee).is_some_and(|s| {
                                        s.sends
                                            .iter()
                                            .any(|x| Some(&x.what.root.name) == param.as_ref())
                                            || s.ret_home
                                                .iter()
                                                .any(|x| Some(&x.root.name) == param.as_ref())
                                    });
                                    if leaves {
                                        let name = self.call_quoted(*call);
                                        return Some((format!("handed on by {name} from"), span));
                                    }
                                    kept = true;
                                }
                            }
                        }
                    }
                    if !kept {
                        return Some(("lent as `&mut` with".to_owned(), span));
                    }
                }
                hir::ExprKind::Call {
                    callee: Callee::Method { recv, owner, name, .. }, ..
                } if *recv == top => {
                    let mutates = self
                        .table
                        .methods_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|sig| sig.takes_self == Some(true));
                    if !mutates || !crate::storing::owns(self.table, self.body.ty(*p)) {
                        continue;
                    }
                    match self.fate(*p, 1) {
                        Escape::Stays => {}
                        Escape::Leaves((why, at)) => {
                            return Some((format!("{why}, once taken out of"), at))
                        }
                        Escape::IntoHome { recv, .. } => {
                            let to = place_name(self.res, self.body, Some(self.table), recv);
                            return Some((format!("given to `{to}`, once taken out of"), span));
                        }
                        Escape::Returned | Escape::Into { .. } | Escape::Held(_) => {
                            return Some(("moved on, once taken out of".to_owned(), span))
                        }
                    }
                }
                _ => {}
            }
        }
        None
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

    /// The arguments lent by reference that `call` hands back `in` their home, when its
    /// result moves on: `&mut tmp` in `names.push(take(&mut tmp))`. Read from the callee's
    /// signature, `std`'s or the program's, so a function's body is never followed (T-0392).
    /// Only arguments, not a receiver: a method's result `in self@home` is an element,
    /// placed where it was stored.
    fn taken_args(&self, call: ExprId) -> Vec<ExprId> {
        let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
            return Vec::new();
        };
        let value_sig;
        let sig = match callee {
            Callee::Value(v) => {
                let Ty::Fn { params, ret, kills, .. } = self.body.ty(*v) else { return Vec::new() };
                value_sig = dz_check::ties::fn_type_sig(params, ret, kills);
                &value_sig
            }
            _ => match self.callee_sig(callee) {
                Some(sig) => sig,
                None => return Vec::new(),
            },
        };
        if sig.ret_home.is_empty() {
            return Vec::new();
        }
        let taken: Vec<ExprId> = args
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                matches!(self.body.ty(**a), Ty::Ref { .. })
                    && sig
                        .params
                        .get(*i)
                        .is_some_and(|p| sig.ret_home.iter().any(|h| h.root.name == p.name))
            })
            .map(|(_, a)| *a)
            .collect();
        if taken.is_empty() || matches!(self.fate(call, 1), Escape::Stays) {
            return Vec::new();
        }
        taken
    }

    /// The container local whose element the lent place `e` is: `xs` in `&mut xs[0]`, in
    /// `&mut xs[0].name`, and in `&mut s` under `for &mut s in xs` (T-0392).
    fn element_root(&self, e: ExprId, depth: u32) -> Option<LocalId> {
        if depth > 8 {
            return None;
        }
        match self.body.expr(e).kind {
            hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Deref(base) => self.element_root(base, depth + 1),
            hir::ExprKind::Index { base, .. } | hir::ExprKind::SliceRange { base, .. } => {
                self.lent_root(base, depth + 1)
            }
            // A reference a method of the container hands out, `xs[0]` as `index_mut`,
            // `get_mut`.
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. }
                if matches!(self.body.ty(e), Ty::Ref { .. }) =>
            {
                self.lent_root(recv, depth + 1)
            }
            hir::ExprKind::Local(l)
                if !self.body.params.contains(&l)
                    && matches!(self.body.local(l).ty, Ty::Ref { .. }) =>
            {
                if let Some(from) = self.bound_from(l) {
                    return self.element_root(from, depth + 1);
                }
                // A `for` binding: an element of the container it walks, `xs` itself or
                // `xs.iter_mut()`.
                self.body.stmts.iter().find_map(|stmt| match &stmt.kind {
                    hir::StmtKind::For { bindings, subject, .. } if bindings.contains(&Some(l)) => {
                        let walked = match &self.body.expr(*subject).kind {
                            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                                *recv
                            }
                            _ => *subject,
                        };
                        self.lent_root(walked, depth + 1)
                    }
                    _ => None,
                })
            }
            _ => None,
        }
    }

    /// The local a `let` declares whose value the place `e` lends is part of: `tmp` in
    /// `&mut tmp`, and, through the references they bind, `b` in `&mut v` under
    /// `if let &mut v = b`, `u` in `&mut n.text` under `switch u { case Name(&mut n) … }`
    /// and `x` through `let r = &mut x` (T-0392). Not through an index or a pointer: an
    /// element is placed where it is stored.
    fn lent_root(&self, e: ExprId, depth: u32) -> Option<LocalId> {
        if depth > 8 {
            return None;
        }
        match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => self.lent_root(place, depth + 1),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Deref(base) => self.lent_root(base, depth + 1),
            hir::ExprKind::Local(l) if !self.body.params.contains(&l) => {
                match self.body.local(l).ty {
                    Ty::Ref { .. } => self.lent_root(self.bound_from(l)?, depth + 1),
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } => None,
                    _ => self.declared_in(l).map(|_| l),
                }
            }
            _ => None,
        }
    }

    /// What the reference local `r` was bound to: a `let`'s value, an `if let`'s operand
    /// (the handle, for a `Box`'s guarded pointer), or a `switch`'s subject for a `case`'s
    /// binding.
    fn bound_from(&self, r: LocalId) -> Option<ExprId> {
        for stmt in &self.body.stmts {
            if let hir::StmtKind::Let { local: Some(l), init: Some(init) } = stmt.kind {
                if l == r {
                    return Some(init);
                }
            }
        }
        for expr in &self.body.exprs {
            match &expr.kind {
                hir::ExprKind::IfLet { binding, operand, .. } if *binding == r => {
                    return Some(match self.body.expr(*operand).kind {
                        hir::ExprKind::Guarded { init, .. } => match &self.body.expr(init).kind {
                            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                                *recv
                            }
                            _ => return None,
                        },
                        _ => *operand,
                    });
                }
                hir::ExprKind::Switch { subject, arms, .. }
                    if arms.iter().any(|a| a.binding == Some(r)) =>
                {
                    return Some(*subject)
                }
                _ => {}
            }
        }
        None
    }

    /// Where the `Error` of `e` goes, when `e` is a fallible call whose value owns no
    /// memory, so the error is all it builds (spec §9.2, T-0617): where `{ e -> … }`'s
    /// binding goes, or nowhere, a temporary the clause drops. With `or return`, to the
    /// caller, in a loop too: it is built only as the body leaves
    /// ([`error_returned_at_once`]).
    fn error_fate(&self, e: ExprId) -> Option<(Escape, Option<(LocalId, BlockId)>)> {
        let Ty::Fallible(inner) = self.body.ty(e) else { return None };
        if keeps_allocator(self.table, self.res, inner) {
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

    /// The fields under which `held`, which [`Self::holder`] climbed to from `e`, holds
    /// `e`: those of the struct literals on the way, from `held` down, as far as the first
    /// holder of another kind, a `Box` or a tuple, whose contents are somewhere under the
    /// fields so far (T-0529).
    fn fields_within(&self, e: ExprId, held: ExprId) -> Vec<String> {
        let mut steps = Vec::new();
        let mut at = e;
        while at != held {
            let Some(Up::Expr(p)) = self.up.get(&at) else { return Vec::new() };
            steps.push(self.literal_field(*p, at));
            at = *p;
        }
        steps.into_iter().rev().map_while(|f| f).collect()
    }

    /// Whether `parent` holds `e`'s value as its own: what [`Self::holder`] climbs.
    fn holds(&self, parent: ExprId, e: ExprId) -> bool {
        holds_part(self.body, self.res, parent, e)
    }

    /// Whether `e` reads a place by value without moving it: for a copyable type, a copy.
    fn is_copy(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            hir::ExprKind::Local(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        ) && self.table.copyable(self.body.ty(e))
    }

    /// What becomes of `e`'s value, followed through whatever holds it ([`Self::holds`])
    /// and into a local a `let` moves it to: it stays where it is (borrowed, copied,
    /// assigned to, dropped with its block), it is returned, or it leaves, and why and
    /// where. A return is [`Escape::Returned`] only in a result function; elsewhere the
    /// value leaves with it. `depth` bounds following one local into the next.
    /// The field of struct literal `lit` whose value `e` is, when `lit` is one.
    fn literal_field(&self, lit: ExprId, e: ExprId) -> Option<String> {
        let hir::ExprKind::StructLit { ty, fields } = &self.body.expr(lit).kind else {
            return None;
        };
        let i = fields.iter().position(|f| *f == Some(e))?;
        Some(self.table.struct_sig(*ty)?.fields.get(i)?.name.clone())
    }

    /// The fields under which the value `top` holds the site being followed, outermost
    /// first: those of the struct literals it came up through, as long as each holds the
    /// one before and the last is `top`. Empty when it came up through none, or the chain
    /// breaks before `top`, which says only that it is somewhere in `top`.
    fn fields_to(&self, top: ExprId) -> Vec<String> {
        let chain = self.fields_up.borrow();
        let mut out = Vec::new();
        let mut want = top;
        for (field, child, lit) in chain.iter().rev() {
            if *lit != want {
                break;
            }
            out.push(field.clone());
            want = *child;
        }
        out
    }

    fn fate(&self, e: ExprId, depth: u32) -> Escape {
        self.fate_as(e, depth, self.is_copy(e))
    }

    /// [`Self::fate`], with `copy` saying whether `e` is read as a copy, which leaves the
    /// place it reads where it is. A copy site's own value is not one: it is followed as a
    /// value of its own (T-0140).
    fn fate_as(&self, e: ExprId, depth: u32, copy: bool) -> Escape {
        let span = |x: ExprId| Some(self.body.expr(x).span);
        let leaves = |why: String, at: Option<Span>| {
            if copy {
                Escape::Stays
            } else {
                Escape::Leaves((why, at))
            }
        };
        let Some(up) = self.up.get(&e) else {
            return Escape::Leaves(("used where this cannot follow it".to_owned(), span(e)));
        };
        // Lent `&mut` or given by value to a call that runs on another thread, which may
        // grow it while another thread grows this body's region (spec §22.6): the heap, as
        // for code the compiler cannot see. Lent as `&`, it is only read.
        // A copy given by value is a value of its own, and the place it was read from stays.
        // Lent `&mut`, it may be in the shared region of the block it would be in
        // (spec §22.12, D-0161): a site being proposed notes it and follows it on.
        if let Some(call) = self.parallel_call(e) {
            if !self.lent_shared_to(e, call) && !self.not_grown_by(e, call) {
                let why = ("given to a call in `parallel`".to_owned(), span(call));
                let by_value = *up == Up::Expr(call);
                if by_value && copy {
                    return Escape::Stays;
                }
                if by_value || !self.proposing.get() {
                    return Escape::Leaves(why);
                }
                self.lent_seen.set(span(call));
            }
        }
        match *up {
            Up::Stmt(s) => {
                let stmt = self.body.stmt(s);
                match &stmt.kind {
                    hir::StmtKind::Let { local: Some(y), init: Some(init) }
                        if *init == e && !copy && depth < 8 =>
                    {
                        // Moved into another local, which holds it from here on, under the
                        // fields of the literals it came up through (T-0529).
                        *self.site_under.borrow_mut() = Some(self.fields_to(e));
                        self.escape_of(*y, depth + 1)
                    }
                    hir::StmtKind::Let { local, .. } => {
                        let name =
                            local.map_or("_".to_owned(), |l| self.body.local(l).name.clone());
                        leaves(format!("moved to `{name}`"), Some(stmt.span))
                    }
                    // Each part goes to its own local, which holds it from here on (T-0146).
                    hir::StmtKind::LetTuple { locals, init }
                        if *init == e && !copy && depth < 8 =>
                    {
                        let locals: Vec<LocalId> = locals.iter().flatten().copied().collect();
                        self.escape_of_all(&locals, depth + 1)
                    }
                    hir::StmtKind::LetTuple { .. } => {
                        leaves("moved into a tuple".to_owned(), Some(stmt.span))
                    }
                    hir::StmtKind::Assign { target, .. } if *target == e => Escape::Stays,
                    // Assigned to a local of the body, which holds it from here on as a
                    // `let`'s would (T-0146).
                    hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. }
                        if *value == e && !copy && depth < 8 =>
                    {
                        match self.assigned_local(*target) {
                            Some(y) => match self.escape_of(y, depth + 1) {
                                Escape::Stays => Escape::Held(y),
                                other => other,
                            },
                            None => {
                                let name =
                                    place_name(self.res, self.body, Some(self.table), *target);
                                leaves(format!("stored in `{name}`"), Some(stmt.span))
                            }
                        }
                    }
                    hir::StmtKind::Assign { target, .. } => {
                        let name = place_name(self.res, self.body, Some(self.table), *target);
                        leaves(format!("stored in `{name}`"), Some(stmt.span))
                    }
                    // A plain part read as a block's value, `if a > b { x.score } else { 0 }`,
                    // owns nothing, so a copy and a move of it are the same bytes and it takes
                    // nothing from the place it was read from (T-0669).
                    hir::StmtKind::Expr(_)
                        if self.is_tail_value(s) && copy && self.table.plain(self.body.ty(e)) =>
                    {
                        Escape::Stays
                    }
                    // Moved out as a block's value, it goes where that value goes: the
                    // `switch`, `if` or block it is the value of, followed out as T-0334
                    // follows a site (T-0670). An arm's value is made on that arm's path
                    // only, so it is never stored as surely as an argument is.
                    hir::StmtKind::Expr(_) if self.is_tail_value(s) && !copy && depth < 8 => {
                        let block = self.stmt_block.get(&s).copied().unwrap_or(self.body.root);
                        let (top, _) = self.valued_by(e, block);
                        if top == e {
                            return Escape::Leaves(("the value of a block".to_owned(), span(e)));
                        }
                        match self.fate(top, depth + 1) {
                            Escape::Into { container, kept, call, arg, .. } => {
                                Escape::Into { container, direct: false, kept, call, arg }
                            }
                            Escape::IntoHome { recv, input, .. } => {
                                Escape::IntoHome { recv, input, direct: false }
                            }
                            // Staying means staying where it was made, which for a value
                            // moved out of its block is too short: it lives where the `let`
                            // keeping the block's value does, and anywhere else the heap.
                            Escape::Stays => match self.up.get(&top) {
                                Some(Up::Stmt(t)) => match self.body.stmt(*t).kind {
                                    hir::StmtKind::Let { local: Some(y), init: Some(i) }
                                        if i == top =>
                                    {
                                        Escape::Held(y)
                                    }
                                    _ => {
                                        Escape::Leaves(("the value of a block".to_owned(), span(e)))
                                    }
                                },
                                _ => Escape::Leaves(("the value of a block".to_owned(), span(e))),
                            },
                            other => other,
                        }
                    }
                    hir::StmtKind::Expr(_) if self.is_tail_value(s) => {
                        Escape::Leaves(("the value of a block".to_owned(), span(e)))
                    }
                    hir::StmtKind::For { shape: hir::ForShape::Consuming, .. } => {
                        Escape::Leaves(("consumed by a `for`".to_owned(), Some(stmt.span)))
                    }
                    _ => Escape::Stays,
                }
            }
            Up::Expr(p) => {
                // `move(x)` takes `x` whole, copyable or not; anything else that holds a
                // copy holds a copy, which leaves `x` where it is.
                let moved = matches!(self.body.expr(p).kind, hir::ExprKind::Move(_));
                if (moved || !copy) && self.holds(p, e) {
                    let field = self.literal_field(p, e);
                    if let Some(f) = &field {
                        self.fields_up.borrow_mut().push((f.clone(), e, p));
                    }
                    let value = self.fate(p, depth);
                    if field.is_some() {
                        self.fields_up.borrow_mut().pop();
                    }
                    // The error a failed call gives `{ e -> … }` is built where the call's
                    // result goes, so the result goes where `e` does too (T-0617).
                    if let hir::ExprKind::Or {
                        operand,
                        clause: hir::OrClause::Block { binding: Some(b), .. },
                    } = &self.body.expr(p).kind
                    {
                        if *operand == e && depth < 8 {
                            return both(value, self.escape_of(*b, depth + 1), span(p));
                        }
                    }
                    return value;
                }
                let parent = self.body.expr(p);
                match &parent.kind {
                    hir::ExprKind::Ref { .. }
                    | hir::ExprKind::Len(_)
                    | hir::ExprKind::DataPtr(_)
                    | hir::ExprKind::Deref(_)
                    | hir::ExprKind::Switch { .. }
                    | hir::ExprKind::If { .. } => Escape::Stays,
                    hir::ExprKind::Index { base, .. } | hir::ExprKind::SliceRange { base, .. }
                        if *base == e =>
                    {
                        Escape::Stays
                    }
                    // A field read follows the field: a copy of it leaves the value alone. A
                    // part moved out of a value nothing holds, `xs.push(two().a)`, takes the
                    // region with it, but what is beside the part is dropped and its memory
                    // not kept by anything: not stored as surely as the whole would be
                    // (T-0785).
                    hir::ExprKind::Field { .. } | hir::ExprKind::TupleIndex { .. } => {
                        match self.fate(p, depth) {
                            Escape::Into { container, kept, call, arg, .. } => {
                                Escape::Into { container, direct: false, kept, call, arg }
                            }
                            Escape::IntoHome { recv, input, .. } => {
                                Escape::IntoHome { recv, input, direct: false }
                            }
                            other => other,
                        }
                    }
                    hir::ExprKind::Call { callee, args } => match callee {
                        // Every Dazzle method borrows its receiver (spec §7.3).
                        Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }
                            if *recv == e =>
                        {
                            Escape::Stays
                        }
                        _ if args.iter().position(|a| *a == e).is_some_and(|i| {
                            self.staying.stays(
                                self.table,
                                self.res,
                                self.body,
                                self.module,
                                callee,
                                args,
                                i,
                            )
                        }) =>
                        {
                            Escape::Stays
                        }
                        // Not stored directly: the callee may keep another argument instead,
                        // and drop this one.
                        _ if !copy && self.result_in(callee, args, e) => self.fate(p, depth + 1),
                        _ => match self.stored_by(p, callee, args, e, depth) {
                            Some(into) if !copy => into,
                            _ => leaves(format!("passed to {}", self.call_quoted(p)), span(p)),
                        },
                    },
                    hir::ExprKind::Return(_) => {
                        // A local returned is moved, so that is never a copy, but for one
                        // returned as `x.clone()` (T-0895).
                        let moved = matches!(self.body.expr(e).kind, hir::ExprKind::Local(_))
                            && !self.body.is_clone(e);
                        if copy && !moved {
                            Escape::Stays
                        } else if self.returns_result {
                            Escape::Returned
                        } else {
                            Escape::Leaves(("returned".to_owned(), span(p)))
                        }
                    }
                    hir::ExprKind::IfLet { binding, .. } => {
                        if matches!(self.body.local(*binding).ty, Ty::Ref { .. }) {
                            Escape::Stays
                        } else {
                            leaves("taken out by `if let`".to_owned(), span(p))
                        }
                    }
                    hir::ExprKind::Or { .. } => leaves("taken out by `or`".to_owned(), span(p)),
                    hir::ExprKind::Formatted { .. } => {
                        leaves("passed to a formatting macro".to_owned(), span(p))
                    }
                    hir::ExprKind::Builtin { name, args }
                    | hir::ExprKind::Intrinsic { name, args } => {
                        let in_place = args.first() == Some(&e)
                            && matches!(name.as_str(), "construct" | "destroy" | "move_out");
                        if in_place {
                            Escape::Stays
                        } else {
                            leaves(format!("passed to `{name}`"), span(p))
                        }
                    }
                    _ => leaves("used by an operator".to_owned(), span(p)),
                }
            }
        }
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
            Refusal::Unfollowed(what) => (*what).to_owned(),
        }
    }
}
