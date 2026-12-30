//! Drops a region makes unnecessary (spec §14.6, T-0118, r90).
//!
//! When a block's region is released, everything in it goes at once, so the drop of a
//! value whose memory is all there need not run, provided all it would do is free that
//! memory. Two questions decide it, and this module answers both:
//!
//! 1. **Does the type's drop only free?** Proven per type instance, from the drop bodies
//!    themselves, never from a marker a type writes ([`Drops::only_frees`]). A drop only
//!    frees when its body does nothing but give memory back through `Allocator::free`
//!    and destroy parts whose own drops only free. `List<String>`, `HashMap<i32, i32>` and
//!    `String` do; `File` (it closes a handle), `Rc` (a count other owners see), and any
//!    drop that calls C, another function, a function value or a trait object do not. The
//!    one function value followed is `Box`'s, which is the drop of what the box was made
//!    as.
//! 2. **Is everything the value owns in the region?** Placement says where the value was
//!    built; this asks whether anything it owns can have come from elsewhere, or been put
//!    there since ([`Drops::releasable`], [`skipped_drops`]). That is a value whose parts
//!    own nothing of their own (`String`, `List<i32>`, a struct of those), built whole in
//!    the region and never replaced; or a container of values that do (`List<String>`)
//!    when everything put into it was built whole in the same region, which placement does
//!    for a value stored into a container (T-0145), and nothing could have put anything
//!    else there ([`Contents`]).
//!
//! A drop skipped wrongly would leak, not corrupt memory. Either way, when unsure, both
//! questions answer "no", which only keeps a drop.

use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, Body, BodyOwner, Callee, ExprId, Hir, LocalId, StmtId};
use dz_resolve::{Resolution, SymbolId};

use crate::placement::{
    boxes_argument, callee_owner, format_text, owner_sig, self_field, Decision, Partly, Placements,
};

/// What is known about drops, worked out once per type and kept.
pub struct Drops<'a> {
    hir: &'a Hir,
    table: &'a TypeTable,
    res: &'a Resolution,
    allocator: Option<SymbolId>,
    boxed: Option<SymbolId>,
    only_frees: Memo,
    releasable: Memo,
    sealed: RefCell<HashMap<SymbolId, bool>>,
    /// The bodies a call to a trait's method may run ([`Drops::implementations`]).
    implementations: RefCell<HashMap<BodyOwner, Option<Vec<BodyOwner>>>>,
    /// Whether a body keeps what its `&mut` parameter is lent ([`Drops::keeps_lent`]).
    lent: RefCell<HashMap<(BodyOwner, LocalId), bool>>,
    /// Each body's [`Shape`], made when [`replacing`] first asks about one of its locals.
    shapes: RefCell<HashMap<BodyOwner, std::rc::Rc<Shape>>>,
    /// Every function the program takes as a value ([`Drops::function_values`]).
    function_values: RefCell<Option<std::rc::Rc<Vec<FunctionValue>>>>,
}

/// Whether a value of `ty` holds a `Self` of the trait `t` by value: `Self` itself, or the
/// trait as the checker spells it inside its own default bodies, anywhere but behind a
/// reference, a pointer or a slice, which a value does not own.
fn holds_self(ty: &Ty, t: SymbolId) -> bool {
    match ty {
        Ty::SelfTy => true,
        Ty::Named { sym, args } => *sym == t || args.iter().any(|a| holds_self(a, t)),
        Ty::Variant(_, _, args) => args.iter().any(|a| holds_self(a, t)),
        Ty::OwnPtr { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Range(inner) => {
            holds_self(inner, t)
        }
        Ty::Array { elem, .. } => holds_self(elem, t),
        Ty::Tuple(parts) => parts.iter().any(|p| holds_self(p, t)),
        _ => false,
    }
}

/// A function taken as a value somewhere in the program: the result type of the value, and
/// the function, or `None` for a closure, whose code is not followed.
struct FunctionValue {
    ret: Ty,
    owner: Option<BodyOwner>,
}

/// Answers by type, in the order they were worked out, which [`Memo::answer`] goes back
/// to. `Ty` has no hash, so each answer is filed under its type's [`outline`], which equal
/// types share, and compared in full there: a program of a hundred modules asks about
/// thousands of types, and a list searched from the front was two thirds of what skipped
/// drops cost (T-0291).
#[derive(Default)]
struct Memo(RefCell<Answers>);

#[derive(Default)]
struct Answers {
    known: Vec<(Ty, bool)>,
    /// The indices into `known` of each outline's answers, in increasing order.
    by_outline: HashMap<u64, Vec<usize>>,
}

impl Answers {
    fn find(&self, ty: &Ty, outline: u64) -> Option<usize> {
        let at = self.by_outline.get(&outline)?;
        at.iter().copied().find(|i| self.known[*i].0 == *ty)
    }

    /// Forgets every answer from `mark` on.
    fn truncate(&mut self, mark: usize) {
        while self.known.len() > mark {
            let Some((ty, _)) = self.known.pop() else { break };
            // The last answer is the last of its outline's, the one with the largest index.
            if let Some(at) = self.by_outline.get_mut(&outline(&ty)) {
                at.pop();
            }
        }
    }
}

/// A hash of a type's shape, the same for equal types: its kind, the struct or union it
/// names, and the same of the types inside it.
fn outline(ty: &Ty) -> u64 {
    use std::hash::{Hash, Hasher};
    fn go(ty: &Ty, h: &mut std::collections::hash_map::DefaultHasher) {
        std::mem::discriminant(ty).hash(h);
        match ty {
            Ty::Named { sym, args } => {
                sym.hash(h);
                args.iter().for_each(|t| go(t, h));
            }
            Ty::Optional(t) | Ty::Fallible(t) => go(t, h),
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => {
                go(inner, h)
            }
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } => go(elem, h),
            Ty::Tuple(parts) => parts.iter().for_each(|t| go(t, h)),
            _ => {}
        }
    }
    let mut h = std::collections::hash_map::DefaultHasher::new();
    go(ty, &mut h);
    h.finish()
}

impl Memo {
    fn get(&self, ty: &Ty) -> Option<bool> {
        let known = self.0.borrow();
        known.find(ty, outline(ty)).map(|i| known.known[i].1)
    }

    fn set(&self, ty: &Ty, answer: bool) {
        let mut known = self.0.borrow_mut();
        let outline = outline(ty);
        match known.find(ty, outline) {
            Some(i) => known.known[i].1 = answer,
            None => {
                let i = known.known.len();
                known.known.push((ty.clone(), answer));
                known.by_outline.entry(outline).or_default().push(i);
            }
        }
    }

    /// The memoised answer for `ty`, or `compute`'s. While it is being computed, `ty` is
    /// taken to answer `true`, so a type reached again through itself, a tree of
    /// `Box<Expr>`, is judged by its other parts (T-0218): both questions asked here hold
    /// of a value when they hold of every part, and every value is finite, so the largest
    /// answer is the right one. When the answer is `false` after all, every answer worked
    /// out since, which may have leaned on the `true`, is forgotten and worked out again
    /// when asked; a `false` never leans on anything.
    fn answer(&self, ty: &Ty, compute: impl FnOnce() -> bool) -> bool {
        if let Some(known) = self.get(ty) {
            return known;
        }
        let mark = self.0.borrow().known.len();
        self.set(ty, true);
        let answer = compute();
        if !answer {
            self.0.borrow_mut().truncate(mark);
        }
        self.set(ty, answer);
        answer
    }
}

impl<'a> Drops<'a> {
    pub fn new(hir: &'a Hir, table: &'a TypeTable, res: &'a Resolution) -> Self {
        let boxed = res.lookup(res.prelude, "Box");
        Drops {
            hir,
            table,
            res,
            allocator: res.lookup(res.prelude, "Allocator"),
            boxed,
            only_frees: Memo::default(),
            releasable: Memo::default(),
            sealed: RefCell::default(),
            implementations: RefCell::default(),
            lent: RefCell::default(),
            shapes: RefCell::default(),
            function_values: RefCell::default(),
        }
    }

    /// Every function the program takes as a value, in any body, `std`'s included: a
    /// function or a method named as a value, and a closure. Nothing else makes one: no
    /// cast gives a function type, reflection hands out none, and an imported C function's
    /// result owns nothing.
    fn function_values(&self) -> std::rc::Rc<Vec<FunctionValue>> {
        if let Some(known) = &*self.function_values.borrow() {
            return known.clone();
        }
        let mut out = Vec::new();
        let mut queue: Vec<&Body> = self.hir.bodies().map(|(_, b)| b).collect();
        while let Some(b) = queue.pop() {
            queue.extend(b.closures.iter());
            for (i, e) in b.exprs.iter().enumerate() {
                let owner = match &e.kind {
                    hir::ExprKind::FnItem { sym, .. } => Some(BodyOwner::Fn(*sym)),
                    hir::ExprKind::MethodItem { owner, name, .. } => {
                        if self.res.symbol(*owner).kind == dz_resolve::SymbolKind::Trait {
                            Some(BodyOwner::TraitDefaults { owner: *owner, name: name.clone() })
                        } else {
                            Some(BodyOwner::Method { owner: *owner, name: name.clone() })
                        }
                    }
                    hir::ExprKind::Closure { .. } => None,
                    _ => continue,
                };
                let ret = match b.ty(ExprId(i as u32)).peeled_refs() {
                    Ty::Fn { ret, .. } => (**ret).clone(),
                    // Not a function's type: nothing is known of what calls it.
                    _ => Ty::Error,
                };
                out.push(FunctionValue { ret, owner });
            }
        }
        let out = std::rc::Rc::new(out);
        *self.function_values.borrow_mut() = Some(out.clone());
        out
    }

    /// Whether a call through a function value whose result is `ret` builds its result whole
    /// where it is placed (T-0340): every function the program takes as a value that may be
    /// this one does. One may be when its result is `ret`, or either has a type parameter. A
    /// fallible function type is left out: a function that cannot fail is converted to one
    /// by a stand-in, which is not followed.
    fn values_build_whole(&self, whole: &HashSet<BodyOwner>, ret: &Ty) -> bool {
        if matches!(ret, Ty::Fallible(_)) {
            return false;
        }
        self.function_values().iter().all(|v| {
            let may_be = v.ret == *ret || v.ret.has_params() || ret.has_params();
            !may_be || v.owner.as_ref().is_some_and(|o| self.builds_whole(whole, o, None))
        })
    }

    /// Whether a call to `owner` builds its result whole where it is placed: `owner` is one
    /// of `whole`, or, for a trait's method, every body the call may run is (T-0147). On a
    /// receiver of a concrete type that one implementation applies to, that is the one;
    /// otherwise, through a trait object or a type parameter, it is any of them.
    fn builds_whole(
        &self,
        whole: &HashSet<BodyOwner>,
        owner: &BodyOwner,
        recv: Option<&Ty>,
    ) -> bool {
        let BodyOwner::TraitDefaults { owner: t, name } = owner else {
            // A `virtual` method's call may run an override, whose body is another's.
            let dispatched = owner_sig(self.table, owner)
                .is_some_and(|s| s.dispatch != dz_ast::Dispatch::Static);
            return !dispatched && whole.contains(owner);
        };
        if let Some(one) = recv.and_then(|r| self.only_implementation(*t, name, r)) {
            return whole.contains(&one);
        }
        self.implementations(owner)
            .is_some_and(|run| !run.is_empty() && run.iter().all(|o| whole.contains(o)))
    }

