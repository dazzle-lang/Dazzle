//! A view kept where a reference refers (spec §6.7, T-1136).
//!
//! `p`, a `&mut &[]T`, refers to a slice kept somewhere else: in a local, in a view struct's
//! field, or in a temporary with no name, `let mut p = &mut a[..]`. `p = b[..]` writes that
//! slice, and `p[0]` reads through it, so what `p` leads to is found from the place at each
//! use, and never from what it held when `p` was made.

use super::*;

/// Where a parameter's contents stand in the state: the views this body stored in what the
/// parameter is, or refers to, under a local no body has. Away from a loop's iterator's, which
/// follow the body's own, and from the statics', which count down from the top.
const CONTENTS: u32 = u32::MAX / 4;

/// How many references deep [`Analysis::led_to`] follows, past any type a program writes.
const DEEPEST: usize = 16;

/// How many types [`Analysis::keeps_one`] looks into: one that holds itself of a larger type has no end.
const MOST: usize = 256;

impl Analysis<'_> {
    /// Whether this walk is the one that says what is used after it ended, and not the regions'
    /// or the homes', which follow memory alone.
    pub(super) fn follows_views(&self) -> bool {
        self.regions.is_none() && self.homes.is_none()
    }

    pub(super) fn is_param(&self, local: LocalId) -> bool {
        self.body.params.contains(&local)
    }

    /// The local `param`'s contents stand under.
    pub(super) fn contents_of(param: LocalId) -> LocalId {
        LocalId(CONTENTS + param.0)
    }

    /// What this body stored in the parameter `local`, or in what it refers to.
    pub(super) fn contents(&self, local: LocalId) -> Vec<Origin> {
        self.state.get(&Self::contents_of(local)).map(Value::held_views).unwrap_or_default()
    }

    /// Whether a value of `ty` refers to a place that itself keeps a view: a `&mut &[]T`, a
    /// slice of `&str`s, a view struct with either in a field, a closure, which may have
    /// captured one. With `written`, only where that place may be written through it.
    pub(super) fn leads_to_views(&self, ty: &Ty, written: bool) -> bool {
        self.leads(ty, written, &mut Vec::new())
    }

    fn leads(&self, ty: &Ty, written: bool, inside: &mut Vec<Ty>) -> bool {
        let to = |this: &Self, mutable: bool, inner: &Ty, inside: &mut Vec<Ty>| {
            // What a trait object refers to may be a view struct, whose fields its type cannot say.
            let any = matches!(inner, Ty::Named { sym, .. }
                if matches!(this.table.get(*sym), Some(ItemSig::Trait(_))));
            (mutable || !written)
                && (any || this.is_view(inner) || this.leads(inner, written, inside))
        };
        match ty {
            Ty::Ref { mutable, inner } | Ty::Ptr { mutable, inner } => {
                to(self, *mutable, inner, inside)
            }
            Ty::Slice { mutable, elem } => to(self, *mutable, elem, inside),
            Ty::ConstSlice(elem) => to(self, false, elem, inside),
            Ty::Optional(inner) | Ty::Array { elem: inner, .. } | Ty::Fallible(inner) => {
                self.leads(inner, written, inside)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.leads(t, written, inside)),
            Ty::Fn { view, .. } => *view,
            Ty::Named { sym, args } => {
                if inside.len() > DEEPEST || inside.contains(ty) {
                    return inside.len() > DEEPEST;
                }
                inside.push(ty.clone());
                let found = args.iter().any(|t| self.leads(t, written, inside))
                    || self.table.is_view_struct(*sym)
                        && self.table.struct_sig(*sym).is_some_and(|s| {
                            let fields = self.table.field_types(*sym, args, &s.fields);
                            fields.iter().any(|t| self.leads(t, written, inside))
                        });
                inside.pop();
                found
            }
            _ => false,
        }
    }

    /// The type of what `local` is, where it is one of the body's own or a static.
    fn kept_ty(&self, local: LocalId) -> Option<Ty> {
        let known = static_of(local).is_some() || local.index() < self.body.locals.len();
        known.then(|| crate::ties::local_ty(self.body, self.table, local))
    }

    /// The views kept at `place`, or in the local it is in where its parts are not told apart: a
    /// tuple's are, `t.1` from `t.0`.
    pub(super) fn held_at(&self, place: &Place) -> Vec<Origin> {
        let Some(mut value) = self.state.get(&place.local) else { return Vec::new() };
        for step in &place.steps {
            let part = match step {
                Step::Field(name) => name.parse().ok().and_then(|i: usize| value.parts.get(i)),
                _ => None,
            };
            let Some(part) = part else { break };
            value = part;
        }
        value.held_views()
    }

    /// Every view kept in the places `from` names, and in the places those lead to, as they are
    /// now: all that a use of a reference to them may read.
    pub(super) fn led_to(&self, from: &[Origin]) -> Vec<Origin> {
        let mut out: Vec<Origin> = Vec::new();
        let mut seen: Vec<Place> = Vec::new();
        let mut next: Vec<Place> =
            from.iter().filter(|o| !o.lender).map(|o| o.target.clone()).collect();
        for depth in 0..DEEPEST {
            let mut further = Vec::new();
            for place in std::mem::take(&mut next) {
                if seen.contains(&place) {
                    continue;
                }
                let local = place.local;
                let held = self.led_one(&place);
                seen.push(place);
                if held.is_empty() {
                    continue;
                }
                // A place that keeps no view of a view leads no further.
                let leads = self.kept_ty(local).is_some_and(|t| self.leads_to_views(&t, false));
                for o in held {
                    if leads && !o.lender && depth + 1 < DEEPEST {
                        further.push(o.target.clone());
                    }
                    if !out.contains(&o) {
                        out.push(o);
                    }
                }
            }
            if further.is_empty() {
                break;
            }
            next = further;
        }
        out
    }

    /// The views kept at `place` now, one reference in.
    pub(super) fn led_one(&self, place: &Place) -> Vec<Origin> {
        match self.is_param(place.local) {
            true => self.contents(place.local),
            false => self.held_at(place),
        }
    }

    /// `e`, whose value is `value`, is used at `span`: where it refers to a place that keeps a
    /// view, that view may be read now, so it must be alive, as the reference itself must.
    /// Naming a reference is a use of what it leads to, whoever is given it, except where the
    /// place is only written ([`Self::written_only`]).
    pub(super) fn read_through(&mut self, e: ExprId, value: &Value, span: Span) {
        if !self.follows_views() || self.written_only.contains(&e) {
            return;
        }
        let mut from = value.held_views();
        from.extend(value.places.iter().cloned());
        let led = self.led_to(&from);
        if led.iter().any(|o| o.dead.is_some()) && self.leads_to_views(self.body.ty(e), false) {
            self.read(&Value { views: led, ..Value::default() }, span);
        }
    }

    /// The views kept at the places `from` names, one reference in: what `p[0]` is in, for a `p`
    /// that refers to a slice. A place that keeps none, or whose views are not known, stands
    /// for itself.
    pub(super) fn load(&self, from: &[Origin]) -> Vec<Origin> {
        let mut out: Vec<Origin> = Vec::new();
        let mut add = |o: Origin| {
            if !out.contains(&o) {
                out.push(o);
            }
        };
        for origin in from {
            if origin.lender || origin.dead.is_some() {
                add(origin.clone());
                if origin.lender {
                    continue;
                }
            }
            let local = origin.target.local;
            if self.is_param(local) {
                // What it held when the body began is the caller's, and named by the place.
                add(origin.clone());
                self.contents(local).into_iter().for_each(&mut add);
            } else if let Some(held) = self.kept_in(origin) {
                held.into_iter().for_each(&mut add);
            } else if !self.state.get(&local).is_some_and(|v| v.exact && !v.unknown) {
                add(origin.clone());
            }
        }
        out
    }

    /// Where the memory a view of type `ty` reads is, for a `value` of that type: what it
    /// points at, or, through references to it, what the view kept there points at.
    pub(super) fn viewed_at(&self, ty: &Ty, value: &Value) -> Vec<Origin> {
        let mut at = value.pointed();
        let mut ty = ty;
        // An element that is a reference, `t[0]`, is read from where the array keeps it, and one that
        // is a `&mut []T`, whose elements may be changed through it (T-1306).
        let kept = matches!(ty, Ty::Ref { .. } | Ty::Slice { mutable: true, .. });
        if at.is_empty() && kept && self.follows_views() {
            at = self.load(&value.places);
        }
        while let Ty::Ref { inner, .. } = ty {
            let views = matches!(
                inner.peeled_refs(),
                Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::CStr
            );
            if !views || !self.follows_views() {
                break;
            }
            let held = self.load(&at);
            // Text that never dies names no place: the reference's own is a safe one to say.
            if held.iter().all(|o| o.lender) {
                break;
            }
            at = held;
            ty = inner;
        }
        at.retain(|o| !o.lender);
        at
    }

    /// Where a result in the input at `origin`, of type `ty`, may be, as [`Self::what_it_views`]
    /// says, for a result of type `ret`. One that refers to a view itself, `-> &mut &[]T in p` or a view struct
    /// made of `p`, may refer to the view's own place too.
    pub(super) fn in_what_it_views(
        &self,
        origin: &Origin,
        ty: &Ty,
        ret: &Ty,
    ) -> Option<Vec<Origin>> {
        let mut held = self.what_it_views(origin, ty)?;
        if self.follows_views() && self.leads_to_views(ret, false) {
            held.splice(0..0, origin.anywhere_in());
        }
        Some(held)
    }

    /// Whether a result of type `ret` may refer to a view that a value of type `ty` keeps in itself, or in
    /// memory it owns: `&mut &[]T` to the field `text` it is `in`, and not an item of the slice there,
    /// which is where the slice is of (T-1140).
    pub(super) fn may_refer_into(&self, ret: &Ty, ty: &Ty) -> bool {
        let mut to = Vec::new();
        self.referents(ret, &mut to, &mut Vec::new());
        to.iter().any(|t| self.keeps_one(ty, t, &mut Vec::new()))
    }

    /// The types of the views that a value of `ty` refers to where they are kept, `Ty::Error` for one
    /// its type does not say.
    fn referents(&self, ty: &Ty, out: &mut Vec<Ty>, inside: &mut Vec<Ty>) {
        match ty {
            Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::Slice { elem: inner, .. } => {
                let any = matches!(&**inner, Ty::Named { sym, .. }
                    if matches!(self.table.get(*sym), Some(ItemSig::Trait(_))));
                if any {
                    out.push(Ty::Error);
                } else if self.is_view(inner) {
                    out.push((**inner).clone());
                }
                self.referents(inner, out, inside);
            }
            Ty::ConstSlice(inner)
            | Ty::Optional(inner)
            | Ty::Fallible(inner)
            | Ty::Array { elem: inner, .. } => self.referents(inner, out, inside),
            Ty::Tuple(parts) => parts.iter().for_each(|t| self.referents(t, out, inside)),
            Ty::Fn { view: true, .. } => out.push(Ty::Error),
            Ty::Named { sym, args } => {
                if inside.len() > DEEPEST || inside.contains(ty) {
                    return;
                }
                inside.push(ty.clone());
                args.iter().for_each(|t| self.referents(t, out, inside));
                if let Some(s) =
                    self.table.struct_sig(*sym).filter(|_| self.table.is_view_struct(*sym))
                {
                    let fields = self.table.field_types(*sym, args, &s.fields);
                    fields.iter().for_each(|t| self.referents(t, out, inside));
                }
                inside.pop();
            }
            _ => {}
        }
    }

    /// Whether a value of `ty` keeps a view of type `view`, itself or in what it owns, and not in what a
    /// view in it refers to. A `&mut []T` is one of `&[]T`, which a `&&[]T` to it reads. `seen` is each
    /// type looked into so far, once each.
    fn keeps_one(&self, ty: &Ty, view: &Ty, seen: &mut Vec<Ty>) -> bool {
        if dz_hir::ty::assignable(view, ty) || seen.len() > MOST {
            return true;
        }
        let unknown = |t: &Ty| matches!(t, Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_));
        match ty {
            t if unknown(t) => self.table.placed_as_view(t),
            Ty::Optional(t)
            | Ty::Fallible(t)
            | Ty::Array { elem: t, .. }
            | Ty::OwnPtr { inner: t, .. } => self.keeps_one(t, view, seen),
            Ty::Tuple(parts) => parts.iter().any(|t| self.keeps_one(t, view, seen)),
            Ty::Named { sym, args } => {
                if seen.contains(ty) {
                    return false;
                }
                // As its base, or as one of the program's `T`.
                let based = matches!(view, Ty::Named { sym: want, .. }
                    if want == sym || self.table.with_bases(*sym).contains(want));
                if based || unknown(view) {
                    return true;
                }
                seen.push(ty.clone());
                // A container keeps what it is given behind pointers of its own.
                !self.table.is_view_struct(*sym)
                    && args.iter().any(|t| self.keeps_one(t, view, seen))
                    || self.table.with_bases(*sym).into_iter().any(|owner| {
                        let Some(s) = self.table.struct_sig(owner) else { return false };
                        let own = self.table.args_as(*sym, args, owner);
                        let fields = self.table.field_types(owner, &own, &s.fields);
                        fields.iter().any(|t| self.keeps_one(t, view, seen))
                    })
            }
            _ => unknown(view) && self.is_view(ty),
        }
    }

    /// Whether what `local` holds refers to a view it may write: not a list of `&T`, whose elements
    /// are only read, given by `&mut` or not. What a `view T` given so may do is not known.
    pub(super) fn writes_through(&self, local: LocalId) -> bool {
        self.kept_ty(local).is_some_and(|t| {
            // A parameter's place is what it refers to.
            match &t {
                Ty::Ref { mutable, inner } if self.is_param(local) => {
                    let any = *mutable && inner.has_params() && self.is_view(inner);
                    any || self.leads_to_views(inner, true)
                }
                t => self.leads_to_views(t, true),
            }
        })
    }

    /// Where `target = value` writes, `destination` being what the target is: the place itself,
    /// or, where the target is a reference written through, what it refers to (spec §5.2).
    pub(super) fn written_at(
        &self,
        target: ExprId,
        through: bool,
        destination: &Value,
        given: &Ty,
    ) -> Vec<Origin> {
        if !through {
            return destination.places.clone();
        }
        let mut at = destination.pointed();
        if at.is_empty() {
            at = self.load(&destination.places);
        }
        // A reference to a reference is written through to the last, unless what is given is a
        // reference itself, which takes the inner one's place (T-0916).
        let mut ty = self.body.ty(target);
        if !matches!(given, Ty::Ref { .. }) {
            while let Ty::Ref { inner, .. } = ty {
                if !matches!(**inner, Ty::Ref { .. }) {
                    break;
                }
                at = self.load(&at);
                ty = inner;
            }
        }
        at.retain(|o| !o.lender);
        if at.is_empty() {
            return destination.places.clone();
        }
        at
    }

    /// The one local whose views `target = value`, written at `at`, replaces whole: what it held
    /// before is gone. `None` where it may be one of several places, or part of one whose other
    /// parts hold views too.
    pub(super) fn replaced_whole(
        &self,
        target: ExprId,
        through: bool,
        at: &[Origin],
    ) -> Option<LocalId> {
        let only = |origins: &[Origin]| {
            let mut places = origins.iter().filter(|o| !o.lender);
            let (Some(o), None) = (places.next(), places.next()) else { return None };
            let l = o.target.local;
            let whole = o.target.steps.is_empty()
                && !o.broad
                && o.payload.is_none()
                && l.index() < self.body.locals.len()
                && !self.stands_for_views.contains(&l);
            let l = if self.is_param(l) { Self::contents_of(l) } else { l };
            whole.then_some(l)
        };
        if through {
            return only(at);
        }
        // Down the fields, each the only one of its struct that can hold a view.
        let mut e = target;
        while let hir::ExprKind::Field { base, index } = self.body.expr(e).kind {
            let Ty::Named { sym, args } = self.body.ty(base).peeled_refs() else { return None };
            let fields = &self.table.struct_sig(*sym)?.fields;
            let tys = self.table.field_types(*sym, args, fields);
            if tys.iter().enumerate().any(|(i, t)| i != index && self.holds_views(t)) {
                return None;
            }
            e = base;
            if matches!(self.body.ty(base), Ty::Ref { .. }) {
                break;
            }
        }
        let hir::ExprKind::Local(local) = self.body.expr(e).kind else { return None };
        match self.body.ty(e) {
            Ty::Ref { .. } => match self.state.get(&local) {
                Some(v) if !v.unknown => only(&v.views),
                _ => None,
            },
            _ if self.is_param(local) => Some(Self::contents_of(local)),
            _ => Some(local),
        }
    }

    /// The constructor's `target = value` binds a reference field of the struct it makes, which
    /// refers to what `value` does from there on.
    pub(super) fn bound_field(&mut self, target: ExprId, value: &Value) {
        let hir::ExprKind::Field { base, index } = self.body.expr(target).kind else { return };
        let Ty::Named { sym, .. } = self.body.ty(base).peeled_refs() else { return };
        let Some(field) = self.table.struct_sig(*sym).and_then(|s| s.fields.get(index)) else {
            return;
        };
        let to: Vec<Origin> = value.views.iter().filter(|o| !o.lender).cloned().collect();
        if !value.unknown && !to.is_empty() {
            self.bound.insert(field.name.clone(), to);
        }
    }

    /// The expressions `target = value` names only to write there: the target, and what it is a
    /// field, a part or an element of. A dead view in one may be what the assignment replaces. Not
    /// the slice an element is in, `p[0] = 3`, which is read to find it.
    pub(super) fn only_written(&mut self, target: ExprId) {
        let mut e = target;
        loop {
            self.written_only.insert(e);
            e = match self.body.expr(e).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => base,
                hir::ExprKind::Index { base, .. }
                    if matches!(self.body.ty(base).peeled_refs(), Ty::Array { .. }) =>
                {
                    base
                }
                _ => break,
            };
        }
    }

    /// `target = value` replaces every view a local of the body's holds, so naming that local to do
    /// it reads none of them.
    pub(super) fn replaced_by(&mut self, target: ExprId) {
        let Some(local) = self.replaced_whole(target, false, &[]) else { return };
        let mut e = target;
        while let hir::ExprKind::Field { base, .. } = self.body.expr(e).kind {
            e = base;
        }
        if matches!(self.body.expr(e).kind, hir::ExprKind::Local(l) if l == local) {
            self.replaced.insert(e);
        }
    }

    /// What a call reaches through each of its inputs beyond the input itself: the views kept
    /// where the receiver is, and where each argument leads.
    pub(super) fn reached_by(
        &self,
        signature: &Signature,
        recv: Option<&Value>,
        args: &[Value],
    ) -> Reached {
        if !self.follows_views() {
            return Reached::default();
        }
        let through = |value: &Value| {
            let mut from = value.held_views();
            from.extend(value.places.iter().cloned());
            self.led_to(&from)
        };
        let recv = recv.map(through).filter(|r| !r.is_empty()).unwrap_or_default();
        let ty = signature.self_ty.as_ref().filter(|_| !recv.is_empty());
        let leads = ty.is_some_and(|t| self.leads_to_views(t, false));
        let further = if leads { self.led_to(&recv) } else { Vec::new() };
        let recv = if leads || ty.is_some_and(|t| self.is_view(t)) { recv } else { Vec::new() };
        let params = signature.sig.params.iter().enumerate().map(|(i, p)| {
            let led = args.get(i).map(through).unwrap_or_default();
            let leads = !led.is_empty() && self.leads_to_views(&p.ty, false);
            if leads {
                led
            } else {
                Vec::new()
            }
        });
        Reached { recv, further, params: params.collect() }
    }
}

/// What a call reaches through its inputs ([`Analysis::reached_by`]).
#[derive(Default)]
pub(super) struct Reached {
    /// The views kept where the receiver is, and all they lead to.
    pub recv: Vec<Origin>,
    /// What those lead to, alone.
    pub further: Vec<Origin>,
    pub params: Vec<Vec<Origin>>,
}
