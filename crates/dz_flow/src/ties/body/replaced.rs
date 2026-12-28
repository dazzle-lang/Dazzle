//! Which guards on `Rc`s the C may leave out (spec §14.5, T-0002, T-1365).
//!
//! A guard is a strong `Rc` of its own, held while a block uses the value. It is left out where the
//! handle it was taken of stays as it is for as long: that one's own count then keeps the value.
//! Replacing an `Rc` is no kill, so nothing in a signature says who may do it, and this asks two
//! questions instead.
//!
//! **A handle in a local of the body's own** is reached by nothing the body did not give a way to
//! it: a `&mut` given to a call is seen at the call, and one *kept*, in a closure's captures, a view
//! struct or a list of `&mut`, may be written through at any time after, by code that names neither
//! ([`Guarding::kept`]).
//!
//! **Any other handle**, behind a parameter, a capture or in the value of another `Rc`, may be
//! reached by whoever reaches that memory some other way. So its guard stays where something that
//! runs meanwhile may replace a handle of its type, worked out over the whole program
//! ([`RcWrites::of_handles`]).

use super::*;
use crate::rc_writes::{handles_held, lent_to_write, own_local, RcWrites, Writes};

/// A guard on an `Rc` being watched while its block is walked (T-0002).
#[derive(Clone)]
pub(super) struct GuardWatch {
    pub guard: ExprId,
    pub handle: Vec<Place>,
    pub depth: usize,
    /// The handle's type, an `Rc<T>`.
    pub ty: Ty,
    /// Every place in `handle` is in a local of the body's own.
    pub own: bool,
}

/// What the walk made for [`unguarded`] follows, and no other does.
#[derive(Clone, Default)]
pub(super) struct Guarding {
    /// Which handles each function may replace, or `None` where that may not be asked: `std`'s C is
    /// the same in every program.
    pub writes: Option<std::sync::Arc<RcWrites>>,
    /// The places something keeps a way to write to, from anywhere in the body.
    pub kept: Vec<Place>,
    /// Something is kept that may write to a place not known.
    pub kept_unknown: bool,
    /// Every guard watched so far, for what is kept after its block was walked: in a loop it runs
    /// before the next pass of it.
    pub watched: Vec<GuardWatch>,
}