    /// The body a call of the trait `t`'s method `name` on a `recv` runs, when `recv` is
    /// concrete and exactly one implementation applies to it: its own method, or the trait's
    /// default.
    fn only_implementation(&self, t: SymbolId, name: &str, recv: &Ty) -> Option<BodyOwner> {
        let recv = recv.peeled_refs();
        if recv.has_params() {
            return None;
        }
        let table = self.table;
        let mut found =
            table.impls().iter().enumerate().filter(|(_, i)| {
                i.trait_ref.trait_sym == t && table.impl_applies(i, recv).is_some()
            });
        let (imp, _) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        self.implementation(name, imp)
    }

    /// The body the implementation `imp` runs for the method `name`: its own, or the trait's
    /// default it inherits, whose copy is emitted with the trait body's placement
    /// (`Placements::inherit_defaults`, T-0340). `None` when neither has a body.
    fn implementation(&self, name: &str, imp: usize) -> Option<BodyOwner> {
        let own = BodyOwner::ImplMethod { imp: imp as u32, name: name.to_owned() };
        if self.hir.find(&own).is_some() {
            return Some(own);
        }
        // One that declares the method and has no body for it is supplied by the compiler.
        let i = self.table.impls().get(imp)?;
        if i.methods.contains_key(name) {
            return None;
        }
        let t = i.trait_ref.trait_sym;
        let default = BodyOwner::Method { owner: t, name: name.to_owned() };
        // In the trait's body a value of type `Self` is typed as the trait, which owns
        // nothing there; in the copy it is the implementer, which may. What the trait's body
        // was judged to build whole holds of the copy only if it has no such value.
        let body = self.hir.find(&default)?;
        let mut bodies = vec![body];
        while let Some(b) = bodies.pop() {
            bodies.extend(b.closures.iter());
            if (0..b.exprs.len()).any(|e| holds_self(b.ty(ExprId(e as u32)), t)) {
                return None;
            }
        }
        Some(default)
    }

    /// The bodies a call to the trait method `owner` may run, whatever the receiver: each
    /// implementation's own method, or the trait's default where an implementation has none.
    /// `None` when one of them has no body to read (an implementation the compiler supplies),
    /// since what it builds is not known. The whole program is analysed at once (§14.6), so
    /// every implementation is here.
    fn implementations(&self, owner: &BodyOwner) -> Option<Vec<BodyOwner>> {
        if let Some(known) = self.implementations.borrow().get(owner) {
            return known.clone();
        }
        let BodyOwner::TraitDefaults { owner: t, name } = owner else { return None };
        let found: Option<Vec<BodyOwner>> = self
            .table
            .impls()
            .iter()
            .enumerate()
            .filter(|(_, i)| i.trait_ref.trait_sym == *t)
            .map(|(imp, _)| self.implementation(name, imp))
            .collect();
        self.implementations.borrow_mut().insert(owner.clone(), found.clone());
        found
    }

    /// Whether `body` leaves what its parameter `param`, a `&mut`, refers to where it was
    /// built (T-0147): it never assigns it or an owning part of it, never `construct`s into,
    /// `destroy`s or moves out of one, and hands it, or `&mut` of an owning part, on only
    /// to a function that keeps it too. It may call methods on it, which keep a container's
    /// memory where it was placed (§14.6) as they do for the caller's own value, and read it.
    /// Asked only of a value [`Drops::releasable`], so none of its parts is a container of
    /// values that own memory, into which a method could put one from elsewhere.
    fn keeps_lent(&self, body: &Body, param: LocalId) -> bool {
        let key = (body.owner.clone(), param);
        if let Some(&known) = self.lent.borrow().get(&key) {
            return known;
        }
        // Only the outermost answer is kept: one found inside it may have leaned on a body
        // being followed, taken meanwhile to keep what it is lent.
        let answer = self.keeps_lent_in(body, param, &mut Vec::new());
        self.lent.borrow_mut().insert(key, answer);
        answer
    }

    fn keeps_lent_in(
        &self,
        body: &Body,
        param: LocalId,
        visiting: &mut Vec<(BodyOwner, LocalId)>,
    ) -> bool {
        // Met again through a call to itself: a replacement happens in some body, at some
        // depth of calls, and that body's own walk finds it.
        if visiting.iter().any(|(o, p)| *o == body.owner && *p == param) {
            return true;
        }
        visiting.push((body.owner.clone(), param));
        let parent = parents(body);
        let answer = (0..body.exprs.len() as u32)
            .map(ExprId)
            .filter(|e| matches!(body.expr(*e).kind, hir::ExprKind::Local(l) if l == param))
            .all(|u| self.use_keeps(body, &parent, u, visiting));
        visiting.pop();
        answer
    }

