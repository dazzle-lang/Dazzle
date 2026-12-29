//! Which of a function's homes a value is in, and which of them leave by another way.

use super::*;

impl Analysis<'_> {
    /// `owned` leaves for somewhere no clause names, in [`analyse_leaving`]'s walk.
    pub(super) fn homes_leave(&mut self, owned: &[usize], span: Span) {
        if let Some(left) = self.homes.as_mut().and_then(|h| h.left.as_mut()) {
            left.extend(owned.iter().map(|s| (*s, span)));
        }
    }

    /// What a call keeps of its inputs' memory that no clause of its callee's says, in
    /// [`analyse_leaving`]'s walk. A by-value argument no clause speaks of stays in the call or
    /// is the callee's to keep anywhere, as the region check takes it.
    pub(super) fn homes_left_by(
        &mut self,
        callee: &Callee,
        recv_value: Option<&Value>,
        args: &[ExprId],
        values: &[Value],
        call: ExprId,
    ) {
        if self.homes.as_ref().is_none_or(|h| h.left.is_none()) {
            return;
        }
        let span = self.body.expr(call).span;
        let signature = self.signature_at(callee, args, call);
        let made = matches!(callee, Callee::Ctor { .. });
        // `Rc(v)`, whose value another handle may keep: `std`'s other constructors hold what
        // they are given where they are.
        let counted = made && crate::placement::counts_handles(self.res, callee);
        if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
            if self.leaves_in_call(callee, args, None) {
                let owned = self.homes_of_receiver(*recv, recv_value);
                self.homes_leave(&owned, span);
            }
        }
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            let ty = self.body.ty(*a);
            if matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
                if self.leaves_in_call(callee, args, Some(i)) {
                    let owned = self.homes_under(*a);
                    self.homes_leave(&owned, span);
                }
                continue;
            }
            // An `Rc` is on the heap already.
            if !ty.has_params() && !crate::placement::keeps_allocator(self.table, self.res, ty) {
                continue;
            }
            if self.is_view(ty) && self.leaves_in_call(callee, args, Some(i)) {
                self.homes_taken_through(v, span);
            }
            let owned = self.passed(*a, v.clone()).all_owned();
            if owned.is_empty() || self.stays_in_call(callee, args, i) {
                continue;
            }
            let said = signature.as_ref().is_some_and(|s| {
                s.sig.params.get(i).is_some_and(|p| {
                    s.sig.ret_home.iter().any(|t| t.root.name == p.name)
                        || s.sig.sends.iter().any(|t| t.what.root.name == p.name)
                })
            });
            let held = made && !counted || crate::placement::boxes_argument(self.res, callee);
            if self.leaves_in_call(callee, args, Some(i)) || !(said || held) {
                self.homes_leave(&owned, span);
            }
        }
    }

    /// Whether argument `arg` of a constructor call becomes a field of the value it makes and
    /// nothing else, so the result is in its home, as the proposer reads it (T-0671).
    pub(super) fn ctor_keeps(&self, callee: &Callee, arg: usize) -> bool {
        match (self.staying, self.regions.as_ref().and_then(|r| r.module)) {
            (Some(staying), Some(module)) => staying.ctor_keeps(self.res, module, callee, arg),
            _ => false,
        }
    }

    /// The inputs a place is under (D-0097): a parameter or `self` it is a path of, through
    /// fields, elements and references, a static, or what a local reference views.
    pub(super) fn input_roots(&self, e: ExprId) -> Vec<LocalId> {
        match self.body.expr(e).kind {
            hir::ExprKind::Local(l) if self.body.params.contains(&l) => vec![l],
            hir::ExprKind::Local(l) => match self.state.get(&l) {
                Some(v) if matches!(self.body.local(l).ty, Ty::Ref { .. } | Ty::Ptr { .. }) => {
                    let mut roots: Vec<LocalId> = Vec::new();
                    for o in v.views.iter().chain(&v.places) {
                        let t = o.target.local;
                        let input = self.body.params.contains(&t) || static_of(t).is_some();
                        if input && !roots.contains(&t) {
                            roots.push(t);
                        }
                    }
                    roots
                }
                _ => Vec::new(),
            },
            hir::ExprKind::Static(sym) => vec![crate::ties::static_local(sym)],
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. } => self.input_roots(base),
            _ => Vec::new(),
        }
    }

    /// The homes of what is under a place: the input it is under, as a source, and what was
    /// stored into a local container it is a path of.
    pub(super) fn homes_under(&mut self, e: ExprId) -> Vec<usize> {
        let mut out = Vec::new();
        let inner = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => e,
        };
        for root in self.input_roots(inner) {
            let Some(h) = &mut self.homes else { break };
            if h.dests.contains(&root) {
                let s = h.source(root);
                if !out.contains(&s) {
                    out.push(s);
                }
            } else if let Some(v) = self.state.get(&root) {
                // A by-value parameter's value, in its own home.
                for s in &v.owned {
                    if !out.contains(s) {
                        out.push(*s);
                    }
                }
            }
        }
        if let Some(local) = self.local_root(inner) {
            if let Some(v) = self.state.get(&local) {
                for s in &v.owned {
                    if !out.contains(s) {
                        out.push(*s);
                    }
                }
            }
        }
        // What a view struct made here was lent is an input's, and not under it by any path.
        if let Some(local) = self.path_local(inner).filter(|_| self.goes_on(inner, &[], None)) {
            if let Some(v) = self.state.get(&local).cloned() {
                self.homes_taken_through(&v, self.body.expr(e).span);
            }
        }
        out
    }

    /// [`Self::homes_under`] the receiver `e`, of value `value`. What no local holds,
    /// `(l.pop() or List()).pop()`, has its homes in its own value (T-1575).
    fn homes_of_receiver(&mut self, e: ExprId, value: Option<&Value>) -> Vec<usize> {
        let mut out = self.homes_under(e);
        let refers = matches!(self.body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. });
        if let Some(v) = value.filter(|_| !refers && self.local_root(e).is_none()) {
            for s in v.all_owned() {
                if !out.contains(&s) {
                    out.push(s);
                }
            }
        }
        out
    }

    /// The local `e` is a path of, through fields, elements and references alike, where it is a
    /// value of the body's own or one it was given.
    pub(super) fn path_local(&self, e: ExprId) -> Option<LocalId> {
        match self.body.expr(e).kind {
            hir::ExprKind::Local(l) if !crate::ties::points(&self.body.local(l).ty) => Some(l),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. } => self.path_local(base),
            _ => None,
        }
    }

    /// What argument `e`, of value `value`, hands a callee (D-0097): a reference argument the
    /// homes of what it refers to, any other the homes of its own memory.
    fn homes_carried(&mut self, e: ExprId, value: &Value) -> Vec<usize> {
        if matches!(self.body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
            self.homes_under(e)
        } else {
            self.passed(e, value.clone()).all_owned()
        }
    }

    /// Memory in `owned`'s homes, handed to the place `dest` (D-0097): a send to each input
    /// it is under, or else held by the local container it is a path of.
    /// `to` is the rest of the path, which a clause says, and `what` the type of what is handed
    /// over, where it is known.
    pub(super) fn homes_give(
        &mut self,
        owned: &[usize],
        dest: ExprId,
        to: &[Step],
        what: Option<&Ty>,
        span: Span,
    ) {
        if owned.is_empty() || self.homes.is_none() {
            return;
        }
        let inner = match self.body.expr(dest).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => dest,
        };
        let roots = self.input_roots(inner);
        // A view is handed over with none of the memory it is of.
        let on = self.homes.as_ref().is_some_and(|h| h.left.is_some())
            && what.is_none_or(|t| crate::storing::owns(self.table, t))
            && self.goes_on(inner, to, what);
        let said: Vec<LocalId> = match on {
            true => roots.iter().copied().filter(|r| self.homes_said(*r, *r)).collect(),
            false => Vec::new(),
        };
        let homes = self.homes.as_mut().unwrap();
        let mut given = false;
        // Under an input it cannot be sent to, a `&` whose value a lock or an `Rc` lets change.
        let mut lost = false;
        // Put in a value this body was given, which holds it as one of its own would.
        let mut holder = None;
        for root in roots {
            if homes.dests.contains(&root) || static_of(root).is_some() {
                for s in owned {
                    homes.sent.push((*s, root, span));
                }
                // From one part of an input to what another part was lent, which its caller made
                // the input of, where the signature does not say it.
                if let (true, Some(left)) = (on && !said.contains(&root), &mut homes.left) {
                    let own = owned.iter().filter(|s| homes.sources[**s] == root);
                    left.extend(own.map(|s| (*s, span)));
                }
                given = true;
                lost |= static_of(root).is_some();
            } else if crate::ties::points(&self.body.local(root).ty)
                || self.body.local(root).name == "self"
            {
                // What a constructor puts in a field is in the value it makes.
                match self.body.owner {
                    BodyOwner::Ctor { .. } | BodyOwner::Copy(_) => given = true,
                    _ => lost = true,
                }
            } else {
                holder = Some(root);
            }
        }
        if lost || self.under_shared(inner) {
            lost = true;
            self.homes_leave(owned, span);
        }
        if given {
            return;
        }
        let to = holder.or_else(|| self.local_root(inner));
        if (to.is_none() || on) && !lost {
            self.homes_give_viewed(owned, inner, span);
        }
        if let Some(local) = to {
            let v = self.state.entry(local).or_default();
            for s in owned {
                if !v.owned.contains(s) {
                    v.owned.push(*s);
                }
            }
        }
    }

    /// Whether the path `e` goes through a handle several may hold, `x.shared.list`: what is
    /// put there lives as long as the last of them, whatever `x` is.
    fn under_shared(&self, e: ExprId) -> bool {
        let mut at = e;
        while let hir::ExprKind::Field { base, .. }
        | hir::ExprKind::TupleIndex { base, .. }
        | hir::ExprKind::Index { base, .. }
        | hir::ExprKind::Deref(base)
        | hir::ExprKind::Ref { place: base, .. } = self.body.expr(at).kind
        {
            at = base;
            if crate::placement::is_shared_handle(self.res, self.body.ty(at)) {
                return true;
            }
        }
        // `if let &mut x = h.shared`: what `x` is into is `h`, by way of its handle.
        let hir::ExprKind::Local(l) = self.body.expr(at).kind else { return false };
        let ty = &self.body.local(l).ty;
        if !matches!(ty, Ty::Ref { .. }) {
            return false;
        }
        let Some(v) = self.state.get(&l) else { return false };
        v.views.iter().chain(&v.places).any(|o| {
            let root = self.canonical(o.clone()).target.local;
            root != l && static_of(root).is_none() && {
                // The hidden handle an `if let` holds is one itself.
                let from = crate::ties::local_ty(self.body, self.table, root);
                crate::rc_writes::behind_handle(
                    self.table,
                    self.res,
                    from.peeled_refs(),
                    ty.peeled_refs(),
                )
            }
        })
    }

    /// Memory in `owned`'s homes, handed to a place `dest` that no input and no local's own path
    /// is: the locals a reference in it points into hold it, `for &mut x in xs { x.push(p) }`, and
    /// it has left where the walk does not know them, or where one is a handle's value.
    fn homes_give_viewed(&mut self, owned: &[usize], dest: ExprId, span: Span) {
        if self.homes.as_ref().is_none_or(|h| h.left.is_none()) {
            return;
        }
        let mut at = dest;
        let mut held_by = Vec::new();
        let known = loop {
            match self.body.expr(at).kind {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Ref { place: base, .. } => at = base,
                hir::ExprKind::Local(l) => {
                    let Some(v) = self.state.get(&l) else { break false };
                    // A guard is a value, and what is put through it goes to what it guards.
                    if !crate::ties::points(&self.body.local(l).ty)
                        && v.views.is_empty()
                        && !v.unknown
                    {
                        held_by.push(l);
                        break true;
                    }
                    for o in v.views.iter().chain(&v.places) {
                        held_by.push(self.canonical(o.clone()).target.local);
                    }
                    break !v.unknown && !held_by.is_empty();
                }
                // `self.storage().push(v)`: into what the reference the call returned is into.
                // It is into no `Rc`, whose value no function may return a reference to.
                hir::ExprKind::Call { .. } => {
                    let into = self.homes.as_ref().and_then(|h| h.returned_into.get(&at));
                    let Some(into) = into else { break false };
                    held_by.extend(into.iter().copied());
                    // `held.get_mut()` of a lock's guard: into what the guard is of.
                    for l in into {
                        let guards = static_of(*l).is_none()
                            && !self.body.params.contains(l)
                            && !crate::ties::points(&self.body.local(*l).ty);
                        if let (true, Some(v)) = (guards, self.state.get(l)) {
                            for o in v.views.iter().chain(&v.places) {
                                held_by.push(self.canonical(o.clone()).target.local);
                            }
                        }
                    }
                    break !held_by.is_empty();
                }
                _ => break false,
            }
        };
        let said = |l: &LocalId, s: &usize| {
            self.homes.as_ref().is_some_and(|h| self.homes_said(h.sources[*s], *l))
        };
        // What a static holds, or an `Rc` through the handle an `if let` keeps, outlives the body.
        let outlives = |l: &LocalId| {
            static_of(*l).is_some()
                || crate::placement::is_shared_handle(self.res, &self.body.local(*l).ty)
        };
        if !known || held_by.iter().any(outlives) {
            self.homes_leave(owned, span);
            return;
        }
        for l in held_by.iter().filter(|l| self.body.params.contains(l)) {
            let unsaid: Vec<usize> = owned
                .iter()
                .copied()
                .filter(|s| {
                    let own = self.homes.as_ref().is_some_and(|h| h.sources[*s] == *l);
                    // What it owns stays in it, unless it was lent somewhere to put it.
                    !said(l, s) && (!own || self.lends_somewhere(*l))
                })
                .collect();
            if !unsaid.is_empty() {
                self.homes_leave(&unsaid, span);
                return;
            }
        }
        held_by.retain(|l| !self.body.params.contains(l));
        for local in held_by {
            let v = self.state.entry(local).or_default();
            for s in owned {
                if !v.owned.contains(s) {
                    v.owned.push(*s);
                }
            }
        }
    }

    /// Whether the body's own `sends` says that memory of the input `from` goes to the input `to`.
    /// An input a signature may name is one the body's own must, as a place in it is.
    fn homes_said(&self, from: LocalId, to: LocalId) -> bool {
        if !self.homes.as_ref().is_some_and(|h| h.dests.contains(&to)) {
            return false;
        }
        let name = |l: LocalId| self.body.locals.get(l.index()).map(|l| l.name.as_str());
        body_signature(self.body, self.table, self.res).is_some_and(|s| {
            s.sig.sends.iter().any(|t| {
                Some(t.to.root.name.as_str()) == name(to)
                    && Some(t.what.root.name.as_str()) == name(from)
            })
        })
    }

    /// What a call does with its inputs' homes (D-0097), in the homes walk: what it sends
    /// from one argument to another, and which homes its result is in, kept for
    /// [`Self::call`] to add to the result.
    pub(super) fn homes_call(
        &mut self,
        callee: &Callee,
        recv_value: Option<&Value>,
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        let span = self.body.expr(expression).span;
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        let mut result: Vec<usize> = Vec::new();
        // A constructor's value is built from what it is given by value, as a struct
        // literal's is from its fields.
        if matches!(callee, Callee::Ctor { .. })
            || crate::placement::boxes_argument(self.res, callee)
        {
            for (a, v) in args.iter().zip(values) {
                if !matches!(self.body.ty(*a), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. }) {
                    result.extend(self.passed(*a, v.clone()).all_owned());
                }
            }
        }
        let signature = self.signature_at(callee, args, expression);
        if let Some(signature) = &signature {
            let scope = signature.scope(self.table, self.res);
            let carried_by = |cx: &mut Self, root: dz_check::ties::Root| -> Vec<usize> {
                match root {
                    dz_check::ties::Root::Param(i) => match (args.get(i), values.get(i)) {
                        (Some(a), Some(v)) => cx.homes_carried(*a, v),
                        _ => Vec::new(),
                    },
                    dz_check::ties::Root::SelfValue => match recv {
                        Some(r) => cx.homes_of_receiver(r, recv_value),
                        None => Vec::new(),
                    },
                    // A static's memory is the heap's, which outlives every home.
                    dz_check::ties::Root::Static(_) => Vec::new(),
                }
            };
            for send in &signature.sig.sends {
                let (Ok(what), Ok(to)) = (
                    dz_check::ties::resolve(&scope, &send.what),
                    dz_check::ties::resolve(&scope, &send.to),
                ) else {
                    continue;
                };
                let owned = carried_by(self, what.root);
                let of = crate::ties::path_ty(&scope, &send.what);
                match to.root {
                    dz_check::ties::Root::Param(j) => {
                        if let Some(a) = args.get(j) {
                            let to = self.clause_steps(signature, &send.to);
                            self.homes_give(&owned, *a, &to, of.as_ref(), span);
                        }
                    }
                    dz_check::ties::Root::SelfValue => {
                        if let Some(r) = recv {
                            let to = self.clause_steps(signature, &send.to);
                            self.homes_give(&owned, r, &to, of.as_ref(), span);
                        }
                    }
                    dz_check::ties::Root::Static(sym) => {
                        if let Some(h) = &mut self.homes {
                            for s in &owned {
                                h.sent.push((*s, crate::ties::static_local(sym), span));
                            }
                            if let Some(left) = &mut h.left {
                                left.extend(owned.iter().map(|s| (*s, span)));
                            }
                        }
                    }
                }
            }
            for path in &signature.sig.ret_home {
                if let Ok(tie) = dz_check::ties::resolve(&scope, path) {
                    result.extend(carried_by(self, tie.root));
                }
            }
        }
        result.sort_unstable();
        result.dedup();
        self.homes_result = result;
    }

    /// `target = value` in the homes walk (D-0097): what `value`'s memory is in goes under
    /// whatever input `target` is a path of, or into the local it is a path of.
    pub(super) fn homes_assign(
        &mut self,
        target: ExprId,
        op: hir::AssignOp,
        value: &Value,
        span: Span,
    ) {
        if self.homes.is_none() {
            return;
        }
        let owned = value.all_owned();
        if !self.input_roots(target).is_empty() {
            let of = self.body.ty(target).peeled_refs().clone();
            self.homes_give(&owned, target, &[], Some(&of), span);
            return;
        }
        let whole = op == hir::AssignOp::Assign
            && matches!(self.body.expr(target).kind, hir::ExprKind::Local(_));
        if let Some(local) = self.local_root(target) {
            let v = self.state.entry(local).or_default();
            if whole {
                v.owned = owned;
            } else {
                for s in owned {
                    if !v.owned.contains(&s) {
                        v.owned.push(s);
                    }
                }
            }
        }
    }
}