impl Analysis<'_> {
    /// The guard `guard`, whose handle is at `handle`, begins, on `init`, its `h.guard()`.
    pub(super) fn watch_guard(&mut self, guard: ExprId, init: ExprId, handle: Vec<Place>) {
        let hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } =
            &self.body.expr(init).kind
        else {
            self.guards_kept.insert(guard);
            return;
        };
        let ty = self.body.ty(*recv).peeled_refs().clone();
        let own = handle.iter().all(|p| self.own_place(p));
        let watch = GuardWatch { guard, handle, depth: self.scopes.len(), ty, own };
        if let Some(g) = &mut self.guarding {
            g.watched.push(watch.clone());
        }
        self.guard_watch.push(watch);
    }

    /// Whether `place` is in a local that nothing outside the body reaches.
    fn own_place(&self, place: &Place) -> bool {
        static_of(place.local).is_none()
            && place.local.index() < self.body.locals.len()
            && !self.shared.iter().any(|(_, root)| *root == place.local)
            && own_local(self.body, self.table, place.local)
    }

    /// Something that runs now may replace the handles `w` says: a guard on one that is not in a
    /// local of the body's own stays.
    pub(super) fn guards_replaced(&mut self, w: &Writes) {
        for g in self.guard_watch.iter().filter(|g| !g.own) {
            if w.replaces(self.table, &g.ty) {
                self.guards_kept.insert(g.guard);
            }
        }
    }

    /// The same for what runs with no call written, which `find` asks of the whole program.
    pub(super) fn guards_replaced_by(&mut self, find: impl FnOnce(&RcWrites) -> Writes) {
        if self.guard_watch.iter().all(|g| g.own) {
            return;
        }
        match self.guarding.as_ref().and_then(|g| g.writes.clone()) {
            Some(writes) => self.guards_replaced(&find(&writes)),
            None => self.guards_lost(),
        }
    }

    /// Every guard on a handle that is not in a local of the body's own stays.
    fn guards_lost(&mut self) {
        let lost = self.guard_watch.iter().filter(|g| !g.own).map(|g| g.guard);
        self.guards_kept.extend(lost);
    }

    /// A value of `ty` is written over at `at`: a guard on a handle that may be one of those it held
    /// stays, though the two are reached by different names. By one name the paths tell them apart,
    /// which [`Self::guards_meet_origins`] asks.
    pub(super) fn guards_written_over(&mut self, ty: &Ty, at: &[Origin]) {
        if self.guard_watch.iter().all(|g| g.own) {
            return;
        }
        let held = handles_held(self.table, ty);
        let at: Vec<Place> = at
            .iter()
            .map(|o| self.canonical(o.clone()).target)
            .filter(|p| !self.own_place(p))
            .collect();
        for g in self.guard_watch.iter().filter(|g| !g.own && held.meets(self.table, &g.ty)) {
            let apart = |p: &Place, h: &Place| p.local == h.local && self.one_name(p.local);
            if at.iter().any(|p| !g.handle.iter().all(|h| apart(p, h))) {
                self.guards_kept.insert(g.guard);
            }
        }
    }

    /// Whether two paths from `local` are to two places wherever they part: there is no reference
    /// on the way that may lead back.
    fn one_name(&self, local: LocalId) -> bool {
        self.shared.iter().any(|(_, root)| *root == local)
            || local.index() < self.body.locals.len()
                && !crate::ties::contains_views(self.body.local(local).ty.peeled_refs(), self.table)
    }

    /// The call `callee(args)` runs while guards are watched.
    pub(super) fn guards_in_call(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        (recv, called): (Option<&Value>, Option<&Value>),
        values: &[Value],
        expression: ExprId,
    ) {
        if self.guarding.is_some() {
            self.keeps_what_it_is_lent(callee, args, recv, values, expression);
        }
        if self.guard_watch.is_empty() {
            return;
        }
        let recv_of = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        if let (Some(value), Some(_)) = (recv, recv_of) {
            let writes = self
                .signature(callee, args, expression)
                .is_none_or(|s| s.sig.takes_self != Some(false));
            if writes {
                let origins = if value.places.is_empty() { &value.views } else { &value.places };
                self.guards_meet_origins(&origins.clone(), value.unknown);
            }
        }
        // What is given may hold the `&mut` further in, `(&mut h, 1)`. A closure's captures are
        // asked once for the whole body, where it is made.
        let given = recv_of.into_iter().zip(recv).chain(args.iter().copied().zip(values));
        for (e, value) in given.collect::<Vec<_>>() {
            let ty = self.body.ty(e);
            let plain = Some(e) != recv_of
                && matches!(
                    ty,
                    Ty::Ref { mutable: true, .. }
                        | Ty::Slice { mutable: true, .. }
                        | Ty::Ptr { mutable: true, .. }
                        | Ty::OwnPtr { mutable: true, .. }
                );
            let further = self.lends_a_way(ty) && !(self.of_std(callee) && self.std_view(ty));
            if plain || further {
                self.guards_meet_origins(&value.views, value.unknown);
            }
            if further {
                let led = self.led_through(value);
                self.guards_meet_origins(&led, false);
            }
        }
        for (e, ty) in lent_to_write(self.body, self.table, self.res, callee, args, expression) {
            let i = args.iter().position(|a| *a == e);
            let value = i.map_or(recv, |i| values.get(i));
            if let Some(v) = value {
                let at = if v.places.is_empty() { v.pointed() } else { v.places.clone() };
                self.guards_written_over(ty, &at);
            }
        }
        // `called` runs with what it captured, which the whole program says as for any function.
        let _ = called;
        let (body, table, res) = (self.body, self.table, self.res);
        self.guards_replaced_by(|w| w.call(table, res, body, callee, args, expression));
    }

    /// Whether `callee` is a function of `std`'s.
    fn of_std(&self, callee: &Callee) -> bool {
        let std = |sym: SymbolId| self.res.symbol(sym).module == self.res.prelude;
        match callee {
            Callee::Fn { sym, .. } => std(*sym),
            Callee::Ctor { owner, .. }
            | Callee::Assoc { owner, .. }
            | Callee::Method { owner, .. }
            | Callee::BaseMethod { owner, .. } => std(*owner),
            Callee::TraitFn { .. } | Callee::Value(_) => false,
        }
    }

    /// Whether something may be written through what a value of `ty` views, a closure aside.
    fn lends_a_way(&self, ty: &Ty) -> bool {
        !matches!(ty.peeled_refs(), Ty::Fn { .. }) && self.may_write(ty)
    }

    fn may_write(&self, ty: &Ty) -> bool {
        // `&` is read-only all the way down (§5.2), so one of a plain value, a union of it included,
        // is no way to write: `a.is_peaceful()` leaves the guard on `a.breed` out. What a function
        // may replace through a handle in it is asked of the whole program, whoever calls.
        if let Ty::Ref { mutable: false, inner } | Ty::Slice { mutable: false, elem: inner } = ty {
            let any = matches!(&**inner, Ty::Named { sym, .. }
                if matches!(self.table.get(*sym), Some(ItemSig::Trait { .. })));
            return any || self.may_write(inner);
        }
        let views = crate::ties::points(ty) || crate::ties::contains_views(ty, self.table);
        views && views::lends_mutably(self.table, ty, &mut Vec::new())
    }

    /// Whether `ty` is a view of `std`'s own that runs nothing of the program's and replaces nothing
    /// it is not told to: an iterator, a slice's or a list's.
    fn std_view(&self, ty: &Ty) -> bool {
        match ty.peeled_refs() {
            Ty::Named { sym, args } => {
                self.res.symbol(*sym).module == self.res.prelude
                    && !args.iter().any(|a| self.may_write(a))
            }
            _ => false,
        }
    }

    /// Whether a value of `ty` keeps a way to write to what it was made of that no use of it names:
    /// a view struct, or a closure.
    fn hides_a_way(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Ref { inner, .. } | Ty::Optional(inner) | Ty::Fallible(inner) => {
                self.hides_a_way(inner)
            }
            Ty::Slice { elem, .. } | Ty::ConstSlice(elem) | Ty::Array { elem, .. } => {
                self.hides_a_way(elem)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.hides_a_way(t)),
            Ty::Fn { view, .. } => *view,
            Ty::Named { .. } => self.may_write(ty) && !self.std_view(ty),
            _ => ty.has_params(),
        }
    }

    /// The places `value` leads to, through the views kept where it points too.
    fn led_through(&self, value: &Value) -> Vec<Origin> {
        let mut from = value.held_views();
        from.extend(value.places.iter().cloned());
        self.led_to(&from)
    }

    /// `value`, that of `e`, is kept in something that may write through it at any time after.
    pub(super) fn kept_way(&mut self, e: ExprId, value: &Value) {
        if self.guarding.is_none() || !self.lends_a_way(self.body.ty(e)) {
            return;
        }
        // One of the program's own was asked when it was made.
        let ty = self.body.ty(e).peeled_refs();
        if matches!(ty, Ty::Named { .. })
            && !matches!(self.body.ty(e), Ty::Ref { mutable: true, .. })
            && !self.std_view(ty)
        {
            return;
        }
        self.keep_ways(value);
    }

    fn keep_ways(&mut self, value: &Value) {
        let mut at = self.led_through(value);
        at.extend(value.held_views());
        let at: Vec<Place> =
            at.into_iter().filter(|o| !o.lender).map(|o| self.canonical(o).target).collect();
        let Some(g) = &mut self.guarding else { return };
        g.kept_unknown |= value.unknown;
        for p in at {
            if !g.kept.contains(&p) {
                g.kept.push(p);
            }
        }
    }

    /// What a call hands back, or a list it is given, may keep a `&mut` it was lent: `K(&mut h)`,
    /// `ks.push(&mut h)`.
    fn keeps_what_it_is_lent(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        recv: Option<&Value>,
        values: &[Value],
        expression: ExprId,
    ) {
        let recv_of = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        let stores = |this: &Self, e: ExprId, is_recv: bool| match this.body.ty(e) {
            Ty::Ref { mutable: true, inner } => this.may_write(inner),
            t if is_recv => !matches!(t, Ty::Ref { .. }) && this.may_write(t),
            _ => false,
        };
        let kept = self.hides_a_way(self.body.ty(expression))
            || recv_of.is_some_and(|r| stores(self, r, true))
            || args.iter().any(|a| stores(self, *a, false));
        if !kept {
            return;
        }
        for (a, v) in args.iter().zip(values) {
            self.kept_way(*a, v);
        }
        if let (Some(r), Some(v)) = (recv_of, recv) {
            let writes = self
                .signature(callee, args, expression)
                .is_none_or(|s| s.sig.takes_self != Some(false));
            if writes && self.hides_a_way(self.body.ty(expression)) {
                let at = Value { views: v.places.clone(), unknown: v.unknown, ..Value::default() };
                self.keep_ways(if v.places.is_empty() { v } else { &at });
            } else {
                self.kept_way(r, v);
            }
        }
    }

    /// The whole body is walked: the guards something kept in it may have written behind, and those
    /// one of its `drop`s may have.
    pub(super) fn guards_left(&mut self) {
        let Some(g) = self.guarding.take() else { return };
        let away = g.watched.iter().any(|w| !w.own && !self.guards_kept.contains(&w.guard));
        let dropped = g.writes.as_ref().filter(|_| away);
        let dropped = dropped.map(|w| w.dropped_in(self.table, self.body));
        for w in &g.watched {
            let written = g.kept.iter().any(|p| w.handle.iter().any(|h| p.covers(h)));
            let by_drop = !w.own && dropped.as_ref().is_none_or(|d| d.replaces(self.table, &w.ty));
            if g.kept_unknown || written || by_drop {
                self.guards_kept.insert(w.guard);
            }
        }
    }
}

/// The `Guarded` nodes of `body` whose guard can be left out, for `dz_c` (spec §14.5,
/// T-0002). Only a body that has a guard on an `Rc` is walked. `writes` says which handles each
/// function may replace ([`RcWrites::of_handles`]): `None` for a body of `std`'s.
pub fn unguarded(
    body: &Body,
    table: &TypeTable,
    res: &Resolution,
    writes: Option<std::sync::Arc<RcWrites>>,
) -> HashSet<ExprId> {
    if !crate::rc_writes::guards_an_rc(body, res) {
        return HashSet::new();
    }
    let guarding = Some(Guarding { writes, ..Guarding::default() });
    let assumed = Assumed { guarding, ..Assumed::default() };
    let found = analyse_assuming(body, table, res, None, None, None, assumed).0;
    found.unguarded.into_iter().collect()
}