    /// One use `u` of a lent `&mut` parameter, for [`Self::keeps_lent`].
    fn use_keeps(
        &self,
        body: &Body,
        parent: &HashMap<ExprId, ExprId>,
        u: ExprId,
        visiting: &mut Vec<(BodyOwner, LocalId)>,
    ) -> bool {
        use hir::ExprKind as K;
        let table = self.table;
        let top = climb_place(body, parent, u);
        // What the place is, through the reference: assigning the parameter writes what it
        // refers to (§5.2).
        let owning = |e: ExprId| self.owns(body.ty(e).peeled_refs());
        let Some(&p) = parent.get(&top) else {
            // The root of a statement: assigned, a loop's subject, bound by a `let`.
            for s in (0..body.stmts.len() as u32).map(StmtId) {
                match body.stmt(s).kind {
                    hir::StmtKind::Assign { target, .. } if target == top => return !owning(top),
                    // `for x in xs`: what it walks is the elements, which own nothing in a
                    // value that is releasable.
                    hir::StmtKind::For { subject, .. } if subject == top => return true,
                    _ => {}
                }
            }
            return !writes_through(table, body.ty(top));
        };
        match &body.expr(p).kind {
            // A method keeps a container's memory where it was placed, and a struct's own
            // methods are sealed; what it hands back must not reach an owning part.
            K::Call {
                callee: Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. },
                ..
            } if *recv == top => !(writes_through(table, body.ty(p)) && owning(p)),
            // The parameter itself, handed on: followed into the callee.
            K::Call { callee, args } if top == u => match args.iter().position(|a| *a == top) {
                Some(i) => self
                    .lent_to(callee, i)
                    .is_some_and(|(b, param)| self.keeps_lent_in(b, param, visiting)),
                None => !writes_through(table, body.ty(top)),
            },
            K::Ref { mutable: false, .. } => true,
            K::Ref { mutable: true, .. } => {
                if !owning(top) {
                    return true;
                }
                self.lent_by(body, parent, p)
                    .is_some_and(|(b, param)| self.keeps_lent_in(b, param, visiting))
            }
            K::Builtin { name, args } | K::Intrinsic { name, args }
                if matches!(name.as_str(), "construct" | "destroy" | "move_out")
                    && args.first() == Some(&top) =>
            {
                false
            }
            K::Move(_) => false,
            _ => {
                !writes_through(table, body.ty(top))
                    && !writes_through(table, body.ty(p))
                    && aliases(body, p, top).all(|l| self.keeps_lent_in(body, l, visiting))
            }
        }
    }

    /// Whether the `&mut` bindings of the `if let` or `switch` `p` on `top`, a place that owns
    /// memory, leave it where it was built (T-0834), as [`Self::keeps_lent`] says of a parameter.
    /// Asked of parts that are each [`Self::releasable`], or own nothing.
    fn aliases_keep(&self, body: &Body, p: ExprId, top: ExprId) -> bool {
        let held = |ty: &Ty| match ty {
            Ty::Variant(owner, index, args) => match self.table.get(*owner) {
                Some(ItemSig::Union { variants, .. }) => variants
                    .get(*index)
                    .map(|v| self.table.payload_types(*owner, args, v))
                    .unwrap_or_default(),
                _ => Vec::new(),
            },
            other => vec![other.clone()],
        };
        aliases(body, p, top).all(|l| {
            held(body.local(l).ty.peeled_refs()).iter().all(|t| !self.owns(t) || self.releasable(t))
                && self.keeps_lent(body, l)
        })
    }

    /// The body and parameter a `&mut` taken by `r` is lent to: `r` is an argument of a
    /// direct call ([`Self::lent_to`]).
    fn lent_by(
        &self,
        body: &Body,
        parent: &HashMap<ExprId, ExprId>,
        r: ExprId,
    ) -> Option<(&'a Body, LocalId)> {
        let hir::ExprKind::Call { callee, args } = &body.expr(*parent.get(&r)?).kind else {
            return None;
        };
        self.lent_to(callee, args.iter().position(|a| *a == r)?)
    }

    /// The body and parameter of `callee` that its argument `index`, a `&mut`, is lent to:
    /// a function or a method whose body is the one that runs, not a trait's or a `virtual`
    /// one, with a `&mut` parameter there.
    fn lent_to(&self, callee: &Callee, index: usize) -> Option<(&'a Body, LocalId)> {
        let (_, owner) = callee_owner(self.res, callee)?;
        if matches!(owner, BodyOwner::TraitDefaults { .. }) {
            return None;
        }
        let sig = owner_sig(self.table, &owner)?;
        if sig.dispatch != dz_ast::Dispatch::Static {
            return None;
        }
        let callee_body = self.hir.find(&owner)?;
        let offset = callee_body.params.len().checked_sub(sig.params.len())?;
        let param = *callee_body.params.get(index + offset)?;
        matches!(callee_body.local(param).ty, Ty::Ref { mutable: true, .. })
            .then_some((callee_body, param))
    }

    /// The [`Shape`] of `body`, one of the program's.
    fn shape(&self, body: &Body) -> std::rc::Rc<Shape> {
        if let Some(known) = self.shapes.borrow().get(&body.owner) {
            return known.clone();
        }
        let shape = std::rc::Rc::new(Shape::of(body));
        self.shapes.borrow_mut().insert(body.owner.clone(), shape.clone());
        shape
    }

    /// Whether a value of `ty` owns something its drop gives back: what `needs_drop` says,
    /// and an optional or fallible value of such a type too.
    fn owns(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Optional(inner) | Ty::Fallible(inner) => self.owns(inner),
            _ => self.table.needs_drop(ty),
        }
    }

    /// Whether dropping a value of `ty` does nothing but free memory it owns (r90): its own
    /// drop, its bases' and its parts' all only free. A type with no drop at all does. A
    /// type parameter does not, since it could be anything; nor does a C++ class.
    pub fn only_frees(&self, ty: &Ty) -> bool {
        if !self.owns(ty) {
            return true;
        }
        self.only_frees.answer(ty, || self.only_frees_now(ty))
    }

    fn only_frees_now(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Optional(inner) | Ty::Fallible(inner) => self.only_frees(inner),
            Ty::Array { elem, .. } => self.only_frees(elem),
            Ty::Tuple(parts) => parts.iter().all(|t| self.only_frees(t)),
            Ty::Named { sym, args } if !ty.has_params() => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    if s.opaque || s.cpp_owned {
                        return false;
                    }
                    // A base's drop runs as part of this one, after it (spec §7.3).
                    for b in self.table.with_bases(*sym) {
                        if self.table.struct_sig(b).is_some_and(|s| s.drop.is_some()) {
                            let b_args = if b == *sym {
                                args.clone()
                            } else {
                                self.table.args_as(*sym, args, b)
                            };
                            if !self.drop_only_frees(b, &b_args) {
                                return false;
                            }
                        }
                    }
                    self.table.field_types(*sym, args, &s.fields).iter().all(|t| self.only_frees(t))
                }
                Some(ItemSig::Union { variants, .. }) => variants.iter().all(|v| {
                    self.table.payload_types(*sym, args, v).iter().all(|t| self.only_frees(t))
                }),
                _ => false,
            },
            _ => false,
        }
    }

    /// Whether `sym`'s own `drop`, as the instance `args` sees it, only frees.
    fn drop_only_frees(&self, sym: SymbolId, args: &[Ty]) -> bool {
        let Some(body) = self.hir.find(&BodyOwner::Drop(sym)) else { return false };
        let self_ty = Ty::Named { sym, args: args.to_vec() };
        let map = self
            .table
            .drop_impl(sym)
            .and_then(|i| self.table.impl_applies(&self.table.impls()[i], &self_ty))
            .unwrap_or_default();
        let body = hir::map_body_types(body, |t| self.table.subst_with(t, &map, Some(&self_ty)));
        Frees { d: self, body: &body }.block(body.root)
    }

    /// Whether destroying a value seen as a `T`, through a pointer, only frees: `T`'s drop,
    /// or, when `T` has a vtable, that of any struct deriving from `T`, since the drop is
    /// virtual and a `Box<Button>` moves into a `Box<UiElement>` (spec §14.5, D-0104). A `T`
    /// with no vtable is destroyed as a `T`, and only a `T` is in a `Box<T>` of one (DZ0588).
    fn dyn_only_frees(&self, t: &Ty) -> bool {
        if !self.only_frees(t) {
            return false;
        }
        let Ty::Named { sym: base, .. } = t else { return true };
        if !self.table.struct_sig(*base).is_some_and(|s| s.polymorphic) {
            return true;
        }
        !self.res.symbols.iter().enumerate().any(|(i, s)| {
            let sym = SymbolId(i as u32);
            s.kind == dz_resolve::SymbolKind::Struct
                && sym != *base
                && self.table.with_bases(sym).contains(base)
        })
    }

    /// A container: a struct with a drop of its own that only frees, no base, and nothing in
    /// its fields or type arguments that owns anything. What it owns is memory it took
    /// from where it was placed, the contract §14.6 gives a container reading
    /// `#placement`: `List<i32>`, `HashMap<i32, i32>`, `List<u8>`.
    fn leaf(&self, ty: &Ty) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        let Some(s) = self.table.struct_sig(*sym) else { return false };
        s.drop.is_some()
            && s.base.is_none()
            && args.iter().all(|t| !self.owns(t))
            && self.table.field_types(*sym, args, &s.fields).iter().all(|t| !self.owns(t))
            && self.only_frees(ty)
    }

    /// Whether everything a value of `ty` owns lives where the value was built, for as long
    /// as nothing outside the type replaces its parts: a container ([`Self::leaf`]), or a
    /// struct with no drop of its own whose owning fields are such values, private, and
    /// never replaced by its own methods ([`Self::sealed`]). A type that owns nothing has
    /// no drop to skip, so it is not.
    pub fn releasable(&self, ty: &Ty) -> bool {
        if ty.has_params() || !self.owns(ty) || !self.only_frees(ty) {
            return false;
        }
        self.releasable
            .answer(ty, || self.leaf(ty) || self.composite(ty) || self.union(ty) || self.boxed(ty))
    }

    /// A union whose owning payloads are each releasable, and whose own methods replace
    /// neither `self` nor a payload ([`Self::sealed`]): its drop drops the variant it holds,
    /// and nothing else (T-0218).
    fn union(&self, ty: &Ty) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) else { return false };
        variants.iter().all(|v| {
            self.table
                .payload_types(*sym, args, v)
                .iter()
                .all(|t| !self.owns(t) || self.releasable(t))
        }) && self.sealed(*sym)
    }

    /// A `Box<T>` of a `T` that owns nothing or is releasable, and that no struct derives
    /// from when `T` has a vtable: its allocation is from where it was placed, and what it
    /// holds is what it was given, which [`Whole`] checks at the `Box(…)` that made it
    /// (T-0218). A `T` with a vtable that something derives from could hold the derived
    /// value, whose own parts are not `T`'s, so that keeps its drop.
    fn boxed(&self, ty: &Ty) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        if Some(*sym) != self.boxed {
            return false;
        }
        let [inner] = args.as_slice() else { return false };
        (!self.owns(inner) || self.releasable(inner)) && self.dyn_only_frees(inner)
    }

    /// Whether a value of `ty` holds a union or a `Box` among the parts it owns: one whose
    /// parts can be replaced through a `&mut` reaching inside, a `switch`'s `&mut` binding or
    /// a `Box`'s contents, which [`replaced`] does not follow, so [`skipped_drops`] skips
    /// its drop only for a local that is not `mut` (T-0218).
    fn reaches_inside(&self, ty: &Ty) -> bool {
        fn walk(d: &Drops<'_>, ty: &Ty, seen: &mut Vec<Ty>) -> bool {
            if !d.owns(ty) || seen.contains(ty) {
                return false;
            }
            seen.push(ty.clone());
            match ty {
                Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                    walk(d, inner, seen)
                }
                Ty::Tuple(parts) => parts.iter().any(|t| walk(d, t, seen)),
                Ty::Named { sym, args } => {
                    if Some(*sym) == d.boxed {
                        return true;
                    }
                    match d.table.get(*sym) {
                        Some(ItemSig::Union { .. }) => true,
                        Some(ItemSig::Struct(s)) => {
                            let fields = d.table.field_types(*sym, args, &s.fields);
                            fields.iter().chain(args).any(|t| walk(d, t, seen))
                        }
                        _ => false,
                    }
                }
                _ => false,
            }
        }
        walk(self, ty, &mut Vec::new())
    }

    /// A container of values that own memory: a struct with a drop of its own that only
    /// frees, no base, fields that own nothing, and type arguments, at least one owning,
    /// each [`Self::releasable`] (`List<String>`, `HashMap<i32, String>`). Its own memory is
    /// where it was placed, as for [`Self::leaf`]; whether its elements are there too
    /// depends on what was put into it, which [`skipped_drops`] asks of each local (T-0145).
    fn holder(&self, ty: &Ty) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        let Some(s) = self.table.struct_sig(*sym) else { return false };
        !ty.has_params()
            && s.drop.is_some()
            && s.base.is_none()
            && args.iter().any(|t| self.owns(t))
            && args.iter().all(|t| !self.owns(t) || self.releasable(t))
            && self.table.field_types(*sym, args, &s.fields).iter().all(|t| !self.owns(t))
            && self.only_frees(ty)
    }

    fn composite(&self, ty: &Ty) -> bool {
        let Ty::Named { sym, args } = ty else { return false };
        let Some(s) = self.table.struct_sig(*sym) else { return false };
        if s.drop.is_some() || s.base.is_some() || s.opaque || s.cpp_owned || s.is_union {
            return false;
        }
        // A `pub` field may be written from outside the type too, but only through a value
        // its caller holds: [`skipped_drops`] refuses a local any of whose owning parts is
        // assigned or handed on as `&mut`.
        let types = self.table.field_types(*sym, args, &s.fields);
        types.iter().all(|t| !self.owns(t) || self.releasable(t)) && self.sealed(*sym)
    }

    /// Whether no method of `sym`'s own, of an implementation for it, or a default one it
    /// inherits from a trait, replaces an owning field of `self` or `self` itself: an
    /// assignment to one, a `&mut` taken of one to hand on, or `construct` into one. Its
    /// constructors build those fields, and its copy runs only on a value being made.
    fn sealed(&self, sym: SymbolId) -> bool {
        if let Some(&known) = self.sealed.borrow().get(&sym) {
            return known;
        }
        let impls: Vec<usize> = (0..self.table.impls().len())
            .filter(|i| {
                matches!(&self.table.impls()[*i].self_ty, Ty::Named { sym: s, .. } if *s == sym)
            })
            .collect();
        let traits: HashSet<SymbolId> =
            impls.iter().map(|i| self.table.impls()[*i].trait_ref.trait_sym).collect();
        let ours = |owner: &BodyOwner| match owner {
            BodyOwner::Method { owner, .. } => *owner == sym,
            BodyOwner::ImplMethod { imp, .. } => impls.contains(&(*imp as usize)),
            BodyOwner::TraitDefaults { owner, .. } => traits.contains(owner),
            _ => false,
        };
        let answer =
            self.hir.bodies().filter(|(_, b)| ours(&b.owner)).all(|(_, b)| !replaces_self(self, b));
        self.sealed.borrow_mut().insert(sym, answer);
        answer
    }
}

/// Whether a method body may replace an owning part of `self`, or `self` itself.
fn replaces_self(d: &Drops<'_>, body: &Body) -> bool {
    let is_self = |e: ExprId| match body.expr(e).kind {
        hir::ExprKind::Local(l) => body.local(l).name == "self",
        hir::ExprKind::Deref(inner) => {
            matches!(body.expr(inner).kind, hir::ExprKind::Local(l) if body.local(l).name == "self")
        }
        _ => false,
    };
    // `self` as a whole counts whatever its type says: in a trait's default it is `Self`.
    let owning = |e: ExprId| is_self(e) || (self_field(body, e) && d.owns(body.ty(e)));
    let stmts = (0..body.stmts.len() as u32).map(StmtId);
    let assigned = stmts.into_iter().any(
        |s| matches!(body.stmt(s).kind, hir::StmtKind::Assign { target, .. } if owning(target)),
    );
    let handed = (0..body.exprs.len() as u32).map(ExprId).any(|e| match &body.expr(e).kind {
        hir::ExprKind::Ref { mutable: true, place, .. } => owning(*place),
        hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args } => {
            matches!(name.as_str(), "construct" | "destroy" | "move_out")
                && args.first().is_some_and(|a| owning(*a))
        }
        hir::ExprKind::IfLet { operand: at, .. } | hir::ExprKind::Switch { subject: at, .. } => {
            owning(*at) && !aliases(body, e, *at).all(|l| d.keeps_lent(body, l))
        }
        _ => false,
    });
    assigned || handed
}

/// The walk over one drop body, instance-substituted, that proves it only frees.
struct Frees<'d, 'a> {
    d: &'d Drops<'a>,
    body: &'d Body,
}

impl Frees<'_, '_> {
    fn block(&self, b: BlockId) -> bool {
        self.body.block(b).stmts.iter().all(|s| self.stmt(*s))
    }

    fn stmt(&self, s: StmtId) -> bool {
        match &self.body.stmt(s).kind {
            hir::StmtKind::Let { init, .. } => init.is_none_or(|e| self.expr(e)),
            hir::StmtKind::LetTuple { init, .. } => self.expr(*init),
            // Writing a local, or a field of the value being dropped, is gone with it.
            // Writing through a pointer is not: it may be memory someone else sees.
            hir::StmtKind::Assign { target, value, .. } => {
                let local = matches!(self.body.expr(*target).kind,
                    hir::ExprKind::Local(l) if self.body.local(l).name != "self");
                (local || self_field(self.body, *target)) && self.expr(*value)
            }
            hir::StmtKind::Expr(e) => self.expr(*e),
            hir::StmtKind::While { cond, body, .. } => self.expr(*cond) && self.block(*body),
            // A count, `for i in 0..n`, and nothing that calls an iterator.
            hir::StmtKind::For { subject, body, shape, .. } => {
                *shape == hir::ForShape::Single
                    && matches!(self.body.expr(*subject).kind, hir::ExprKind::Range { .. })
                    && self.expr(*subject)
                    && self.block(*body)
            }
            hir::StmtKind::Defer(inner) => self.stmt(*inner),
            hir::StmtKind::Item(_) => true,
            // Threads are more than giving memory back.
            hir::StmtKind::Parallel { .. } | hir::StmtKind::Error => false,
        }
    }

