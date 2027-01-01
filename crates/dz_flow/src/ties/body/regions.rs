//! Which values may be built in a region, and what refuses one (spec §6.7).

use super::*;

impl Analysis<'_> {
    /// The local whose container argument `arg` of a call to `callee` is stored into, when
    /// the callee stores it into its receiver ([`Staying::stores`]) and the receiver is a
    /// by-value path from a local (T-0145).
    pub(super) fn stored_into(
        &self,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
        expression: ExprId,
    ) -> Option<Vec<LocalId>> {
        let (staying, module) = (self.staying?, self.regions.as_ref()?.module?);
        if staying.stores(self.res, module, callee, arg).is_none()
            && !sends_to_self(self.table, callee, arg)
        {
            return None;
        }
        let Callee::Method { recv, .. } = callee else { return None };
        let to = self.signature_at(callee, args, expression).and_then(|s| {
            let given = s.sig.params.get(arg)?.name.clone();
            let send = s.sig.sends.iter().find(|x| x.what.root.name == given)?;
            Some(self.clause_steps(&s, &send.to))
        });
        self.put_in(*recv, &to.unwrap_or_default(), Some(self.body.ty(args[arg])))
    }

    /// Whether the callee's clauses say all that a by-value argument `i` can become, and it
    /// is followed there (T-0579): stored in each local container a `sends` hands it to,
    /// lent `&mut` (`keep(&mut names, name)`, `sends name to names`), or the call's result,
    /// `-> String in (a@home, b@home)`, which [`Self::region_clauses`] gives the regions
    /// of. A function's body keeps an argument past the call only where its clauses say
    /// (D-0097), so what is not one of those is dropped in the call.
    pub(super) fn placed_by_clauses(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        i: usize,
        value: &Value,
        expression: ExprId,
    ) -> bool {
        let arg = args[i];
        if self.is_copy(arg) {
            return false;
        }
        let Some(signature) = self.signature_at(callee, args, expression) else { return false };
        let sig = &signature.sig;
        let Some(param) = sig.params.get(i) else { return false };
        if matches!(
            param.ty,
            Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Slice { .. }
        ) {
            return false;
        }
        let in_result =
            sig.ret_home.iter().any(|t| t.module.is_empty() && t.root.name == param.name)
                || self.ctor_keeps(callee, i);
        let mut stores = Vec::new();
        for send in sig.sends.iter().filter(|s| s.what.root.name == param.name) {
            if !send.what.steps.is_empty() || !send.what.module.is_empty() {
                return false;
            }
            let Some(j) = sig.params.iter().position(|p| p.name == send.to.root.name) else {
                return false;
            };
            let Some(&to) = args.get(j) else { return false };
            let hir::ExprKind::Ref { mutable: true, place, .. } = self.body.expr(to).kind else {
                return false;
            };
            let steps = self.clause_steps(&signature, &send.to);
            let given = Some(self.body.ty(arg));
            let Some(containers) = self.put_in(place, &steps, given) else { return false };
            stores.extend(containers);
        }
        if !in_result && stores.is_empty() {
            return false;
        }
        for container in stores {
            self.region_store(container, arg, value, expression);
        }
        true
    }

    /// `value`, argument `arg` of `call`, stored into the container in `container`: it may
    /// go only into one declared inside each of its regions' blocks, as for an assignment
    /// ([`Self::region_assign`]), and the container then holds it.
    pub(super) fn region_store(
        &mut self,
        container: LocalId,
        arg: ExprId,
        value: &Value,
        call: ExprId,
    ) {
        let owned = self.passed(arg, value.clone()).all_owned();
        self.region_keep(container, owned, call);
    }

    /// [`Self::region_store`] of what is in the regions `owned`: an argument's own, or what a
    /// `sends` hands on from a place `call` is lent.
    fn region_keep(&mut self, container: LocalId, owned: Vec<usize>, call: ExprId) {
        if owned.is_empty() {
            return;
        }
        let span = self.body.expr(call).span;
        let Some(regions) = &mut self.regions else { return };
        // A value in the home of what the view struct `container` views is the caller's from
        // here on (D-0097, T-1435).
        let at_home = |site: &usize| regions.home_input.get(*site) == Some(&Some(container));
        let owned: Vec<usize> = owned.into_iter().filter(|site| !at_home(site)).collect();
        let declared = regions.frames.get(&container).copied();
        let refused: Vec<usize> = owned
            .iter()
            .copied()
            .filter(|site| {
                // A value in an owner arena belongs in that one container (T-0120).
                if let Some(c) = regions.arena_of.get(*site).copied().flatten() {
                    return c != container;
                }
                if regions.home_input.get(*site).copied().flatten().is_some() {
                    return true;
                }
                match (declared, regions.active.get(&regions.sites[*site].1)) {
                    (Some(at), Some(frame)) => at < *frame,
                    _ => true,
                }
            })
            .collect();
        for site in &owned {
            regions.stored.insert((container, *site));
        }
        let recv = match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => *recv,
            _ => call,
        };
        self.refuse(&refused, Refusal::Stored(recv), span);
        let v = self.state.entry(container).or_default();
        for site in owned {
            if !v.owned.contains(&site) {
                v.owned.push(site);
            }
        }
    }

    /// The regions stored into the container a call takes an element out of: a `&mut self`
    /// method whose result owns memory, on a by-value path from a local (T-0145).
    pub(super) fn taken_out(&self, callee: &Callee, call: ExprId) -> Vec<usize> {
        let Some(regions) = &self.regions else { return Vec::new() };
        let Callee::Method { recv, owner, name, .. } = callee else { return Vec::new() };
        let mutates = self
            .table
            .methods_sig(*owner)
            .and_then(|s| s.methods.get(name))
            .is_some_and(|sig| sig.takes_self == Some(true));
        if !mutates || !crate::storing::owns(self.table, self.body.ty(call)) {
            return Vec::new();
        }
        let Some(container) = self.local_root(*recv) else { return Vec::new() };
        let Some(v) = self.state.get(&container) else { return Vec::new() };
        v.owned.iter().copied().filter(|s| regions.stored.contains(&(container, *s))).collect()
    }

    /// `&mut place`: what was stored into a container under it is lost (T-0145).
    pub(super) fn lend(&mut self, place: ExprId, span: Span) {
        let Some(regions) = &self.regions else { return };
        let Some(container) = self.local_root(place) else { return };
        let Some(v) = self.state.get(&container) else { return };
        let lost: Vec<usize> =
            v.owned.iter().copied().filter(|s| regions.stored.contains(&(container, *s))).collect();
        self.lost(&lost, "lent as `&mut` once stored", span);
    }

    /// Whether the site `call` may be made on every pass of a loop its region outlives
    /// (T-0145): its value, or a value holding it, is the argument a method keeps on every
    /// call, stored into a local's container that keeps everything stored into it
    /// ([`crate::storing::keeps`]). The region then grows only as the container does.
    fn kept_each_pass(&self, call: ExprId) -> bool {
        let (Some(staying), Some(module)) =
            (self.staying, self.regions.as_ref().and_then(|r| r.module))
        else {
            return false;
        };
        let body = self.body;
        let parent = crate::placement::value_parents(body);
        // `format!`'s text is stored as the macro's value (T-0149).
        let from = crate::placement::formatted_by(body, call).unwrap_or(call);
        let top = crate::placement::held_top(body, self.res, &parent, from);
        // The argument itself, or a `let`'s value moved into the call as surely
        // ([`crate::storing::stored_after_let`]), or a failed call's error, bound by
        // `{ e -> … }` and stored by the clause's first statements (T-0617).
        let bound = match parent.get(&call).map(|(p, _)| &body.expr(*p).kind) {
            Some(hir::ExprKind::Or {
                operand,
                clause: hir::OrClause::Block { binding: Some(b), body: clause },
            }) if *operand == call => {
                crate::storing::stored_in_order(body, *b, &body.block(*clause).stmts)
            }
            _ => None,
        };
        let (p, i) = match (bound, parent.get(&top)) {
            (Some(found), _) => found,
            (None, Some(&(p, _))) => {
                let hir::ExprKind::Call { args, .. } = &body.expr(p).kind else { return false };
                let Some(i) = args.iter().position(|a| *a == top) else { return false };
                (p, i)
            }
            (None, None) => match crate::storing::stored_after_let(body, top) {
                Some(found) => found,
                None => return false,
            },
        };
        let hir::ExprKind::Call { callee, .. } = &body.expr(p).kind else { return false };
        // Kept on every call, or added under a lookup that found nothing (T-0149).
        match staying.stores(self.res, module, callee, i) {
            Some(true) => {}
            Some(false) if crate::storing::adds_new(body, self.res, p) => {}
            _ => return false,
        }
        let Callee::Method { recv, .. } = callee else { return false };
        self.local_root(*recv).is_some_and(|l| crate::storing::keeps(body, self.table, self.res, l))
    }

    /// Whether the site `call`, in the region of the block at `frame`, may be made on every
    /// pass of the loops that region outlives (T-0146): its value is kept by a local that
    /// grows from itself ([`crate::storing::grown_by`]), declared outside each of those
    /// loops, so it lives from one pass to the next and nothing a pass makes dies with it.
    fn grown_each_pass(&self, call: ExprId, frame: usize) -> bool {
        let Some(regions) = &self.regions else { return false };
        let body = self.body;
        let parent = crate::placement::value_parents(body);
        let top = crate::placement::held_top(body, self.res, &parent, call);
        let Some(y) = crate::storing::grown_by(body, self.table, self.res, top) else {
            return false;
        };
        let Some(&declared) = regions.frames.get(&y) else { return false };
        self.loops.iter().filter(|l| frame < l.scope_depth).all(|l| declared < l.scope_depth)
    }

    /// `value`, computed by `e`, goes where the walk does not follow it: every region in it
    /// is refused. A copy carries none of them, only its own when it is a site (T-0140).
    pub(super) fn sink(&mut self, e: ExprId, value: &Value, why: Refusal) {
        let Some(regions) = &self.regions else {
            if self.homes.as_ref().is_some_and(|h| h.left.is_some()) && !self.is_copy(e) {
                self.homes_leave(&value.all_owned(), self.body.expr(e).span);
            }
            return;
        };
        if self.is_copy(e) {
            if let Some(&site) = regions.by_call.get(&e) {
                regions_seen(&mut self.regions, site);
                self.refuse(&[site], why, self.body.expr(e).span);
            }
            return;
        }
        let owned = value.all_owned();
        self.refuse(&owned, why, self.body.expr(e).span);
    }

    /// Regions lost where the walk gives up on a value.
    pub(super) fn lost(&mut self, owned: &[usize], what: &'static str, at: Span) {
        self.refuse(owned, Refusal::Unfollowed(what), at);
    }

    pub(super) fn refuse(&mut self, owned: &[usize], why: Refusal, at: Span) {
        let Some(regions) = &mut self.regions else { return };
        for site in owned {
            if let Some(slot @ None) = regions.refused.get_mut(*site) {
                *slot = Some(RegionRefusal { why: why.clone(), at });
            }
        }
    }

    /// A call's result: in its region when the call is a proposed site. A site that can
    /// run more than once while its region lives is refused (T-0117's loop rule): that is
    /// one inside a loop its region's block encloses, such as a `while` condition.
    pub(super) fn region_site(&mut self, call: ExprId, mut value: Value) -> Value {
        let Some(regions) = &self.regions else { return value };
        let Some(&site) = regions.by_call.get(&call) else { return value };
        regions_seen(&mut self.regions, site);
        let regions = self.regions.as_ref().unwrap();
        // A home is the caller's: no block of this body releases it, and a value built on
        // every pass into it is kept by the container it is given to.
        if regions.home_input.get(site).copied().flatten().is_some() {
            value.owned.push(site);
            return value;
        }
        // An owner arena is reset when its container is cleared, which frees what each
        // pass made whether or not the container kept it.
        if regions.arena_of.get(site).copied().flatten().is_some() {
            value.owned.push(site);
            return value;
        }
        let block = regions.sites[site].1;
        let span = self.body.expr(call).span;
        match regions.active.get(&block).copied() {
            // A result's placement is there before the body's block is, for `: Base(…)`.
            None if regions.results[site] => {}
            None => self.refuse(&[site], Refusal::Unfollowed("outside its region's block"), span),
            Some(frame) => {
                // What a pass makes in one of two regions used in turn is gone by the next but one.
                let in_turn = regions.turns.iter().any(|t| t.fresh == site);
                if self.loops.last().is_some_and(|l| frame < l.scope_depth)
                    && !in_turn
                    && !self.kept_each_pass(call)
                    && !self.grown_each_pass(call, frame)
                    && !crate::placement::returned_at_once(self.body, self.res, call)
                    && !crate::placement::error_returned_at_once(
                        self.body, self.table, self.res, call,
                    )
                {
                    self.refuse(&[site], Refusal::EveryPass, span);
                }
            }
        }
        value.owned.push(site);
        value
    }

    /// `: Base(…)`: its value becomes the fields `self` inherits, so what it is built in
    /// is what `self` holds from then on, as [`Self::region_assign`] says of a field a
    /// constructor builds. Only the result's placement lives where `self` does.
    pub(super) fn base_init(&mut self, init: ExprId) {
        let args = match &self.body.expr(init).kind {
            hir::ExprKind::Call { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let first = self.seen.len();
        self.seen.extend(args.iter().map(|a| (*a, None)));
        let value = self.expr(init);
        let given = self.seen.split_off(first);
        self.kept_in_base(init, given);
        let Some(regions) = &self.regions else { return };
        let (kept, lost): (Vec<usize>, Vec<usize>) =
            value.all_owned().into_iter().partition(|s| regions.results[*s]);
        self.lost(&lost, "kept by the base", self.body.expr(init).span);
        if let Some(me) = self.self_local().filter(|_| !kept.is_empty()) {
            self.state.entry(me).or_default().owned.extend(kept);
        }
    }

    /// `target = value`: a region may go only into a place rooted at a local declared
    /// inside its block, reached without a pointer, a reference or an index. Anything else
    /// — a field of `self` or of a parameter, an element, a static — outlives the block.
    pub(super) fn region_assign(
        &mut self,
        target: ExprId,
        op: hir::AssignOp,
        value: &Value,
        span: Span,
    ) {
        if self.regions.is_none() {
            return;
        }
        let owned = value.all_owned();
        let whole = op == hir::AssignOp::Assign
            && matches!(self.body.expr(target).kind, hir::ExprKind::Local(_));
        let root = self.local_root(target);
        if owned.is_empty() {
            // The old value, and whatever region it was in, is gone.
            if let (true, Some(local)) = (whole, root) {
                if let Some(v) = self.state.get_mut(&local) {
                    v.owned.clear();
                }
            }
            return;
        }
        if op != hir::AssignOp::Assign {
            self.lost(&owned, "used by an operator", span);
            return;
        }
        // Written through a `&mut` a value keeps, `h.k = v`, it is in each local that was lent.
        let of = self.body.ty(target).peeled_refs().clone();
        let mut into = match root {
            Some(l) => vec![l],
            None => self.put_in(target, &[], Some(&of)).unwrap_or_default(),
        };
        let regions = self.regions.as_ref().unwrap();
        // The one that lives longest is what it may not outlive.
        let frames: Option<Vec<_>> = into.iter().map(|l| regions.frames.get(l).copied()).collect();
        let declared = frames.and_then(|f| f.into_iter().min());
        // A constructor building a field of the value it makes (round 3): what is in the
        // result placement may go there, since the value lives where it does. `self`
        // then holds it, so moving the field out later is followed like any other value.
        let into_self = into.is_empty()
            && matches!(self.body.owner, BodyOwner::Ctor { .. } | BodyOwner::Copy(_))
            && crate::placement::self_field(self.body, target);
        let refused: Vec<usize> = owned
            .iter()
            .copied()
            .filter(|site| {
                // A value in an owner arena may go only into its container: assigned
                // anywhere, it could outlive the next reset (T-0120).
                if regions.arena_of.get(*site).copied().flatten().is_some() {
                    return true;
                }
                if into_self && regions.results[*site] {
                    return false;
                }
                let block = regions.sites[*site].1;
                match (declared, regions.active.get(&block)) {
                    (Some(at), Some(frame)) => at < *frame,
                    _ => true,
                }
            })
            .collect();
        self.refuse(&refused, Refusal::Stored(target), span);
        if into_self {
            into = self.self_local().into_iter().collect();
        }
        for local in into {
            let v = self.state.entry(local).or_default();
            if whole {
                v.owned.clear();
            }
            for site in &owned {
                if !v.owned.contains(site) {
                    v.owned.push(*site);
                }
            }
        }
    }

    /// `target = value` where `target` is a local with two regions used in turn (T-0398): the new
    /// value is in the one the old is not in, and the old one's is emptied. So nothing but the
    /// local may hold a value of either: what it held itself is dropped here, and a value made
    /// for it since it was last assigned would be in the region the next assignment empties.
    /// Gives `value` as the local holds it from here on.
    pub(super) fn turned(
        &mut self,
        target: ExprId,
        op: hir::AssignOp,
        mut value: Value,
        span: Span,
    ) -> Value {
        let Some(regions) = &self.regions else { return value };
        let hir::ExprKind::Local(local) = self.body.expr(target).kind else { return value };
        if op != hir::AssignOp::Assign || !regions.turns.iter().any(|t| t.local == local) {
            return value;
        }
        let turns = || regions.turns.iter().filter(|t| t.local == local);
        let mut found: Vec<usize> = Vec::new();
        for (l, v) in &self.state {
            if *l != local {
                let held = v.all_owned();
                found.extend(
                    held.into_iter().filter(|s| turns().any(|t| t.fresh == *s || t.held == *s)),
                );
            }
        }
        for v in &self.held {
            let held = v.all_owned();
            found.extend(
                held.into_iter().filter(|s| turns().any(|t| t.fresh == *s || t.held == *s)),
            );
        }
        // A part of the old value kept in the new one: `list = Node{ next: list.next }`.
        found.extend(value.all_owned().into_iter().filter(|s| turns().any(|t| t.held == *s)));
        let now: Vec<(usize, usize)> = turns().map(|t| (t.fresh, t.held)).collect();
        self.refuse(&found, Refusal::Replaced(local), span);
        value.rename_owned(&now);
        let held = value.all_owned();
        if let Some(regions) = &mut self.regions {
            regions.stored.extend(held.into_iter().map(|s| (local, s)));
        }
        value
    }

    /// What a call's clauses do with the regions of what it is lent (D-0097, T-0200 stage 4).
    /// A callee may build into the home of a container its `sends` hands something to, so
    /// that container is marked [`Regions::built_into`]. What a `sends` hands on from a lent
    /// container goes with that container's regions: into a local container, which must die
    /// within them ([`Self::region_store`]), or under an input or a static, which outlives
    /// them all, so they are refused. A result its callee says is `in x@home` is in the
    /// regions of what `x` is.
    pub(super) fn region_clauses(
        &mut self,
        callee: &Callee,
        recv_value: Option<&Value>,
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        let Some(signature) = self.signature_at(callee, args, expression) else {
            return;
        };
        let unfollowed = Value { unknown: true, ..Value::default() };
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
            _ => None,
        };
        let sig = &signature.sig;
        // A function of the program's own may build into the home of any container it is
        // lent `&mut`, with nothing in its signature to say so: a value it makes is not
        // sent from an input. `std`'s methods only move what they are given.
        let program_callee = match callee {
            Callee::Fn { sym, .. } => self.res.symbol(*sym).module != self.res.prelude,
            Callee::Method { owner, .. }
            | Callee::BaseMethod { owner, .. }
            | Callee::Assoc { owner, .. }
            | Callee::Ctor { owner, .. } => self.res.symbol(*owner).module != self.res.prelude,
            // Any implementation may be the program's, whatever module declares the trait.
            Callee::TraitFn { .. } | Callee::Value(_) => true,
        };
        if program_callee {
            // Lent `&mut` directly, or through a local `&mut` reference to it.
            // What owns no memory, a counter or a random number's state, has no home to
            // build in.
            let builds =
                |cx: &Self, e: ExprId| crate::storing::owns(cx.table, cx.body.ty(e).peeled_refs());
            let mut containers: Vec<LocalId> = Vec::new();
            for (a, v) in args.iter().zip(values) {
                if matches!(self.body.ty(*a), Ty::Ref { mutable: true, .. }) && builds(self, *a) {
                    containers.extend(self.containers_of(*a, v));
                }
            }
            if let (Some(r), Some(true)) = (recv.filter(|r| builds(self, *r)), sig.takes_self) {
                containers.extend(self.containers_of(r, recv_value.unwrap_or(&unfollowed)));
            }
            // One it is given by value, and may hand back, it may have filled where it is: that a
            // container was made empty here says nothing of it any more (T-1577).
            let given: Vec<usize> = (args.iter().zip(values))
                .filter(|(a, _)| !matches!(self.body.ty(**a), Ty::Ref { .. } | Ty::Ptr { .. }))
                .flat_map(|(_, v)| v.all_owned())
                .collect();
            if let Some(r) = &mut self.regions {
                r.built_into.extend(containers);
                given.iter().for_each(|s| {
                    r.empty.remove(s);
                });
            }
        }
        // A clause path's root, as the expression the call gives it.
        let arg_of = |name: &str| -> Option<ExprId> {
            if name == "self" {
                return recv;
            }
            let i = sig.params.iter().position(|p| p.name == name)?;
            args.get(i).copied()
        };
        let value_of = |e: ExprId| -> &Value {
            if Some(e) == recv {
                return recv_value.unwrap_or(&unfollowed);
            }
            args.iter().position(|a| *a == e).and_then(|i| values.get(i)).unwrap_or(&unfollowed)
        };
        // A method of `std`'s container keeps its array: what leaves is an element.
        let own_array = |e: ExprId| -> Option<Ty> {
            let method = matches!(callee, Callee::Method { .. } | Callee::BaseMethod { .. });
            (method && !program_callee).then(|| self.body.ty(e).peeled_refs().clone())
        };
        let mut result = Vec::new();
        // A constructor's argument it makes a field of the value (T-0671), as `in a@home`. A
        // copy carries none of the regions of what it copies, only its own site's
        // ([`Self::passed`]), which is the one the value now holds (T-0727).
        for (i, v) in values.iter().enumerate() {
            if self.ctor_keeps(callee, i) {
                let kept = self.passed(args[i], v.clone());
                result.extend(kept.all_owned());
            }
        }
        // What a constructor of the program's own takes out of a place it is lent `&mut` is in
        // the value it makes, and no clause says it: its `self` is no input (D-0097).
        if program_callee && matches!(callee, Callee::Ctor { .. }) {
            let out = self.body.ty(expression);
            if crate::storing::owns(self.table, out) {
                for (a, v) in args.iter().zip(values) {
                    if matches!(self.body.ty(*a), Ty::Ref { mutable: true, .. }) {
                        result.extend(self.regions_held(*a, v, None, Some(out)));
                    }
                }
            }
        }
        for path in &sig.ret_home {
            let Some(a) = arg_of(&path.root.name) else { continue };
            let i = args.iter().position(|x| *x == a);
            let by_value =
                !matches!(self.body.ty(a), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. })
                    && Some(a) != recv;
            if by_value {
                if let Some(v) = i.and_then(|i| values.get(i)) {
                    result.extend(v.all_owned());
                }
            } else {
                let out = self.body.ty(expression);
                result.extend(self.regions_held(a, value_of(a), own_array(a).as_ref(), Some(out)));
            }
        }
        for send in &sig.sends {
            let (Some(what), Some(to)) = (arg_of(&send.what.root.name), arg_of(&send.to.root.name))
            else {
                // A send to a static: whatever it carries outlives every region.
                if let Some(what) = arg_of(&send.what.root.name) {
                    let by_ref = matches!(self.body.ty(what), Ty::Ref { .. } | Ty::Ptr { .. })
                        || Some(what) == recv;
                    if by_ref {
                        let array = own_array(what);
                        let owned = self.regions_held(what, value_of(what), array.as_ref(), None);
                        let span = self.body.expr(expression).span;
                        self.refuse(&owned, Refusal::Passed(expression), span);
                    }
                }
                continue;
            };
            let to_place = match self.body.expr(to).kind {
                hir::ExprKind::Ref { place, .. } => place,
                _ => to,
            };
            // A by-value argument is followed where it is passed; what a lent container
            // holds is followed here.
            let by_ref =
                matches!(self.body.ty(what), Ty::Ref { .. } | Ty::Ptr { .. }) || Some(what) == recv;
            if !by_ref {
                continue;
            }
            let owned = self.regions_held(what, value_of(what), own_array(what).as_ref(), None);
            if owned.is_empty() {
                continue;
            }
            let steps = self.clause_steps(&signature, &send.to);
            let given = crate::ties::path_ty(&signature.scope(self.table, self.res), &send.what);
            let views = given.as_ref().is_some_and(|t| !crate::storing::owns(self.table, t));
            // A view goes with none of the memory it is of, which the ties follow.
            if views && self.goes_on(to_place, &steps, None) {
                continue;
            }
            match self.put_in(to_place, &steps, given.as_ref()) {
                Some(containers) => {
                    for container in containers {
                        self.region_keep(container, owned.clone(), expression);
                    }
                }
                None => {
                    let span = self.body.expr(expression).span;
                    self.refuse(&owned, Refusal::Passed(expression), span);
                }
            }
        }
        // What a place the callee is lent holds, and may leave in the call for somewhere no
        // clause names (T-0997).
        let lent = recv.map(|r| (r, None)).into_iter();
        for (e, input) in lent.chain(args.iter().enumerate().map(|(i, a)| (*a, Some(i)))) {
            // A view struct taken by value has what it was lent as much as one lent.
            let by_ref = input.is_none()
                || matches!(self.body.ty(e), Ty::Ref { .. })
                || !crate::ties::points(self.body.ty(e)) && self.is_view(self.body.ty(e));
            if by_ref && self.leaves_in_call(callee, args, input) {
                let owned = self.regions_held(e, value_of(e), None, None);
                let span = self.body.expr(expression).span;
                self.refuse(&owned, Refusal::Passed(expression), span);
            }
        }
        if let Some(r) = &mut self.regions {
            r.result = result;
        }
    }

    /// The regions of what may leave a place by a call's clause: `e`, of value `value`, is the
    /// argument or receiver the clause names. A local's own regions hold everything in it, but
    /// for a container made empty here ([`Regions::empty`]), whose array alone is there: its
    /// elements are in what was stored into it, or, where a callee may have built into it
    /// ([`Regions::built_into`]), there too. The array leaves only within a value that may hold
    /// the container, `take(&mut xs)`, and never by a method of the container itself: `array` is
    /// the type of such a method's receiver or argument, and `out` that of the call's result.
    ///
    /// What no local holds, `make().pop()`, has its regions in its own value (T-1575), which does not
    /// say which of them were stored: all but the array of a container made empty here are.
    fn regions_held(
        &self,
        e: ExprId,
        value: &Value,
        array: Option<&Ty>,
        out: Option<&Ty>,
    ) -> Vec<usize> {
        let Some(regions) = &self.regions else { return Vec::new() };
        let mut held = Vec::new();
        for container in self.containers_of(e, value) {
            let Some(v) = self.state.get(&container) else { continue };
            let built = regions.built_into.contains(&container);
            for s in v.all_owned() {
                let made = self.body.exprs.get(regions.sites[s].0 .0 as usize).map(|c| &c.ty);
                let leaves = built
                    || regions.stored.contains(&(container, s))
                    || !regions.empty.contains(&s)
                    || made.is_none_or(|made| {
                        array != Some(made) && out.is_none_or(|o| may_hold(self.table, o, made))
                    });
                if leaves && !held.contains(&s) {
                    held.push(s);
                }
            }
        }
        let unheld = self.local_root(e).is_none() && !matches!(self.body.ty(e), Ty::Ref { .. });
        if unheld && out.is_none_or(|o| crate::storing::owns(self.table, o)) {
            for s in value.all_owned() {
                let made = self.body.exprs.get(regions.sites[s].0 .0 as usize).map(|c| &c.ty);
                let leaves = !regions.empty.contains(&s)
                    || made.is_none_or(|made| {
                        array != Some(made) || out.is_none_or(|o| may_hold(self.table, o, made))
                    });
                if leaves && !held.contains(&s) {
                    held.push(s);
                }
            }
        }
        held
    }

    /// The locals a call's argument or receiver `e`, of value `value`, is in or refers into: the
    /// local it is a path of, and every one it views, through a `&mut` in a local, a pattern's
    /// `&mut e`, a method's `&mut` result. A clause read at the call is about those, as much as
    /// about a container lent directly (T-0202, T-0784). One the walk lost track of may refer
    /// into any.
    fn containers_of(&self, e: ExprId, value: &Value) -> Vec<LocalId> {
        let place = match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => place,
            _ => e,
        };
        let mut out: Vec<LocalId> = self.local_root(place).into_iter().collect();
        if value.unknown {
            out.extend(self.state.keys().filter(|l| !out.contains(l)).collect::<Vec<_>>());
            return out;
        }
        for o in value.origins().into_iter().filter(|o| !o.lender) {
            let t = o.target.local;
            if static_of(t).is_none() && !out.contains(&t) {
                out.push(t);
            }
        }
        out
    }

    /// The inputs a call's receiver is under, when the callee's `sends` hands its argument
    /// `arg` to its receiver (D-0097): where a value in one of their homes belongs. For a
    /// function, the inputs under the argument given for the parameter its `sends` hands
    /// `arg` to, as `replace(x, v)`'s `sends v to x` (T-0566).
    pub(super) fn home_sent_roots(
        &self,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
    ) -> Vec<LocalId> {
        if let Callee::Fn { sym, .. } = callee {
            let Some(ItemSig::Fn(sig)) = self.table.get(*sym) else { return Vec::new() };
            let Some(param) = sig.params.get(arg).map(|p| p.name.as_str()) else {
                return Vec::new();
            };
            let to = sig.sends.iter().find(|s| {
                s.what.root.name == param && s.what.steps.is_empty() && s.to.steps.is_empty()
            });
            let j = to.and_then(|to| sig.params.iter().position(|p| p.name == to.to.root.name));
            return match j.and_then(|j| args.get(j)) {
                Some(given) => self.input_roots(*given),
                None => Vec::new(),
            };
        }
        let (Callee::Method { recv, owner, name, .. }
        | Callee::BaseMethod { recv, owner, name, .. }) = callee
        else {
            return Vec::new();
        };
        let sends =
            self.table.methods_sig(*owner).and_then(|s| s.methods.get(name)).is_some_and(|sig| {
                let param = sig.params.get(arg).map(|p| p.name.as_str());
                sig.sends.iter().any(|s| {
                    Some(s.what.root.name.as_str()) == param
                        && s.what.steps.is_empty()
                        && s.to.root.name == "self"
                })
            });
        if !sends {
            return Vec::new();
        }
        let mut roots = self.input_roots(*recv);
        // A view struct, or a reference to something of the caller's (T-1435, T-1546).
        let mut at = *recv;
        loop {
            at = match self.body.expr(at).kind {
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => base,
                hir::ExprKind::Local(l) => {
                    let callers = self.body.params.contains(&l) || self.views_the_callers(l);
                    if !roots.contains(&l) && callers {
                        roots.push(l);
                    }
                    return roots;
                }
                _ => match crate::ties::element_of(self.res, self.body, at) {
                    Some((base, _)) => base,
                    None => return roots,
                },
            }
        }
    }

    /// Whether all that the view struct or the `&mut` in the local `l` views is this body's
    /// caller's (T-1435).
    fn views_the_callers(&self, l: LocalId) -> bool {
        if !self.is_view(&self.body.local(l).ty) {
            return false;
        }
        let Some(value) = self.state.get(&l).filter(|v| !v.unknown) else { return false };
        let views: Vec<Origin> = value.held_views().into_iter().filter(|o| !o.lender).collect();
        !views.is_empty()
            && (self.led_to(&views).into_iter().chain(views))
                .all(|o| self.body.params.contains(&self.canonical(o).target.local))
    }

    /// `value` less the home sites of `roots`: what goes into its own home is not refused.
    pub(super) fn without_home(&self, roots: &[LocalId], value: &Value) -> Value {
        let Some(regions) = &self.regions else { return value.clone() };
        let mut kept = value.clone();
        kept.owned.retain(|s| match regions.home_input.get(*s).copied().flatten() {
            Some(input) => !roots.contains(&input),
            None => true,
        });
        kept
    }

    /// The body's module, in a walk that relies on `Staying`.
    pub(super) fn walk_module(&self) -> Option<ModuleId> {
        self.regions
            .as_ref()
            .and_then(|r| r.module)
            .or_else(|| self.homes.as_ref().and_then(|h| h.module))
    }

    pub(super) fn self_local(&self) -> Option<LocalId> {
        self.body.params.iter().copied().find(|p| self.body.local(*p).name == "self")
    }

    /// What a view struct's constructor keeps in a field of `self` from its parameters,
    /// recorded for the report to hold to their `into @t` (spec §6.7, D-0155). The field is
    /// the one under `self` the target is in: `m_list` for `m_list = list`.
    pub(super) fn kept_in_field(&mut self, target: ExprId, value: &Value, span: Span) {
        let BodyOwner::Ctor { owner, .. } = self.body.owner else { return };
        if !self.table.is_view_struct(owner) || !crate::placement::self_field(self.body, target) {
            return;
        }
        let mut e = target;
        let mut field = None;
        while let hir::ExprKind::Field { base, index } = self.body.expr(e).kind {
            field = match self.body.ty(base).peeled() {
                Ty::Named { sym, .. } => self
                    .table
                    .struct_sig(*sym)
                    .and_then(|s| s.fields.get(index))
                    .map(|f| f.name.clone()),
                _ => None,
            };
            e = base;
        }
        let Some(field) = field else { return };
        self.keep(&field, value, span);
    }

    /// What the base's constructor keeps of what it was given, `: Base(s)`, is kept in the
    /// fields its `into` names, and so in this struct's (spec §6.7, §7.3, T-1231).
    fn kept_in_base(&mut self, init: ExprId, given: Vec<(ExprId, Option<Value>)>) {
        let BodyOwner::Ctor { owner, .. } = self.body.owner else { return };
        let hir::ExprKind::Call { callee: Callee::Ctor { owner: base, index }, .. } =
            self.body.expr(init).kind
        else {
            return;
        };
        let table = self.table;
        let Some(sig) = table.struct_sig(base) else { return };
        if !table.is_view_struct(owner) {
            return;
        }
        let Some(ctor) = sig.ctors.get(index) else { return };
        let ties = dz_check::ties::tie_decls(table, base);
        for ((arg, value), param) in given.into_iter().zip(&ctor.params) {
            let Some(value) = value else { continue };
            let fields: Vec<String> = match &param.into {
                Some(t) => ties
                    .iter()
                    .filter(|d| d.name.as_deref() == Some(t.name.as_str()))
                    .flat_map(|d| d.paths.iter().map(|p| p.root.name.clone()))
                    .collect(),
                // Of a `view T`, which its constructor may keep in any field of that type.
                None if param.ty.has_params() => sig
                    .fields
                    .iter()
                    .filter(|f| f.ty.has_params())
                    .map(|f| f.name.clone())
                    .collect(),
                None => Vec::new(),
            };
            let at = self.body.expr(arg).span;
            if !fields.is_empty() && value.unknown {
                self.unchecked(at, "what the base keeps is not known");
            }
            for field in fields {
                self.keep(&field, &value, at);
            }
        }
    }

    /// `value` is kept in `field` of the view struct this constructor builds.
    fn keep(&mut self, field: &str, value: &Value, span: Span) {
        let Some(me) = self.self_local() else { return };
        let inputs: Vec<LocalId> = self.body.params.iter().copied().filter(|p| *p != me).collect();
        for origin in &value.views {
            // The guard it was got from ends with the constructor, and its field with it.
            if origin.lender {
                if self.dies_here(&origin.target) && self.reported.insert(span) {
                    let place = origin.target.clone();
                    self.result.invalid_uses.push(InvalidUse {
                        span,
                        tie: origin.tie.clone(),
                        next_pass: false,
                        by_drop: false,
                        unsaid: None,
                        guard: true,
                        killed: BodyKill { place, span, kind: KillKind::Drop },
                    });
                }
                continue;
            }
            if let Some(sym) = static_of(origin.target.local) {
                let ty = crate::ties::static_ty(self.table, sym);
                let kept = (sym, field.to_owned(), span);
                if dz_check::ties::owns_memory(self.table, &ty)
                    && !self.result.kept_statics.contains(&kept)
                {
                    self.result.kept_statics.push(kept);
                }
                continue;
            }
            let Some(param) = inputs.iter().position(|l| *l == origin.target.local) else {
                continue;
            };
            let owned = origin.broad
                || origin.payload.is_some()
                || origin.target.steps.iter().any(|s| !matches!(s, Step::Field(_)));
            let kept = Kept { span, param, field: field.to_owned(), owned };
            if !self.result.kept.contains(&kept) {
                self.result.kept.push(kept);
            }
        }
    }

    /// The local a place is a field path of, by value all the way: none through a
    /// reference, a pointer or an index, and none for `self`, a parameter or a static.
    pub(super) fn local_root(&self, e: ExprId) -> Option<LocalId> {
        // Nor is what a reference in a field refers to in the local that has the field: `g.out`,
        // which `g` was lent (T-1321).
        if matches!(self.body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            return None;
        }
        match self.body.expr(e).kind {
            hir::ExprKind::Local(local) => {
                let l = self.body.local(local);
                let own = l.name != "self"
                    && !self.body.params.contains(&local)
                    && !matches!(l.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
                own.then_some(local)
            }
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                if matches!(self.body.ty(base), Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                {
                    return None;
                }
                self.local_root(base)
            }
            _ => None,
        }
    }

    /// `block`'s region is released: anything outside it still holding the region — a
    /// local of an enclosing block, a value being evaluated, the block's own value — would
    /// be used or dropped after its memory is gone.
    /// The region of `block` ends: refuse every site of it that a binding from outside the
    /// block, one of the first `held` values being evaluated, or `value`, still owns.
    pub(super) fn region_end(
        &mut self,
        block: BlockId,
        frame: usize,
        value: Option<&Value>,
        held: usize,
    ) {
        let Some(regions) = &self.regions else { return };
        // A result placement is the caller's, and outlives every block of the body.
        let mine: Vec<usize> = (0..regions.sites.len())
            .filter(|s| regions.sites[*s].1 == block && !regions.results[*s] && !regions.params[*s])
            .collect();
        let mut found = Vec::new();
        let mut take = |v: &Value| {
            for site in v.all_owned() {
                if mine.contains(&site) && !found.contains(&site) {
                    found.push(site);
                }
            }
        };
        for (local, v) in &self.state {
            // A binding made inside the block dies with it.
            if regions.frames.get(local).is_some_and(|f| *f >= frame) {
                continue;
            }
            take(v);
        }
        for v in self.held.iter().take(held) {
            take(v);
        }
        if let Some(v) = value {
            take(v);
        }
        let span = self.body.block(block).span;
        self.refuse(&found, Refusal::Outlives(block), span);
    }

    /// Whether `subject` is a method call made, through any chain of methods, on a value no
    /// place holds that owns memory: `format!(…).split_whitespace()`. What it hands out is in
    /// that temporary, which lives until the statement ends (spec §6.5).
    pub(super) fn over_temporary(&self, subject: ExprId) -> bool {
        // Down the receivers, through the `&` and `*` a method call takes, to the first value
        // that is not a method call's result.
        let mut e = subject;
        let mut called = false;
        for _ in 0..16 {
            let node = self.body.expr(e);
            match &node.kind {
                hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                    called = true;
                    e = *recv;
                }
                hir::ExprKind::Ref { place: inner, .. } | hir::ExprKind::Deref(inner) => e = *inner,
                hir::ExprKind::Call { .. }
                | hir::ExprKind::Intrinsic { .. }
                | hir::ExprKind::Formatted { .. } => {
                    return called && self.table.needs_drop(node.ty.peeled_refs());
                }
                _ => return false,
            }
        }
        false
    }

    /// Whether every root of a call's `in` that did not bind is an input holding nothing that
    /// dies, a literal say, and at least one root did bind: the result is then in those.
    pub(super) fn static_roots_only_unbound(
        &self,
        signature: &Signature,
        scope: &crate::ties::Scope,
        recv: Option<&Value>,
        args: &[Value],
    ) -> bool {
        let quiet = |v: Option<&Value>| {
            v.is_some_and(|v| v.exact && !v.unknown && v.held_views().is_empty())
        };
        let bound = |v: Option<&Value>| {
            v.is_some_and(|v| !v.unknown && !(v.places.is_empty() && v.points_nowhere()))
        };
        let mut any_bound = false;
        for root in result_roots(signature, scope) {
            let input = match root {
                dz_check::ties::Root::SelfValue => recv,
                dz_check::ties::Root::Param(i) => args.get(i),
                dz_check::ties::Root::Static(_) => continue,
            };
            if bound(input) {
                any_bound = true;
            } else if !quiet(input) {
                return false;
            }
        }
        any_bound
    }

    /// Whether a call's result, with no `in`, can only be in inputs that hold no view of
    /// anything that dies: each view input it may be in is exact, a literal or a `const`.
    pub(super) fn static_inputs(
        &self,
        signature: &Signature,
        recv: Option<&Value>,
        args: &[Value],
    ) -> bool {
        // Every view input, not only those an `in` names: stricter, and the same answer
        // for the calls this is for.
        let quiet = |v: &Value| v.exact && !v.unknown && v.held_views().is_empty();
        let mut any = false;
        if signature.sig.takes_self.is_some() {
            match recv {
                Some(v) if quiet(v) => any = true,
                _ => return false,
            }
        }
        for (i, param) in signature.sig.params.iter().enumerate() {
            if dz_check::ties::view_input(self.table, &param.ty) {
                match args.get(i) {
                    Some(v) if quiet(v) => any = true,
                    _ => return false,
                }
            }
        }
        any
    }
}
