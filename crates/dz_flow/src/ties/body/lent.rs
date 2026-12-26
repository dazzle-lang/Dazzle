//! What a view struct was lent by `&mut`, which what is put through it goes to (T-1321).

use super::*;

/// Where what is put in a place of a value is ([`Analysis::lent_at`]).
#[derive(Clone, Debug)]
pub(super) enum Lent {
    /// In the value.
    Own,
    /// Behind the `&mut` kept at this place in it.
    Behind(Place),
    /// In the value, or behind one it keeps: the walk cannot tell.
    Maybe,
}

fn lends(ty: &Ty) -> bool {
    matches!(ty, Ty::Ref { mutable: true, .. } | Ty::Slice { mutable: true, .. })
}

impl Analysis<'_> {
    /// Whether a view put at `place` stays in the value it is a path of, or goes behind a `&mut`
    /// that value keeps, to memory somebody else sees. `slot` when the place itself is given
    /// another value, a `&mut` or not, and nothing is written through it.
    pub(super) fn lent_at(&self, place: &Place, slot: bool) -> Lent {
        let ty = crate::ties::root_ty(self.body, self.table, place.local);
        // What a parameter refers to is where its paths start.
        let ty = if let Ty::Ref { inner, .. } = &ty { &**inner } else { &ty };
        let leads = |ty: &Ty| self.leads_to_views(ty, true);
        match self.lent_below(ty, &place.steps, slot, &leads) {
            (Lent::Behind(_), at) => {
                Lent::Behind(Place { local: place.local, steps: place.steps[..at].to_vec() })
            }
            (other, _) => other,
        }
    }

    /// [`Self::lent_at`] of the path `steps` from a value of type `ty`, and how much of the path
    /// comes before what is behind the `&mut`. `leads` says whether something in a value of a type
    /// may take what is put there on.
    fn lent_below(
        &self,
        ty: &Ty,
        steps: &[Step],
        slot: bool,
        leads: &dyn Fn(&Ty) -> bool,
    ) -> (Lent, usize) {
        let behind = |at: usize| (Lent::Behind(Place::local(LocalId(0))), at);
        let mut ty = ty.clone();
        for (i, step) in steps.iter().enumerate() {
            if lends(&ty) {
                return behind(i);
            }
            let next = match step {
                Step::Field(name) => crate::ties::part_of(self.table, &ty, name),
                Step::Elements | Step::Element(_) => match ty.peeled() {
                    Ty::Array { elem, .. } | Ty::Slice { elem, .. } => Some((**elem).clone()),
                    t => dz_check::ties::path_element(self.table, t),
                },
                Step::Storage | Step::Part(_) => continue,
            };
            match next {
                Some(t) => ty = t,
                None if leads(&ty) => return (Lent::Maybe, 0),
                None => return (Lent::Own, 0),
            }
        }
        match () {
            _ if slot => (Lent::Own, 0),
            _ if lends(&ty) => behind(steps.len()),
            _ if leads(&ty) => (Lent::Maybe, 0),
            _ => (Lent::Own, 0),
        }
    }

    /// Whether a value of `ty` keeps a `&mut` to something that owns memory, and may hold a value
    /// of `given` where that is known.
    fn lends_owner(&self, ty: &Ty, given: Option<&Ty>, inside: &mut Vec<Ty>) -> bool {
        let mut all = |tys: &[Ty]| tys.iter().any(|t| self.lends_owner(t, given, inside));
        match ty {
            Ty::Ref { mutable: true, inner } | Ty::Slice { mutable: true, elem: inner } => {
                match given {
                    Some(g) => may_hold(self.table, inner, g),
                    None => crate::storing::owns(self.table, inner) || inner.has_params(),
                }
            }
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                all(std::slice::from_ref(&**inner))
            }
            Ty::Tuple(parts) => all(parts),
            // May be a `&mut` itself.
            Ty::Param(_) | Ty::Assoc(_) => self.table.placed_as_view(ty),
            Ty::Named { sym, args } => {
                if inside.len() > 16 || inside.contains(ty) {
                    return inside.len() > 16;
                }
                inside.push(ty.clone());
                let mut found = args.iter().any(|t| self.lends_owner(t, given, inside));
                if !found && self.table.is_view_struct(*sym) {
                    let fields: Vec<Ty> = self
                        .table
                        .with_bases(*sym)
                        .into_iter()
                        .filter_map(|owner| {
                            let s = self.table.struct_sig(owner)?;
                            let own = self.table.args_as(*sym, args, owner);
                            Some(self.table.field_types(owner, &own, &s.fields))
                        })
                        .flatten()
                        .collect();
                    found = fields.iter().any(|t| self.lends_owner(t, given, inside));
                }
                inside.pop();
                found
            }
            _ => false,
        }
    }

    /// Whether memory put at `steps` in the place `e` may go behind a `&mut` that a value on the
    /// way keeps, and so out of the local or the parameter the place is a path of: into what the
    /// view struct `g` was lent, by `g.out.push(v)` or a method of `g` that does it. `given` is the
    /// type of what is put there, where it is known.
    pub(super) fn goes_on(&self, e: ExprId, steps: &[Step], given: Option<&Ty>) -> bool {
        let e = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => e,
        };
        let leads = |ty: &Ty| self.lends_owner(ty, given, &mut Vec::new());
        let mut at = e;
        let mut ty = self.body.ty(e).clone();
        loop {
            match self.body.expr(at).kind {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. } => {
                    if lends(self.body.ty(at)) {
                        return true;
                    }
                    at = base;
                }
                hir::ExprKind::Deref(base) | hir::ExprKind::Ref { place: base, .. } => at = base,
                _ => break,
            }
        }
        // A name for a place in an input: `let o = &mut self.out`.
        if let hir::ExprKind::Local(l) = self.body.expr(at).kind {
            if !self.is_param(l) && matches!(self.body.local(l).ty, Ty::Ref { .. }) {
                let known = self.state.get(&l).map(Value::held_views).unwrap_or_default();
                let through = known.into_iter().filter(|o| !o.lender).any(|o| {
                    if static_of(o.target.local).is_some()
                        || o.target.local.index() >= self.body.locals.len()
                    {
                        return false;
                    }
                    let root = crate::ties::root_ty(self.body, self.table, o.target.local);
                    let root = if let Ty::Ref { inner, .. } = &root { &**inner } else { &root };
                    let lent = self.lent_below(root, &o.target.steps, false, &leads).0;
                    !matches!(lent, Lent::Own)
                });
                if through {
                    return true;
                }
            }
        }
        if let Ty::Ref { inner, .. } = &ty {
            ty = (**inner).clone();
        }
        !matches!(self.lent_below(&ty, steps, false, &leads).0, Lent::Own)
    }

    /// The body's locals that memory of type `given`, put at `steps` in the place `e`, may then be
    /// in: the one the place is a path of, or, where it goes on through a `&mut` that one keeps,
    /// each it was lent. `None` where one of them may be somebody else's.
    pub(super) fn put_in(
        &self,
        e: ExprId,
        steps: &[Step],
        given: Option<&Ty>,
    ) -> Option<Vec<LocalId>> {
        if !self.goes_on(e, steps, given) {
            return self.local_root(e).map(|l| vec![l]);
        }
        let own = self.path_local(e).filter(|l| !self.body.params.contains(l))?;
        let value = self.state.get(&own).filter(|v| !v.unknown)?;
        let views: Vec<Origin> = value.held_views().into_iter().filter(|o| !o.lender).collect();
        if views.is_empty() {
            return None;
        }
        // It may stay in the value as well.
        let mut out = vec![own];
        for o in self.led_to(&views).into_iter().chain(views) {
            let at = self.canonical(o).target.local;
            if static_of(at).is_some() || at.index() >= self.body.locals.len() {
                return None;
            }
            let ty = &self.body.local(at).ty;
            // The text another field views takes nothing in.
            let holds = given.is_none_or(|g| may_hold(self.table, ty.peeled_refs(), g));
            if !holds && !self.is_view(ty) {
                continue;
            }
            if self.body.params.contains(&at) || crate::ties::points(ty) {
                return None;
            }
            if !out.contains(&at) {
                out.push(at);
            }
        }
        Some(out)
    }

    /// Whether what `local` is, or refers to, keeps a `&mut` to something that owns memory.
    pub(super) fn lends_somewhere(&self, local: LocalId) -> bool {
        let ty = &self.body.local(local).ty;
        let ty = if let Ty::Ref { inner, .. } = ty { &**inner } else { ty };
        self.lends_owner(ty, None, &mut Vec::new())
    }

    /// The path of a clause as steps from its root, as far as the first tie, which names memory
    /// that what comes before it leads to.
    pub(super) fn clause_steps(&self, signature: &Signature, path: &TiePath) -> Vec<Step> {
        let scope = signature.scope(self.table, self.res);
        let steps = dz_check::ties::resolve(&scope, path).map(|t| t.steps).unwrap_or_default();
        steps
            .iter()
            .map_while(|s| match s {
                dz_check::ties::Step::Field(name) => Some(Step::Field(name.clone())),
                dz_check::ties::Step::Elements => Some(Step::Elements),
                _ => None,
            })
            .collect()
    }

    /// The inputs that a local view struct, whose value is `value`, was lent: what is taken out
    /// through it is theirs.
    fn lent_inputs(&self, value: &Value) -> Vec<LocalId> {
        let from: Vec<Origin> = value.views.iter().chain(&value.places).cloned().collect();
        let mut out = Vec::new();
        for o in self.led_to(&from).into_iter().chain(value.held_views()).chain(from) {
            let t = self.canonical(o).target.local;
            if self.homes.as_ref().is_some_and(|h| h.dests.contains(&t)) && !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// In [`analyse_leaving`]'s walk, memory is taken out of what `value`, a view struct made
    /// here, was lent. Which of what it was lent is not told apart, so no clause names it, and the
    /// caller keeps what is in each on the heap (T-1321).
    pub(super) fn homes_taken_through(&mut self, value: &Value, span: Span) {
        if self.homes.as_ref().is_none_or(|h| h.left.is_none()) {
            return;
        }
        for input in self.lent_inputs(value) {
            let Some(h) = &mut self.homes else { return };
            let source = h.source(input);
            self.homes_leave(&[source], span);
        }
    }
}