    fn expr(&self, e: ExprId) -> bool {
        use hir::ExprKind as K;
        let all = |xs: &[ExprId]| xs.iter().all(|x| self.expr(*x));
        match &self.body.expr(e).kind {
            K::Int(_)
            | K::Float(_)
            | K::Bool(_)
            | K::Char(_)
            | K::Str(_)
            | K::Null
            | K::NoneOpt
            | K::Local(_)
            | K::Const(_)
            | K::Static(_)
            | K::AssocConst { .. }
            | K::FnItem { .. }
            | K::MethodItem { .. }
            | K::EnumVariant { .. }
            | K::TypeQuery { .. }
            | K::DefaultArg(_)
            | K::Defaults
            | K::SpreadRest { .. }
            | K::FieldIndex(_)
            | K::FieldName(_)
            | K::Break(_)
            | K::Continue(_) => true,
            // Which fields there are, and what is done to each, only an instance knows.
            K::Fields { .. } => false,
            K::Field { base, .. }
            | K::TupleIndex { base, .. }
            | K::Deref(base)
            | K::Len(base)
            | K::DataPtr(base)
            | K::Ref { place: base, .. }
            | K::Unary { operand: base, .. }
            | K::Cast { operand: base, .. } => self.expr(*base),
            K::Index { base, index } => self.expr(*base) && self.expr(*index),
            K::SliceRange { base, start, end } => {
                self.expr(*base) && [start, end].into_iter().flatten().all(|x| self.expr(*x))
            }
            K::Binary { lhs, rhs, .. } => self.expr(*lhs) && self.expr(*rhs),
            K::Range { start, end, .. } => {
                [start, end].into_iter().flatten().all(|x| self.expr(*x))
            }
            // A value made here is dropped here, so its own drop must only free; moving a
            // part out drops it the same way.
            K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
                self.d.only_frees(self.body.ty(e)) && fields.iter().flatten().all(|x| self.expr(*x))
            }
            K::Tuple(parts) | K::ArrayLit(parts) => {
                self.d.only_frees(self.body.ty(e)) && all(parts)
            }
            K::Closure { env, .. } => all(env),
            K::Move(inner) | K::Spread { base: inner, .. } => {
                self.d.only_frees(self.body.ty(e)) && self.expr(*inner)
            }
            K::Expand { over, pattern, .. } => {
                let over = over.iter().all(|o| self.expr(*o));
                self.d.only_frees(self.body.ty(e)) && over && self.expr(*pattern)
            }
            K::Expanded(copies) => all(copies),
            K::Block(b) => self.block(*b),
            K::If { cond, then, else_branch } => match self.fold(*cond) {
                Some(true) => self.block(*then),
                Some(false) => else_branch.is_none_or(|b| self.block(b)),
                None => {
                    self.expr(*cond)
                        && self.block(*then)
                        && else_branch.is_none_or(|b| self.block(b))
                }
            },
            K::IfLet { binding, operand, then, else_branch } => {
                self.d.only_frees(&self.body.local(*binding).ty)
                    && self.expr(*operand)
                    && self.block(*then)
                    && else_branch.is_none_or(|b| self.block(b))
            }
            K::Or { operand, clause } => {
                self.expr(*operand)
                    && match clause {
                        hir::OrClause::Value(v) => self.expr(*v),
                        hir::OrClause::Block { body, .. } => self.block(*body),
                        hir::OrClause::Ignore | hir::OrClause::Unreachable => true,
                    }
            }
            K::Return(v) => v.is_none_or(|v| self.expr(v)),
            K::Call { callee, args } => all(args) && self.call(callee),
            K::Builtin { name, args } | K::Intrinsic { name, args } => match name.as_str() {
                // Through a pointer, as `Box`'s drop does: a virtual drop may be a derived
                // type's.
                "destroy" => {
                    args.len() == 1 && self.d.dyn_only_frees(self.body.ty(args[0])) && all(args)
                }
                "sizeof" | "alignof" | "dyn_sizeof" | "dyn_alignof" => all(args),
                _ => false,
            },
            // A handle's guard is a strong count; formatting writes somewhere; a `switch`
            // is not met in a drop that only frees, so it is not followed.
            K::Guarded { .. }
            | K::Formatted { .. }
            | K::Switch { .. }
            | K::Reflect { .. }
            | K::Error => false,
        }
    }

    /// The one call a drop that only frees makes: `Allocator::free`, through the allocator
    /// it was placed in.
    fn call(&self, callee: &Callee) -> bool {
        match callee {
            Callee::Method { recv, owner, name, .. } => {
                Some(*owner) == self.d.allocator && name == "free" && self.expr(*recv)
            }
            _ => false,
        }
    }

    /// An `if` condition made only of type questions, answered for this instance, so the
    /// branch it never takes is not followed (spec §8.3): `!T::is_trivially_copyable`.
    fn fold(&self, e: ExprId) -> Option<bool> {
        use hir::ExprKind as K;
        match &self.body.expr(e).kind {
            K::Bool(b) => Some(*b),
            K::TypeQuery { ty, query } if !ty.has_params() => match query {
                hir::TypeQuery::IsTriviallyCopyable => Some(self.d.table.trivially_copyable(ty)),
                hir::TypeQuery::IsRelocatable => Some(self.d.table.relocatable(ty)),
                hir::TypeQuery::IsCopyable => Some(self.d.table.copyable(ty)),
                hir::TypeQuery::HasDrop => Some(self.d.table.needs_drop(ty)),
                _ => None,
            },
            K::Unary { op: dz_ast::UnaryOp::Not, operand } => self.fold(*operand).map(|b| !b),
            K::Binary { op: dz_ast::BinaryOp::And, lhs, rhs } => {
                Some(self.fold(*lhs)? && self.fold(*rhs)?)
            }
            K::Binary { op: dz_ast::BinaryOp::Or, lhs, rhs } => {
                Some(self.fold(*lhs)? || self.fold(*rhs)?)
            }
            _ => None,
        }
    }
}

/// Which locals of each body are dropped by their region's release rather than by their
/// drop, recorded on the body's placement with the sites they hold (spec §14.6, T-0118).
///
/// A local `x` qualifies when:
///
/// - `let x = …` builds it whole in its block's region: its value is a site placed there
///   whose callee builds everything it owns in its placement ([`whole_functions`]), a
///   `format!` whose text is such a site, or a struct literal whose owning fields are such
///   sites;
/// - its type is concrete and [`Drops::releasable`];
/// - nothing in the body replaces it or an owning part of it: no assignment, no `&mut`
///   handed on (the receiver of its own methods aside), no `construct` into it.
///
/// With `partly`, only the bodies it places are asked about, and a function whose body is
/// not placed builds whole as the last build found (T-0291).
pub fn skipped_drops(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    placements: &mut Placements,
    partly: Option<&Partly<'_>>,
) {
    let d = Drops::new(hir, table, res);
    let whole = whole_functions(hir, table, placements, &d, partly);
    let adders = foreign_adders(hir, table, res, placements.staying());
    for (_, body) in hir.bodies() {
        let Some(placed) = placements.body(&body.owner) else { continue };
        let decision: HashMap<ExprId, &Decision> =
            placed.sites.iter().map(|s| (s.call, &s.decision)).collect();
        let mut skipped = Vec::new();
        let mut sites = Vec::new();
        let mut per_instance = Vec::new();
        let mut instance_sites = Vec::new();
        for s in (0..body.stmts.len() as u32).map(StmtId) {
            // A `let`, or a tuple `let` of the parts of one value (T-0218):
            // `let (name, tree) = parser.statement() or { … }`.
            let (bound, init): (Vec<LocalId>, ExprId) = match &body.stmt(s).kind {
                hir::StmtKind::Let { local: Some(x), init: Some(init) } => (vec![*x], *init),
                hir::StmtKind::LetTuple { locals, init } => {
                    (locals.iter().flatten().copied().collect(), *init)
                }
                _ => continue,
            };
            let mut held = Vec::new();
            if !built_in_region(&d, body, &decision, &whole, init, None, &mut held) {
                continue;
            }
            for x in bound {
                if replaced(&d, body, x) {
                    continue;
                }
                let ty = &body.local(x).ty;
                // In a generic body, `let tmp = List<T>()`: one body is placed for every
                // instance, but whether the region frees the value whole depends on `T`,
                // which the instance's code knows ([`instance_skips_drop`]). What is asked
                // here holds of every instance: a part whose type has a parameter is taken
                // to own memory, so it had to be built whole or never replaced too.
                if ty.has_params() {
                    per_instance.push(x);
                    instance_sites.extend(held.iter().copied());
                    continue;
                }
                // A union's payload or a `Box`'s contents can be replaced through a `&mut`
                // that `replaced` does not see, so such a value must be in a local nothing can
                // take `&mut` of.
                if d.reaches_inside(ty) && body.local(x).mutable {
                    continue;
                }
                let region = held.first().and_then(|e| match decision.get(e) {
                    Some(Decision::Region { block, .. }) => Some(*block),
                    _ => None,
                });
                // A container of values that own memory, `List<String>`, when everything put
                // into it was built whole in the same region (T-0145).
                let filled = |block| {
                    let staying = placements.staying();
                    let cx = Contents {
                        d: &d,
                        body,
                        decision: &decision,
                        whole: &whole,
                        adders: &adders,
                        staying,
                        block,
                    };
                    cx.whole_inside(x)
                };
                if d.releasable(ty) || (d.holder(ty) && region.is_some_and(filled)) {
                    skipped.push(x);
                    sites.extend(held.iter().copied());
                }
            }
        }
        if !skipped.is_empty() {
            placements.mark_skipped(&body.owner, skipped, &sites);
        }
        if !per_instance.is_empty() {
            placements.mark_skipped_per_instance(&body.owner, per_instance, &instance_sites);
        }
    }
    placements.whole = whole;
    placements.adders = adders;
}

/// Whether `owner` is one a call can build its result in, and so one [`whole_functions`]
/// asks about.
fn result_candidate(placements: &Placements, owner: &BodyOwner) -> bool {
    // A `copy` takes a placement too (T-0140), but no call reaches it by name: a copy is
    // never built here, which keeps a copy's drop.
    (placements.takes_result(owner) && !matches!(owner, BodyOwner::Copy(_)))
        || matches!(owner, BodyOwner::Ctor { .. })
}

/// What placing another body reads of the bodies `of` (T-0291): whether each
/// function among them builds its result whole, whether each keeps what each of its `&mut`
/// parameters is lent, and, for each type whose `drop`, constructors or methods are among
/// them, whether its drop only frees, whether a region may release it, and whether its
/// methods leave its owning fields alone. One line each, sorted.
///
/// A body not placed reads of the others only these and [`shared_answers`], besides
/// signatures. So when the bodies an edit changed answer as they did, and nothing shared
/// changed, every body that was not placed again would be placed as it was: by induction
/// on what each answer reads, and, for `whole_functions`' greatest fixpoint, because the
/// largest set closed under its rules with the edited bodies' answers held fixed is the
/// same set on both sides.
pub fn answers(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    placements: &Placements,
    of: &[&Body],
) -> Vec<String> {
    let d = Drops::new(hir, table, res);
    let mut out = Vec::new();
    let mut types: HashSet<SymbolId> = HashSet::new();
    for body in of {
        let owner = &body.owner;
        if result_candidate(placements, owner) {
            out.push(format!("whole {owner:?} {}", placements.whole.contains(owner)));
        }
        for &p in &body.params {
            if matches!(body.local(p).ty, Ty::Ref { mutable: true, .. }) {
                out.push(format!("lent {owner:?} {p:?} {}", d.keeps_lent(body, p)));
            }
        }
        if let BodyOwner::Drop(sym)
        | BodyOwner::Copy(sym)
        | BodyOwner::Ctor { owner: sym, .. }
        | BodyOwner::Method { owner: sym, .. } = owner
        {
            if !table.is_generic(*sym) && res.symbol(*sym).kind != dz_resolve::SymbolKind::Trait {
                types.insert(*sym);
            }
        }
    }
    for sym in types {
        let ty = Ty::Named { sym, args: Vec::new() };
        let (frees, releasable, sealed) = (d.only_frees(&ty), d.releasable(&ty), d.sealed(sym));
        out.push(format!("type {sym:?} {frees} {releasable} {sealed}"));
    }
    out.sort();
    out
}

/// What placing one body reads of the others that is worked out from every body each build,
/// placed or not (T-0291): the functions that take a placement, the parameters that stay in
/// a call or are stored, the fields that keep an arena, the methods that may put a value
/// they were not given into `self`, and every function taken as a value. One line each,
/// sorted. When these are as they were, a body not placed again reads what it read before
/// ([`answers`]).
pub fn shared_answers(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    placements: &Placements,
) -> Vec<String> {
    let d = Drops::new(hir, table, res);
    let mut out = placements.shared();
    out.extend(placements.adders.iter().map(|o| format!("adds {o:?}")));
    out.extend(d.function_values().iter().map(|v| format!("value {:?} {:?}", v.ret, v.owner)));
    out.sort();
    out
}

/// What the C of `std`'s own functions, and of the instances they reach, reads that a program
/// could make otherwise (T-1578): what placement decided for `std`'s bodies, which of its
/// functions take a placement, which of its fields keep an arena, and, for each of its types,
/// whether its methods leave its owning fields alone, which an implementation the program
/// writes for it counts in, and whether the program inherits it. One line each, sorted. Two
/// programs that answer the same are given the same C for `std`.
pub fn std_answers(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    placements: &Placements,
) -> Vec<String> {
    let files = crate::prelude_files(res);
    let of_std = |s: SymbolId| res.symbol(s).module == res.prelude;
    let bodies: Vec<&Body> =
        hir.bodies().map(|(_, b)| b).filter(|b| files.contains(&b.file)).collect();
    let mut out = answers(hir, table, res, placements, &bodies);
    for b in &bodies {
        if let Some(p) = placements.body(&b.owner) {
            out.push(format!("placed {:?} {}", b.owner, p.fingerprint()));
        }
    }
    out.extend(placements.results_of(|owner| match owner {
        BodyOwner::ImplMethod { imp, .. } => {
            table.impls().get(*imp as usize).is_some_and(|i| files.contains(&i.file))
        }
        BodyOwner::Fn(s)
        | BodyOwner::Method { owner: s, .. }
        | BodyOwner::Ctor { owner: s, .. }
        | BodyOwner::TraitDefaults { owner: s, .. } => of_std(*s),
        _ => false,
    }));
    let d = Drops::new(hir, table, res);
    for (i, s) in res.symbols.iter().enumerate() {
        let sym = SymbolId(i as u32);
        // A struct of `std` the program inherits is laid out for what follows it, and dropped
        // as what it may be.
        if let Some(base) = table.struct_sig(sym).and_then(|s| s.base) {
            if of_std(base) && !of_std(sym) {
                out.push(format!("inherited {base:?}"));
            }
        }
        if !of_std(sym) {
            continue;
        }
        if matches!(table.get(sym), Some(ItemSig::Struct(_) | ItemSig::Union { .. })) {
            out.push(format!("sealed {} {}", s.name, d.sealed(sym)));
        }
        let arenas = placements.arenas().of(sym);
        if !arenas.is_empty() {
            let fields: Vec<usize> = arenas.iter().map(|f| f.index).collect();
            out.push(format!("arenas {} {fields:?}", s.name));
        }
    }
    out.sort();
    out.dedup();
    out
}

/// Whether `local`, which [`skipped_drops`] found built whole in its region and never
/// replaced in a generic body, has its drop skipped in the instance `body`, a copy of that
/// body with every type made concrete (T-0147): its type there is [`Drops::releasable`],
/// and nothing can reach inside it through a `&mut`, as [`skipped_drops`] asks of a
/// concrete one. `List<T>` at `T = i32` is; at `T = String` it is a container of values
/// that own memory, whose contents a generic body does not follow, so its drop runs.
pub fn instance_skips_drop(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    body: &Body,
    local: LocalId,
) -> bool {
    let d = Drops::new(hir, table, res);
    let l = body.local(local);
    !(d.reaches_inside(&l.ty) && l.mutable) && d.releasable(&l.ty)
}

/// Whether `e` builds everything it owns in one region, the same for every site in it, and
/// which sites those are.
fn built_in_region(
    d: &Drops<'_>,
    body: &Body,
    decision: &HashMap<ExprId, &Decision>,
    whole: &HashSet<BodyOwner>,
    e: ExprId,
    region: Option<BlockId>,
    held: &mut Vec<ExprId>,
) -> bool {
    let mut w = Whole {
        d,
        body,
        decision,
        whole,
        region: Some(region),
        held: Vec::new(),
        visiting: Vec::new(),
    };
    let built = w.value(e, false);
    held.extend(w.held);
    built
}

/// The walk that says whether a value is built whole where its sites put it (T-0118,
/// T-0218): everything it owns made by sites placed there, by functions that build their
/// result whole ([`whole_functions`]), and put together by literals, `or`, and locals bound
/// and assigned only such values. In a region (`region` is `Some`), every site must be in
/// the same block's region, the first one found deciding which; for a function's result
/// (`None`), every site must be placed in the result.
///
/// A local passed without `move` is copied, and a copy is built on the heap (T-0140), so it
/// is never whole; `return x` is a move, and `return x.clone()` is not (T-0895).
struct Whole<'w, 'a> {
    d: &'w Drops<'a>,
    body: &'w Body,
    decision: &'w HashMap<ExprId, &'w Decision>,
    whole: &'w HashSet<BodyOwner>,
    region: Option<Option<BlockId>>,
    held: Vec<ExprId>,
    /// The locals being followed: met again through a value assigned to itself, `lhs =
    /// Binary{ lhs: Box(move(lhs)), … }`, a local holds a value it was bound or assigned
    /// before, which is whole by the induction the walk is.
    visiting: Vec<LocalId>,
}

impl Whole<'_, '_> {
    /// Whether the site `e` is placed where this walk wants it.
    fn placed(&mut self, e: ExprId) -> bool {
        match (self.decision.get(&e), &mut self.region) {
            (Some(Decision::Region { block, .. }), Some(at)) => {
                if at.is_some_and(|r| r != *block) {
                    return false;
                }
                *at = Some(*block);
                true
            }
            (Some(Decision::Result { .. }), None) => true,
            _ => false,
        }
    }

    /// Whether `e` is built whole; `moved` when it is taken by move, so a local there is not
    /// a copy.
    fn value(&mut self, e: ExprId, moved: bool) -> bool {
        use hir::ExprKind as K;
        let body = self.body;
        if !self.d.owns(body.ty(e)) {
            return true;
        }
        // The copy is in the region, and what its own `copy` makes to put in it, an element or a
        // `Box`'s value, may be on the heap.
        if body.is_clone(e) {
            return false;
        }
        match &body.expr(e).kind {
            K::Move(inner) => self.value(*inner, true),
            K::Cast { operand, explicit: false } => self.value(*operand, moved),
            K::NoneOpt => true,
            K::Call { callee, args } => {
                if !self.placed(e) {
                    return false;
                }
                if let Callee::Value(f) = callee {
                    let Ty::Fn { ret, .. } = body.ty(*f).peeled_refs() else { return false };
                    if !self.d.values_build_whole(self.whole, ret) || self.d.holder(ret.peeled()) {
                        return false;
                    }
                    self.held.push(e);
                    return true;
                }
                let Some((_, owner)) = callee_owner(self.d.res, callee) else { return false };
                let recv = match callee {
                    Callee::Method { recv, .. } => Some(body.ty(*recv)),
                    Callee::TraitFn { self_ty, .. } => Some(self_ty),
                    _ => None,
                };
                if !self.d.builds_whole(self.whole, &owner, recv) {
                    return false;
                }
                // What a function put into a container of owning values on its way out is
                // not followed (T-0145), and [`returns_whole`] refuses such a result; but a
                // generic function's body cannot see that `List<T>` is one, which this call,
                // `mk<String>(s)`, can. A container's constructor builds it empty.
                if !matches!(owner, BodyOwner::Ctor { .. }) && self.d.holder(body.ty(e).peeled()) {
                    return false;
                }
                self.held.push(e);
                // A `Box`'s allocation is its own, but what it holds is what it was given.
                !boxes_argument(self.d.res, callee)
                    || args.first().is_some_and(|a| self.value(*a, false))
            }
            K::StructLit { fields, .. } => {
                let types = match body.ty(e) {
                    Ty::Named { sym, args } => self
                        .d
                        .table
                        .struct_sig(*sym)
                        .map(|s| self.d.table.field_types(*sym, args, &s.fields))
                        .unwrap_or_default(),
                    _ => return false,
                };
                self.parts(fields, &types)
            }
            // `Event::Sound(s)`: the one part is the struct, whole (T-0041).
            K::UnionVariant { payload, whole: true, .. } => {
                let types: Vec<Ty> =
                    payload.iter().flatten().map(|p| body.ty(*p).clone()).collect();
                self.parts(payload, &types)
            }
            K::UnionVariant { owner, index, payload, whole: false } => {
                let types = match (self.d.table.get(*owner), body.ty(e)) {
                    (Some(dz_check::ItemSig::Union { variants, .. }), Ty::Named { args, .. }) => {
                        match variants.get(*index) {
                            Some(v) => self.d.table.payload_types(*owner, args, v),
                            None => return false,
                        }
                    }
                    _ => return false,
                };
                self.parts(payload, &types)
            }
            K::Tuple(parts) => parts.iter().all(|p| self.value(*p, false)),
            // `format!`'s value is its text (T-0147): the `String` its lowering builds and
            // moves out, which only its `Formatter` writes, through a private `^mut String`
            // that it only appends to, so the text is wholly where its site was placed.
            K::Formatted { .. } => match format_text(body, e) {
                Some(text) => self.value(text, moved),
                None => false,
            },
            // `f() or …`: the value is the operand's, or what the clause gives, if it gives
            // anything.
            K::Or { operand, clause } => self.value(*operand, moved) && self.clause(clause),
            K::Local(l) => moved && self.local(*l),
            _ => false,
        }
    }

    /// A literal's parts against their types: one left to its default is built on the heap
    /// (a field's default), so it must own nothing.
    fn parts(&mut self, values: &[Option<ExprId>], types: &[Ty]) -> bool {
        values.len() == types.len()
            && values.iter().zip(types).all(|(v, t)| match v {
                None => !self.d.owns(t),
                Some(v) => self.value(*v, false),
            })
    }

    /// What an `or` clause gives in place of the operand: nothing when it diverges (`or
    /// return`, `or { … continue }`), or a value that must be whole too.
    fn clause(&mut self, clause: &hir::OrClause) -> bool {
        let body = self.body;
        match clause {
            hir::OrClause::Ignore | hir::OrClause::Unreachable => true,
            hir::OrClause::Value(v) => matches!(body.ty(*v), Ty::Never) || self.value(*v, false),
            hir::OrClause::Block { body: b, .. } => {
                let Some(last) = body.block(*b).stmts.last() else { return false };
                match body.stmt(*last).kind {
                    hir::StmtKind::Expr(x) => {
                        matches!(body.ty(x), Ty::Never) || self.value(x, false)
                    }
                    _ => false,
                }
            }
        }
    }

    /// Whether the local `l` only ever holds whole values: every `let` binding it and every
    /// assignment to it is one, and nothing else may replace it or an owning part of it
    /// ([`replaced`]). A parameter, or a local bound by a pattern, holds what it was given.
    fn local(&mut self, l: LocalId) -> bool {
        if self.visiting.contains(&l) {
            return true;
        }
        let body = self.body;
        if replaced_otherwise(self.d, body, l) {
            return false;
        }
        self.visiting.push(l);
        let mut bound = false;
        let mut ok = true;
        for s in (0..body.stmts.len() as u32).map(StmtId) {
            match body.stmt(s).kind {
                // A type parameter's defaults (T-0566): as a `let` with no value, since what
                // an instance builds is out of sight here.
                hir::StmtKind::Let { local: Some(x), init: Some(i) }
                    if x == l && matches!(body.expr(i).kind, hir::ExprKind::Defaults) =>
                {
                    ok = false;
                }
                hir::StmtKind::Let { local: Some(x), init: Some(i) } if x == l => {
                    bound = true;
                    ok &= self.value(i, false);
                }
                hir::StmtKind::Let { local: Some(x), init: None } if x == l => {
                    // Declared with its default, which is built on the heap.
                    ok = false;
                }
                hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. } if matches!(body.expr(target).kind, hir::ExprKind::Local(x) if x == l) =>
                {
                    ok &= self.value(value, false);
                }
                _ => {}
            }
            if !ok {
                break;
            }
        }
        self.visiting.pop();
        bound && ok
    }
}

/// Whether anything in `body` may replace `x`, or an owning part of it, after its `let`:
/// an assignment, a `&mut` handed on, or `construct`, `destroy` or `move_out` on it. The
/// receiver of a method is not handed on: a container's methods keep its memory where it
/// was placed (§14.6), and a struct's own are [`Drops::sealed`]. Neither is a `for` over a
/// container's elements, which own nothing.
fn replaced(d: &Drops<'_>, body: &Body, x: LocalId) -> bool {
    replacing(d, body, x, false)
}

/// [`replaced`], but for a plain assignment to the whole local, `x = v`, which the caller
/// follows itself ([`Whole::local`]).
fn replaced_otherwise(d: &Drops<'_>, body: &Body, x: LocalId) -> bool {
    replacing(d, body, x, true)
}

/// What [`replacing`] reads of a body besides its expressions, the same for every local it
/// asks about, so made once for each body (T-0291).
struct Shape {
    /// What holds each expression.
    parent: HashMap<ExprId, ExprId>,
    /// The assignment each target is of, and the `for` each subject is of.
    stmt_of: HashMap<ExprId, StmtId>,
    /// The expressions that read each local, in id order.
    uses: HashMap<LocalId, Vec<ExprId>>,
}

impl Shape {
    fn of(body: &Body) -> Shape {
        let mut parent: HashMap<ExprId, ExprId> = HashMap::new();
        let mut uses: HashMap<LocalId, Vec<ExprId>> = HashMap::new();
        for i in 0..body.exprs.len() as u32 {
            let e = ExprId(i);
            for c in children(body, e) {
                parent.insert(c, e);
            }
            if let hir::ExprKind::Local(l) = body.expr(e).kind {
                uses.entry(l).or_default().push(e);
            }
        }
        let mut stmt_of: HashMap<ExprId, StmtId> = HashMap::new();
        for s in (0..body.stmts.len() as u32).map(StmtId) {
            match &body.stmt(s).kind {
                hir::StmtKind::Assign { target, .. } => {
                    stmt_of.insert(*target, s);
                }
                hir::StmtKind::For { subject, .. } => {
                    stmt_of.insert(*subject, s);
                }
                _ => {}
            }
        }
        Shape { parent, stmt_of, uses }
    }
}

fn replacing(d: &Drops<'_>, body: &Body, x: LocalId, whole_assign_followed: bool) -> bool {
    // The place each use of `x` is the root of, and what holds that place.
    let shape = d.shape(body);
    let (parent, stmt_of) = (&shape.parent, &shape.stmt_of);
    for &u in shape.uses.get(&x).into_iter().flatten() {
        let top = climb_place(body, parent, u);
        if !d.owns(body.ty(top)) && top != u {
            continue;
        }
        if let Some(s) = stmt_of.get(&top) {
            match body.stmt(*s).kind {
                hir::StmtKind::Assign { op, .. } => {
                    if !(whole_assign_followed && top == u && op == hir::AssignOp::Assign) {
                        return true;
                    }
                    continue;
                }
                hir::StmtKind::For { .. } => continue,
                _ => {}
            }
        }
        let Some(&p) = parent.get(&top) else { continue };
        match &body.expr(p).kind {
            hir::ExprKind::Ref { mutable: true, .. } => {
                // `for e in &mut xs` writes elements that own nothing.
                let walked = stmt_of
                    .get(&p)
                    .is_some_and(|s| matches!(body.stmt(*s).kind, hir::StmtKind::For { .. }));
                if walked && d.leaf(body.ty(top)) {
                    continue;
                }
                // `fill(&mut xs)`: the callee is followed, for a value none of whose parts
                // is a container of owning values, which its methods could fill from
                // elsewhere (T-0147).
                let kept = d.releasable(body.ty(top))
                    && d.lent_by(body, parent, p).is_some_and(|(b, l)| d.keeps_lent(b, l));
                if !kept {
                    return true;
                }
            }
            hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args }
                if matches!(name.as_str(), "construct" | "destroy" | "move_out")
                    && args.first() == Some(&top) =>
            {
                return true
            }
            // `if let &mut s = x { s = made() }`: a write through `s` is one to `x` (T-0834).
            hir::ExprKind::IfLet { .. } | hir::ExprKind::Switch { .. }
                if !d.aliases_keep(body, p, top) =>
            {
                return true
            }
            _ => {}
        }
    }
    false
}

/// The `&mut` bindings into `place` that `e`, an `if let` or a `switch` on it, makes: each is
/// `place`, or a part of it, by another name.
fn aliases(body: &Body, e: ExprId, place: ExprId) -> impl Iterator<Item = LocalId> + '_ {
    let bound: Vec<LocalId> = match &body.expr(e).kind {
        hir::ExprKind::IfLet { binding, operand, .. } if *operand == place => vec![*binding],
        hir::ExprKind::Switch { subject, arms, .. } if *subject == place => {
            arms.iter().filter_map(|a| a.binding).collect()
        }
        _ => Vec::new(),
    };
    bound.into_iter().filter(|l| matches!(body.local(*l).ty, Ty::Ref { mutable: true, .. }))
}

/// What holds each expression of `body`.
fn parents(body: &Body) -> HashMap<ExprId, ExprId> {
    let mut parent = HashMap::new();
    for i in 0..body.exprs.len() as u32 {
        let e = ExprId(i);
        for c in children(body, e) {
            parent.insert(c, e);
        }
    }
    parent
}

/// The place a use `u` of a local is the root of: `x.a`, `x.a[i]`, `*x`.
fn climb_place(body: &Body, parent: &HashMap<ExprId, ExprId>, u: ExprId) -> ExprId {
    let mut top = u;
    while let Some(&p) = parent.get(&top) {
        let place = match body.expr(p).kind {
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. } => base == top,
            hir::ExprKind::Deref(_) => true,
            _ => false,
        };
        if !place {
            break;
        }
        top = p;
    }
    top
}

/// The expressions directly under `e`.
pub(crate) fn children(body: &Body, e: ExprId) -> Vec<ExprId> {
    use hir::ExprKind as K;
    match &body.expr(e).kind {
        K::Field { base, .. }
        | K::TupleIndex { base, .. }
        | K::Deref(base)
        | K::Len(base)
        | K::DataPtr(base)
        | K::Move(base)
        | K::Spread { base, .. }
        | K::Ref { place: base, .. }
        | K::Unary { operand: base, .. }
        | K::Cast { operand: base, .. } => vec![*base],
        K::Index { base, index } => vec![*base, *index],
        K::SliceRange { base, start, end } => {
            [Some(base), start.as_ref(), end.as_ref()].into_iter().flatten().copied().collect()
        }
        K::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
        K::Range { start, end, .. } => [start, end].into_iter().flatten().copied().collect(),
        K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
            fields.iter().flatten().copied().collect()
        }
        K::Tuple(parts)
        | K::ArrayLit(parts)
        | K::Expanded(parts)
        | K::Closure { env: parts, .. }
        | K::Builtin { args: parts, .. }
        | K::Intrinsic { args: parts, .. }
        | K::Formatted { args: parts, .. } => parts.clone(),
        K::Expand { over, pattern, .. } => over.iter().copied().chain([*pattern]).collect(),
        K::Call { callee, args } => {
            let mut out = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => vec![*recv],
                Callee::Value(v) => vec![*v],
                _ => Vec::new(),
            };
            out.extend(args.iter().copied());
            out
        }
        K::If { cond, .. } => vec![*cond],
        K::IfLet { operand, .. } => vec![*operand],
        K::Switch { subject, arms, .. } => {
            let mut out = vec![*subject];
            out.extend(arms.iter().flat_map(|a| a.values.iter().copied()));
            out
        }
        K::Guarded { init, value, .. } => vec![*init, *value],
        K::Or { operand, clause } => match clause {
            hir::OrClause::Value(v) => vec![*operand, *v],
            _ => vec![*operand],
        },
        K::Return(Some(v)) => vec![*v],
        _ => Vec::new(),
    }
}

/// The functions that build everything their value owns in the placement they are given,
/// so a value from one is wholly where it was placed:
///
/// - a container's constructor that stores `#placement` ([`Drops::leaf`]'s contract);
/// - a struct's constructor, for a struct with no drop of its own and no base, that sets
///   each owning field, in its outermost block and wherever else it sets it, to a site
///   built in its placement by a function of this kind;
/// - any other function whose every `return` hands back something that owns nothing, or a
///   value built whole in its result placement ([`Whole`]): such a site, a literal of
///   them, or a local only ever bound and assigned them.
///
/// The largest set closed under these rules, so functions that build their results from
/// each other's, as a recursive-descent parser does, are in it together (T-0218).
fn whole_functions(
    hir: &Hir,
    table: &TypeTable,
    placements: &Placements,
    d: &Drops<'_>,
    partly: Option<&Partly<'_>>,
) -> HashSet<BodyOwner> {
    let mut whole: HashSet<BodyOwner> = HashSet::new();
    let mut candidates: Vec<&Body> =
        hir.bodies().map(|(_, b)| b).filter(|b| result_candidate(placements, &b.owner)).collect();
    // A body not placed answers as the last build found, and is not asked again (T-0291).
    if let Some(p) = partly {
        candidates.retain(|b| {
            let placed = (p.places)(b);
            if !placed && (p.whole)(&b.owner) {
                whole.insert(b.owner.clone());
            }
            placed
        });
    }
    // A greatest fixpoint: every candidate is taken to build its result whole, and one that
    // does not, given the others, is dropped, until none is (T-0218). So a parser's
    // functions, each building its tree from the others' results, are whole together.
    // Every value a call returns was built at some finite depth of calls, the deepest from
    // sites alone, so by induction on that depth each is whole when every function is.
    // Without cycles this is the same answer the least fixpoint gave.
    whole.extend(candidates.iter().map(|b| b.owner.clone()));
    loop {
        let mut dropped = Vec::new();
        for body in &candidates {
            if !whole.contains(&body.owner) {
                continue;
            }
            let decision: HashMap<ExprId, &Decision> = placements
                .body(&body.owner)
                .map(|p| p.sites.iter().map(|s| (s.call, &s.decision)).collect())
                .unwrap_or_default();
            let site = |e: ExprId| {
                let mut w = Whole {
                    d,
                    body,
                    decision: &decision,
                    whole: &whole,
                    region: None,
                    held: Vec::new(),
                    visiting: Vec::new(),
                };
                w.value(e, false)
            };
            let ok = match &body.owner {
                BodyOwner::Ctor { owner, .. } => match table.struct_sig(*owner) {
                    // A container: its memory is what it took from `#placement`.
                    Some(s) if s.drop.is_some() => reads_placement(body),
                    Some(s) if s.base.is_some() => false,
                    Some(s) => ctor_builds_fields(d, body, s, site),
                    None => false,
                },
                _ => returns_whole(d, body, &decision, &whole),
            };
            if !ok {
                dropped.push(body.owner.clone());
            }
        }
        if dropped.is_empty() {
            return whole;
        }
        for owner in dropped {
            whole.remove(&owner);
        }
    }
}

fn reads_placement(body: &Body) -> bool {
    body.exprs
        .iter()
        .any(|e| matches!(&e.kind, hir::ExprKind::Intrinsic { name, .. } if name == "placement"))
}

/// Whether a constructor sets every owning field of its struct, in its outermost block,
/// and every time it sets one, to a site `site` accepts.
fn ctor_builds_fields(
    d: &Drops<'_>,
    body: &Body,
    s: &dz_check::StructSig,
    site: impl Fn(ExprId) -> bool,
) -> bool {
    let field_of = |target: ExprId| match body.expr(target).kind {
        hir::ExprKind::Field { base, index } if self_field(body, target) => {
            let direct = match body.expr(base).kind {
                hir::ExprKind::Local(l) => body.local(l).name == "self",
                hir::ExprKind::Deref(inner) => matches!(body.expr(inner).kind,
                    hir::ExprKind::Local(l) if body.local(l).name == "self"),
                _ => false,
            };
            direct.then_some(index)
        }
        _ => None,
    };
    let mut set_at_top: HashSet<usize> = HashSet::new();
    let top: HashSet<StmtId> = body.block(body.root).stmts.iter().copied().collect();
    for st in (0..body.stmts.len() as u32).map(StmtId) {
        let hir::StmtKind::Assign { target, value, op, .. } = body.stmt(st).kind else { continue };
        if !d.owns(body.ty(target)) {
            continue;
        }
        let Some(index) = field_of(target) else {
            // An owning part of a field, or something reached through one.
            if self_field(body, target) {
                return false;
            }
            continue;
        };
        if op != hir::AssignOp::Assign || !site(value) {
            return false;
        }
        if top.contains(&st) {
            set_at_top.insert(index);
        }
    }
    // A field never set keeps its default, which is built on the heap.
    let types: Vec<&Ty> = s.fields.iter().map(|f| &f.ty).collect();
    types.iter().enumerate().all(|(i, t)| !d.owns(t) || set_at_top.contains(&i))
        && !replaces_self_by_ref(d, body)
}

/// Whether a constructor hands an owning field of `self` on as `&mut`, or `construct`s into
/// one: the field may then hold anything.
fn replaces_self_by_ref(d: &Drops<'_>, body: &Body) -> bool {
    (0..body.exprs.len() as u32).map(ExprId).any(|e| match &body.expr(e).kind {
        hir::ExprKind::Ref { mutable: true, place, .. } => {
            self_field(body, *place) && d.owns(body.ty(*place))
        }
        hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args } => {
            matches!(name.as_str(), "construct" | "move_out")
                && args.first().is_some_and(|a| self_field(body, *a))
        }
        hir::ExprKind::IfLet { operand: at, .. } | hir::ExprKind::Switch { subject: at, .. } => {
            self_field(body, *at)
                && d.owns(body.ty(*at))
                && !aliases(body, e, *at).all(|l| d.keeps_lent(body, l))
        }
        _ => false,
    })
}

/// Whether every `return` in `body` hands back what owns nothing, or a value built whole in
/// the body's result placement ([`Whole`]).
fn returns_whole(
    d: &Drops<'_>,
    body: &Body,
    decision: &HashMap<ExprId, &Decision>,
    whole: &HashSet<BodyOwner>,
) -> bool {
    body.exprs.iter().all(|node| {
        let hir::ExprKind::Return(Some(v)) = node.kind else { return true };
        if !d.owns(body.ty(v)) {
            return true;
        }
        // What was put into a container of owning values on its way out is not followed
        // across the call (T-0145): such a result is never whole.
        if d.holder(body.ty(v).peeled()) {
            return false;
        }
        let mut w = Whole {
            d,
            body,
            decision,
            whole,
            region: None,
            held: Vec::new(),
            visiting: Vec::new(),
        };
        // `return x` moves `x`, as C++ does a local it returns.
        w.value(v, true)
    })
}

/// The methods that may put into `self` a value they were not given (T-0145): a
/// `construct` into memory reached from `self`, or an assignment to an owning field of it,
/// of anything but a parameter moved in or a value moved out of memory with `move_out`
/// (which moves an element the container already had, as growing does); a call on `self`
/// or a field of it to such a method, or to a trait's `&mut self` method; or handing a
/// stored parameter of a method anything else. `List::resize`, which builds default
/// elements, and `Extend::extend`, which copies, are among them; `List::push` and
/// `HashMap::insert` are not.
fn foreign_adders(
    hir: &Hir,
    table: &TypeTable,
    res: &Resolution,
    staying: &crate::placement::Staying,
) -> HashSet<BodyOwner> {
    let bodies: Vec<&Body> = hir
        .bodies()
        .map(|(_, b)| b)
        .filter(|b| matches!(b.owner, BodyOwner::Method { .. } | BodyOwner::ImplMethod { .. }))
        .collect();
    let mut adders: HashSet<BodyOwner> = HashSet::new();
    loop {
        let before = adders.len();
        for body in &bodies {
            if !adders.contains(&body.owner) && adds_foreign(table, res, staying, body, &adders) {
                adders.insert(body.owner.clone());
            }
        }
        if adders.len() == before {
            return adders;
        }
    }
}

fn adds_foreign(
    table: &TypeTable,
    res: &Resolution,
    staying: &crate::placement::Staying,
    body: &Body,
    adders: &HashSet<BodyOwner>,
) -> bool {
    // What each `&mut` name of a part of something is a name of (T-0834): the binding of an
    // `if let` or a `switch`, or a `let r = &mut m_x`.
    let mut named: HashMap<LocalId, ExprId> = HashMap::new();
    for (i, node) in body.exprs.iter().enumerate() {
        if let hir::ExprKind::IfLet { operand: at, .. }
        | hir::ExprKind::Switch { subject: at, .. } = node.kind
        {
            named.extend(aliases(body, ExprId(i as u32), at).map(|l| (l, at)));
        }
    }
    for s in &body.stmts {
        if let hir::StmtKind::Let { local: Some(l), init: Some(i) } = s.kind {
            if let hir::ExprKind::Ref { mutable: true, place, .. } = body.expr(i).kind {
                named.insert(l, place);
            }
        }
    }
    let in_self = |mut e: ExprId| loop {
        match body.expr(e).kind {
            hir::ExprKind::Local(l) if named.contains_key(&l) => e = named[&l],
            hir::ExprKind::Local(l) => return body.local(l).name == "self",
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::Deref(base) => e = base,
            _ => return false,
        }
    };
    // What a `let` that is not `mut` was bound to: `let old_keys = m_keys as ^mut K`, `let
    // held = move_out(m_data[i])`.
    let bound = |l: LocalId| {
        let local = body.local(l);
        if local.mutable || local.kind != hir::LocalKind::Let {
            return None;
        }
        (0..body.stmts.len() as u32).map(StmtId).find_map(|s| match body.stmt(s).kind {
            hir::StmtKind::Let { local: Some(x), init } if x == l => init,
            _ => None,
        })
    };
    // Memory `self` already owns: reached from it, or through a pointer to it a `let` keeps
    // while the method moves its elements to a new allocation (`HashMap::rehash`).
    let owned_by_self = |mut e: ExprId| {
        for _ in 0..body.exprs.len() {
            match body.expr(e).kind {
                hir::ExprKind::Local(l) if body.local(l).name == "self" => return true,
                hir::ExprKind::Local(l) => match bound(l) {
                    Some(init) => e = init,
                    None => return false,
                },
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Cast { operand: base, .. } => e = base,
                // `unsafe { m_keys as ^mut K }`: a block that is nothing but its value.
                hir::ExprKind::Block(b) => match body.block(b).stmts[..] {
                    [s] => match body.stmt(s).kind {
                        hir::StmtKind::Expr(value) => e = value,
                        _ => return false,
                    },
                    _ => return false,
                },
                _ => return false,
            }
        }
        false
    };
    let moved_out_of_self = |e: ExprId| match &body.expr(e).kind {
        hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args }
            if name == "move_out" =>
        {
            args.first().is_some_and(|a| owned_by_self(*a))
        }
        _ => false,
    };
    // A parameter moved in, an element `self` already had moved out of its memory (as
    // growing and `swap` do), or one that owns nothing: not a new owner. An element moved
    // out of another container's memory is one: `List::append` (T-0208).
    let given = |e: ExprId| match &body.expr(e).kind {
        hir::ExprKind::Move(inner) => match body.expr(*inner).kind {
            hir::ExprKind::Local(l) if body.params.contains(&l) => true,
            hir::ExprKind::Local(l) => bound(l).is_some_and(moved_out_of_self),
            _ => false,
        },
        _ if moved_out_of_self(e) => true,
        _ => !crate::storing::owns(table, body.ty(e)),
    };
    let assigned = (0..body.stmts.len() as u32).map(StmtId).any(|s| match body.stmt(s).kind {
        hir::StmtKind::Assign { target, value, .. } => {
            in_self(target) && crate::storing::owns(table, body.ty(target)) && !given(value)
        }
        _ => false,
    });
    assigned
        || body.exprs.iter().any(|node| match &node.kind {
            hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args }
                if name == "construct" =>
            {
                args.first().is_some_and(|a| in_self(*a)) && args.get(1).is_none_or(|v| !given(*v))
            }
            hir::ExprKind::Call { callee, args } => {
                let (Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }) = callee else {
                    return false;
                };
                if !in_self(*recv) {
                    return false;
                }
                let Some((_, owner)) = callee_owner(res, callee) else { return true };
                if matches!(owner, BodyOwner::TraitDefaults { .. }) {
                    // A trait's method on `self`: which body runs is not followed.
                    return mutates(table, callee);
                }
                adders.contains(&owner)
                    || args
                        .iter()
                        .enumerate()
                        .any(|(i, a)| staying.param_stored(&owner, i) && !given(*a))
            }
            _ => false,
        })
}

/// Whether `callee` is a method that takes `&mut self`; an unknown one is taken to.
fn mutates(table: &TypeTable, callee: &Callee) -> bool {
    let (Callee::Method { owner, name, .. } | Callee::BaseMethod { owner, name, .. }) = callee
    else {
        return false;
    };
    table
        .methods_sig(*owner)
        .and_then(|s| s.methods.get(name))
        .is_none_or(|sig| sig.takes_self == Some(true))
}

/// Whether a value of `ty` can write what it was taken from: a `&mut`, a `^mut`, a writable
/// slice, or a view struct (an iterator over `&mut` elements is one).
fn writes_through(table: &TypeTable, ty: &Ty) -> bool {
    match ty {
        Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } | Ty::Slice { mutable, .. } => *mutable,
        Ty::OwnPtr { .. } => true,
        Ty::Optional(inner) | Ty::Fallible(inner) => writes_through(table, inner),
        Ty::Tuple(parts) => parts.iter().any(|t| writes_through(table, t)),
        Ty::Named { sym, .. } => table.is_view_struct(*sym),
        _ => false,
    }
}

/// What a body puts into one container local, asked of a [`Drops::holder`] (T-0145).
struct Contents<'c, 'a> {
    d: &'c Drops<'a>,
    body: &'c Body,
    decision: &'c HashMap<ExprId, &'c Decision>,
    whole: &'c HashSet<BodyOwner>,
    adders: &'c HashSet<BodyOwner>,
    staying: &'c crate::placement::Staying,
    /// The block whose region the container is in.
    block: BlockId,
}

impl Contents<'_, '_> {
    /// Whether everything ever in the container in `x` was built whole in its region: each
    /// `&mut self` method called on it is one of its type's own, adds nothing it was not
    /// given ([`foreign_adders`]), hands back nothing that can write an element (`xs[i] =`,
    /// `get_or_insert`, `iter_mut`), and is given, for each value it stores, a site built
    /// whole in the container's region, directly or through a `let` nothing replaces.
    fn whole_inside(&self, x: LocalId) -> bool {
        let body = self.body;
        let mut parent: HashMap<ExprId, ExprId> = HashMap::new();
        for i in 0..body.exprs.len() as u32 {
            for c in crate::storing::children(body, ExprId(i)) {
                parent.insert(c, ExprId(i));
            }
        }
        let uses = (0..body.exprs.len() as u32)
            .map(ExprId)
            .filter(|e| matches!(body.expr(*e).kind, hir::ExprKind::Local(l) if l == x));
        for u in uses {
            let mut top = u;
            while let Some(&p) = parent.get(&top) {
                let place = matches!(body.expr(p).kind,
                    hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. }
                    if base == top);
                if !place {
                    break;
                }
                top = p;
            }
            let Some(&p) = parent.get(&top) else { continue };
            let hir::ExprKind::Call { callee, args } = &body.expr(p).kind else { continue };
            let (Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }) = callee else {
                continue;
            };
            if *recv != top {
                continue;
            }
            // `xs[i]` on a `let mut` container is `index_mut` whether it is read or written
            // (§11.2), so the `&mut` it hands back is followed rather than refused (T-0208).
            if self.lends_element(callee) {
                if !self.keeps(callee, args, body.ty(top)) || !self.lent_to_keep(p, &parent) {
                    return false;
                }
                continue;
            }
            // `for &mut s in xs`: `iter_mut`'s iterator is the loop's own, and each element
            // reaches the body only through its bindings, which are followed (T-0209).
            if let Some(bindings) = self.walked_by(callee, p) {
                if !self.keeps(callee, args, body.ty(top))
                    || !bindings.iter().flatten().all(|l| self.local_keeps(*l, &parent))
                {
                    return false;
                }
                continue;
            }
            if writes_through(self.d.table, body.ty(p)) && mutates(self.d.table, callee) {
                return false;
            }
            if !self.keeps(callee, args, body.ty(top)) {
                return false;
            }
        }
        true
    }

    /// Whether a method called on a `recv`, the container or an element it lent, keeps
    /// everything inside built in the region: a `&self` method does; a `&mut self` one that
    /// adds nothing it was not given ([`foreign_adders`]) does when it is the type's own and
    /// is given, for each value it stores, a site built whole in the region, or when it is the
    /// type's implementation of a trait (`names.sort()`, `index_mut`) and is given nothing
    /// that owns memory, since which parameters such a method stores is not worked out.
    fn keeps(&self, callee: &Callee, args: &[ExprId], recv: &Ty) -> bool {
        if !mutates(self.d.table, callee) {
            return true;
        }
        let Some(owner) = self.runs(callee, recv) else { return false };
        if self.adders.contains(&owner) {
            return false;
        }
        match owner {
            BodyOwner::Method { .. } => args
                .iter()
                .enumerate()
                .all(|(i, a)| !self.staying.param_stored(&owner, i) || self.built_here(*a)),
            BodyOwner::ImplMethod { .. } => args.iter().all(|a| !self.d.owns(self.body.ty(*a))),
            _ => false,
        }
    }

    /// The body a method call on a `recv` runs: the type's own method, or for a trait's
    /// method the one in the type's implementation of that trait, when exactly one applies
    /// and writes it. `None` for a trait's default, which [`foreign_adders`] does not follow.
    fn runs(&self, callee: &Callee, recv: &Ty) -> Option<BodyOwner> {
        let (_, owner) = callee_owner(self.d.res, callee)?;
        let BodyOwner::TraitDefaults { owner: trait_sym, name } = owner else {
            return Some(owner);
        };
        let table = self.d.table;
        let recv = match recv {
            Ty::Ref { inner, .. } => &**inner,
            t => t,
        };
        let mut found = table.impls().iter().enumerate().filter(|(_, i)| {
            i.trait_ref.trait_sym == trait_sym && table.impl_applies(i, recv).is_some()
        });
        let (imp, _) = found.next()?;
        if found.next().is_some() {
            return None;
        }
        let owner = BodyOwner::ImplMethod { imp: imp as u32, name };
        self.d.hir.find(&owner).is_some().then_some(owner)
    }

    /// Whether `callee` is `IndexMut::index_mut`: `xs[i]` on a writable container.
    fn lends_element(&self, callee: &Callee) -> bool {
        let Callee::Method { owner, name, .. } = callee else { return false };
        name == "index_mut" && self.d.table.prelude_trait_named("IndexMut") == Some(*owner)
    }

    /// The bindings of the `for` whose subject is `call`, when `call` is
    /// `IterableMut::iter_mut`: `for &mut s in xs`.
    fn walked_by(&self, callee: &Callee, call: ExprId) -> Option<Vec<Option<LocalId>>> {
        let Callee::Method { owner, name, .. } = callee else { return None };
        if name != "iter_mut" || self.d.table.prelude_trait_named("IterableMut") != Some(*owner) {
            return None;
        }
        (0..self.body.stmts.len() as u32).map(StmtId).find_map(|s| match &self.body.stmt(s).kind {
            hir::StmtKind::For { bindings, subject, .. } if *subject == call => {
                Some(bindings.clone())
            }
            _ => None,
        })
    }

    /// Whether every use of `l`, a local holding an element's `&mut` (`let r = xs[i]`, a
    /// `for &mut` binding), keeps the element as [`Self::lent_to_keep`] asks of the
    /// expression it was taken by. A reference cannot be pointed elsewhere, so each use is the
    /// element, and `r = v` writes it (§5.2).
    fn local_keeps(&self, l: LocalId, parent: &HashMap<ExprId, ExprId>) -> bool {
        (0..self.body.exprs.len() as u32)
            .map(ExprId)
            .filter(|e| matches!(self.body.expr(*e).kind, hir::ExprKind::Local(x) if x == l))
            .all(|e| self.lent_to_keep(e, parent))
    }

    /// Whether the `&mut` element an `index_mut` call `e` hands back can only be read, or
    /// changed by the element's own methods, never replaced by a value from elsewhere
    /// (T-0208). Followed through the place it is the root of (`xs[i].name`), it may be
    /// read, borrowed `&`, assigned where the part assigned owns nothing, or the receiver of
    /// a method that [`Self::keeps`]; anything that hands on something writable, `&mut` of an
    /// owning part, `construct`, `destroy` and `move_out` replace it. The element's type is
    /// [`Drops::releasable`], since the container is a [`Drops::holder`], so its own methods
    /// keep its memory where it was placed (§14.6) and replace none of its parts.
    fn lent_to_keep(&self, e: ExprId, parent: &HashMap<ExprId, ExprId>) -> bool {
        use hir::ExprKind as K;
        let body = self.body;
        let table = self.d.table;
        let mut top = e;
        while let Some(&p) = parent.get(&top) {
            let place = match body.expr(p).kind {
                K::Field { base, .. } | K::TupleIndex { base, .. } | K::Index { base, .. } => {
                    base == top
                }
                K::Deref(_) => true,
                _ => false,
            };
            if !place {
                break;
            }
            top = p;
        }
        let referent = |t: ExprId| match body.ty(t) {
            Ty::Ref { inner, .. } => (**inner).clone(),
            other => other.clone(),
        };
        let Some(&p) = parent.get(&top) else {
            // The root of a statement: `xs[i].hp = 0`, a `let`, a loop's subject.
            for s in (0..body.stmts.len() as u32).map(StmtId) {
                match body.stmt(s).kind {
                    hir::StmtKind::Assign { target, .. } if target == top => {
                        return !self.d.owns(&referent(top));
                    }
                    hir::StmtKind::Expr(x) if x == top => return true,
                    // `let r = xs[i]`: the local is the element, followed through its uses
                    // (T-0209). A copy, `let s: String = xs[i]`, writes nothing back.
                    hir::StmtKind::Let { local: Some(l), init: Some(i) } if i == top => {
                        return !writes_through(table, body.ty(top)) || self.local_keeps(l, parent);
                    }
                    _ => {}
                }
            }
            return !writes_through(table, body.ty(top));
        };
        match &body.expr(p).kind {
            K::Ref { mutable: false, .. } => true,
            // `&mut xs[i]` is the same `&mut` again (§5.2), followed where it goes.
            K::Ref { mutable: true, .. } => {
                !self.d.owns(&referent(top)) || self.lent_to_keep(p, parent)
            }
            // `println!("{}", xs[i])`: what an argument is bound to is read by
            // `Format::format`, which takes `&self`, and by nothing else.
            K::Formatted { .. } => true,
            K::Call { callee, args } => match callee {
                // `nest[i][j]`: the element is a container too, and lends its own.
                Callee::Method { recv, .. } if *recv == top && self.lends_element(callee) => {
                    self.keeps(callee, args, body.ty(top)) && self.lent_to_keep(p, parent)
                }
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } if *recv == top => {
                    !writes_through(table, body.ty(p)) && self.keeps(callee, args, body.ty(top))
                }
                _ => !writes_through(table, body.ty(top)),
            },
            K::Builtin { name, .. } | K::Intrinsic { name, .. }
                if matches!(name.as_str(), "construct" | "destroy" | "move_out") =>
            {
                false
            }
            K::Move(_) => false,
            // `xs[i] as usize`, `xs[i] + 1`: an operator reads what it is given.
            K::Cast { .. } | K::Binary { .. } | K::Unary { .. } => {
                !writes_through(table, body.ty(p))
            }
            _ => {
                !writes_through(table, body.ty(top))
                    && !writes_through(table, body.ty(p))
                    && aliases(body, p, top).all(|l| self.local_keeps(l, parent))
            }
        }
    }

    /// Whether `e`, a value stored into the container, was built whole in its region: a
    /// site there, a struct literal of them, or a local a `let` bound to one, moved in and
    /// never replaced.
    fn built_here(&self, e: ExprId) -> bool {
        let body = self.body;
        if !self.d.owns(body.ty(e)) {
            return true;
        }
        // A local passed without `move` is copied, and a copy is built on the heap (T-0140).
        let (e, moved) = match body.expr(e).kind {
            hir::ExprKind::Move(inner) => (inner, true),
            _ => (e, false),
        };
        let mut held = Vec::new();
        if let hir::ExprKind::Local(l) = body.expr(e).kind {
            if !moved {
                return false;
            }
            let bound =
                (0..body.stmts.len() as u32).map(StmtId).find_map(|s| match body.stmt(s).kind {
                    hir::StmtKind::Let { local: Some(x), init: Some(i) } if x == l => Some(i),
                    _ => None,
                });
            return bound.is_some_and(|i| {
                built_in_region(
                    self.d,
                    body,
                    self.decision,
                    self.whole,
                    i,
                    Some(self.block),
                    &mut held,
                ) && !replaced(self.d, body, l)
            });
        }
        built_in_region(self.d, body, self.decision, self.whole, e, Some(self.block), &mut held)
    }
}
