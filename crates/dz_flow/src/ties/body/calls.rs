//! A call: what it is given, what it kills and what it returns (spec §6.7).

use super::stored::Reached;
use super::*;

impl Analysis<'_> {
    pub(super) fn call(&mut self, callee: &Callee, args: &[ExprId], expression: ExprId) -> Value {
        let mut result = self.call_inner(callee, args, expression);
        if self.live {
            self.rc_values_written(callee, args, expression);
            if !self.passes.is_empty() {
                let w = self.call_writes(callee, args, expression);
                let at = self.body.expr(expression).span;
                if w.every {
                    self.pass_writes_handle(None, at, true);
                }
                for (rc, _) in w.rcs {
                    self.pass_writes_handle(Some(rc), at, true);
                }
            }
        }
        if let Some(r) = &mut self.regions {
            for site in std::mem::take(&mut r.result) {
                if !result.owned.contains(&site) {
                    result.owned.push(site);
                }
            }
        }
        for source in std::mem::take(&mut self.homes_result) {
            if !result.owned.contains(&source) {
                result.owned.push(source);
            }
        }
        // An element taken out of a container is in whatever region the values stored
        // into it were (T-0145): `pop`, `remove`, `HashMap::replace`.
        for site in self.taken_out(callee, expression) {
            if !result.owned.contains(&site) {
                result.owned.push(site);
            }
        }
        result
    }

    /// A receiver of type `ty` read from a struct, a tuple or an array is, where it is a reference,
    /// what that refers to and not where it is kept: `r.t.at()` gives what is in the value `r.t`
    /// refers to, which goes when that is written, whatever becomes of `r` (T-1151).
    ///
    /// What a parameter's refers to when the body begins has no other name than the place it is at.
    fn receiver_referred_to(&self, ty: &Ty, value: &mut Value) {
        if !matches!(ty, Ty::Ref { .. }) {
            return;
        }
        let named = value.places.iter().any(|o| self.is_param(o.target.local));
        if named && !self.may_replace(ty) {
            return;
        }
        let mut to = value.pointed();
        if to.is_empty() {
            to = self.load(&value.places);
            to.retain(|o| !o.lender);
        }
        if to.is_empty() {
            return;
        }
        let mut at: Vec<Origin> = Vec::new();
        for o in &to {
            for place in &value.places {
                let found = self.within_a_view(ty, o, &place.target);
                if !at.contains(&found) {
                    at.push(found);
                }
            }
        }
        value.places = if at.is_empty() { to } else { at };
    }

    /// What the reference of type `ty` at `read` refers to, where a view it is a part of is known to
    /// be of `o`. With `let x = w`, `w` a view struct taken by value, `x` is of `w` whole, and `x.items`
    /// refers to what `w.items` does, which a clause names; that it is somewhere in `w` would not say
    /// it is the caller's.
    fn within_a_view(&self, ty: &Ty, o: &Origin, read: &Place) -> Origin {
        let Some(held) = self.place_ty(&o.target) else { return o.clone() };
        let held = held.peeled_refs();
        if held == ty.peeled_refs() || !self.table.placed_as_view(held) {
            return o.clone();
        }
        for i in 0..read.steps.len() {
            let whole = Place { local: read.local, steps: read.steps[..i].to_vec() };
            if self.place_ty(&whole).is_some_and(|t| t.peeled_refs() == held) {
                return read.steps[i..].iter().fold(o.clone(), |o, step| o.field(step.clone()));
            }
        }
        o.broadened()
    }

    /// Whether this body, somewhere, may put another reference where one of type `reference` is
    /// kept: it writes a value that has one, or sends something to such a value in a call. What
    /// is stored in a parameter is recorded for the whole of it, so this tells `out.push(w)`, which
    /// leaves `self.text` as it was, from `self = other`.
    fn may_replace(&self, reference: &Ty) -> bool {
        let holds = |ty: &Ty| may_hold(self.table, ty.peeled_refs(), reference);
        self.body.stmts.iter().any(|s| match &s.kind {
            hir::StmtKind::Assign { target, value, .. } => {
                let ty = self.body.ty(*target);
                holds(ty) || ty == reference && matches!(self.body.ty(*value), Ty::Ref { .. })
            }
            _ => false,
        }) || self.body.exprs.iter().enumerate().any(|(i, e)| {
            let hir::ExprKind::Call { callee, args } = &e.kind else { return false };
            let recv = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(recv),
                _ => None,
            };
            recv.into_iter().chain(args).any(|a| holds(self.body.ty(*a)))
                && self
                    .signature(callee, args, ExprId(i as u32))
                    .is_none_or(|s| !s.sig.sends.is_empty())
        })
    }

    /// Whether a call gives a slice of its receiver that starts at the first element: `xs[..n]` and
    /// `xs[..]` of a `List`, and `as_slice`, which are `std`'s.
    fn gives_from_the_first(&self, signature: &Signature, args: &[ExprId]) -> bool {
        let list = self.res.lookup(self.res.prelude, "List");
        if signature.owner.is_none() || signature.owner != list {
            return false;
        }
        match signature.name.as_str() {
            "as_slice" | "as_mut_slice" => true,
            "cut" | "cut_mut" => args
                .first()
                .is_some_and(|a| matches!(self.body.expr(*a).kind, hir::ExprKind::Int(0))),
            _ => false,
        }
    }

    pub(super) fn call_inner(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) -> Value {
        let held_start = self.held.len();
        let mut called = None;
        let recv = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                let mut value = self.expr(*recv);
                let node = self.body.expr(*recv);
                // A method called through a pointer acts on its pointee, never on the
                // place holding the pointer: `c.p.add()` must not kill `c`.
                if matches!(self.body.ty(*recv), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                    value.places = value.pointed();
                }
                if matches!(
                    node.kind,
                    hir::ExprKind::Field { .. }
                        | hir::ExprKind::TupleIndex { .. }
                        | hir::ExprKind::Index { .. }
                ) {
                    self.receiver_referred_to(&node.ty, &mut value);
                }
                // Nor on where a list keeps the `&str` it is called on, `words[1].trim()`: the
                // text it views is what the result is in (T-0915).
                if matches!(node.kind, hir::ExprKind::Deref(_))
                    && matches!(node.ty, Ty::Ref { .. } | Ty::Str | Ty::CStr | Ty::Slice { .. })
                    && !value.points_nowhere()
                {
                    value.places = value.pointed();
                }
                Some(value)
            }
            Callee::Value(value) => {
                called = Some(self.expr(*value));
                None
            }
            _ => None,
        };
        let has_recv = recv.is_some();
        if let Some(recv) = recv {
            self.held.push(recv);
        }
        // In the order they run, which a call passing some by name may not pass them in
        // (spec §7.2): each is held from when it runs.
        let order = self.body.in_turn(expression, args.len());
        for (at, &k) in order.iter().enumerate() {
            let arg = &args[k];
            let mut value = self.expr(*arg);
            // So is a number or other plain data passed by value: `f(l[2], add(&mut l))` reads
            // `l[2]` before `add` runs, whatever `add` does to `l` (T-1355).
            if at + 1 < order.len() && self.copied_as_it_runs(callee, args, k, expression) {
                self.read(&value, self.body.expr(*arg).span);
                value.places.clear();
                value.views.clear();
            }
            // A clone is copied as its argument runs (spec §6.3, D-0106): what a later
            // argument kills of the place it read is no longer its, so `f(s.clone(), s)` is
            // a copy and then a move.
            if self.body.is_clone(*arg) {
                value.places.clear();
                value = self.only_views_are_lent(*arg, value);
            }
            self.held.push(value);
        }
        let span = self.body.expr(expression).span;
        if !self.live {
            self.held.truncate(held_start);
            return Value::default();
        }
        let mut held = self.held.split_off(held_start).into_iter();
        let recv = if has_recv { held.next() } else { None };
        let mut values = held.collect::<Vec<_>>();
        // Back in the order they are passed, as the rest reads them.
        if order.iter().enumerate().any(|(i, &k)| i != k) {
            let mut passed: Vec<Value> = (0..values.len()).map(|_| Value::default()).collect();
            for (v, &k) in values.into_iter().zip(&order) {
                passed[k] = v;
            }
            values = passed;
        }
        self.arrays_as_slices(callee, args, expression, &mut values);
        // What each is and points at, without the guards it was got from: those say only when it
        // ends, which `read`, `hold_sent` and `invoke` ask.
        let lent = |v: &Value| v.has_lender();
        let bare: Option<(Option<Value>, Option<Value>, Vec<Value>)> = (recv
            .iter()
            .chain(&called)
            .chain(&values)
            .any(lent))
        .then(|| {
            let bare = |v: &Value| v.clone().without_lenders();
            (recv.as_ref().map(bare), called.as_ref().map(bare), values.iter().map(bare).collect())
        });
        let (bare_recv, bare_called, bare_values) = match &bare {
            Some((r, c, v)) => (r, c, v),
            None => (&recv, &called, &values),
        };
        // A call given a `&mut` to the handle of a watched guard may replace it, which no
        // clause says, since replacing an `Rc` kills nothing the ties check follows (T-0002).
        if !self.guard_watch.is_empty() {
            if let (Some(value), Callee::Method { .. } | Callee::BaseMethod { .. }) =
                (bare_recv, callee)
            {
                let writes = self
                    .signature(callee, args, expression)
                    .is_none_or(|s| s.sig.takes_self != Some(false));
                if writes {
                    let origins =
                        if value.places.is_empty() { &value.views } else { &value.places };
                    self.guards_meet_origins(&origins.clone(), value.unknown);
                }
            }
            for (arg, value) in args.iter().zip(bare_values) {
                let mutable = matches!(
                    self.body.ty(*arg),
                    Ty::Ref { mutable: true, .. }
                        | Ty::Slice { mutable: true, .. }
                        | Ty::Ptr { mutable: true, .. }
                        | Ty::OwnPtr { mutable: true, .. }
                );
                if mutable {
                    self.guards_meet_origins(&value.views, value.unknown);
                }
            }
        }
        if matches!(self.parallel, Some((at, _)) if at == expression) {
            let recv_and_called = [recv.as_ref(), called.as_ref()];
            let recv = bare_recv.as_ref().or(bare_called.as_ref());
            self.record_parallel(callee, args, recv, bare_values, expression);
            let at = args.iter().map(|a| self.body.expr(*a).span).zip(&values);
            let whole = self.body.expr(expression).span;
            let given: Vec<(Span, Vec<Origin>)> = recv_and_called
                .into_iter()
                .flatten()
                .map(|v| (whole, v.lenders()))
                .chain(at.map(|(s, v)| (s, v.lenders())))
                .collect();
            self.lenders_read_in_parallel(&given);
        }
        if let Some(value) = &recv {
            if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
                self.read(value, self.body.expr(*recv).span);
                self.read_through(*recv, value, self.body.expr(*recv).span);
            }
        }
        let arg_spans: Vec<Span> = args.iter().map(|a| self.body.expr(*a).span).collect();
        let callers = (bare_recv.as_ref(), bare_called.as_ref());
        self.freed_through_an_rc(callee, callers, args, bare_values, expression);
        self.gives_to_threads(callee, args, bare_recv.as_ref(), bare_values, expression);
        let boxed = self.regions.is_some() && crate::placement::boxes_argument(self.res, callee);
        for (i, (arg, value)) in args.iter().zip(&values).enumerate() {
            self.read(value, self.body.expr(*arg).span);
            self.read_through(*arg, value, self.body.expr(*arg).span);
            // The homes walk follows what a call keeps in [`Self::homes_call`].
            if self.homes.is_some() {
                continue;
            }
            // What a `Box` is made of is its contents, in the box's own memory: it holds
            // the region as a struct literal holds its fields' (spec §14.6). The call's
            // value carries it, through `contents`.
            if boxed && i == 0 {
                let owned = self.passed(*arg, value.clone()).all_owned();
                self.contents.extend(owned);
                continue;
            }
            // A value given to a call by value is the callee's, which may keep it anywhere:
            // `push`, a constructor, a function of the program's own. A receiver is always
            // borrowed (spec §7.3), and a reference argument carries no region. A parameter
            // that stays in the call does not keep it: it is gone when the call returns. A
            // copy made for one is a site of its own, in the region it is proposed for, which
            // the call cannot take it out of; it is followed there as any site is, so the
            // check sees it rather than refusing it as unfollowed (T-0727).
            if self.stays_in_call(callee, args, i) {
                if self.is_copy(*arg) {
                    self.passed(*arg, value.clone());
                }
                continue;
            }
            // What may leave in the call for somewhere no clause names is the callee's to keep,
            // whatever its clauses say of the rest (T-0997).
            if self.leaves_in_call(callee, args, Some(i)) {
                self.sink(*arg, value, Refusal::Passed(expression));
                continue;
            }
            // A copy a constructor makes a field of the value it builds is in that value, as
            // the proposer reads it: [`Self::region_clauses`] gives the result its region
            // (T-0727), as it does any argument the constructor keeps.
            if self.is_copy(*arg) && self.ctor_keeps(callee, i) {
                continue;
            }
            // Stored into the receiver, a local's container: it lives where that local
            // does (T-0145).
            if let Some(containers) = self.stored_into(callee, args, i, expression) {
                for container in containers {
                    self.region_store(container, *arg, value, expression);
                }
                continue;
            }
            if self.placed_by_clauses(callee, args, i, value, expression) {
                continue;
            }
            // A value in a lent container's home, handed to that container by a call whose
            // `sends` says so, is where it belongs (D-0097): a copy made there too.
            let roots = self.home_sent_roots(callee, args, i);
            if !roots.is_empty() && self.is_copy(*arg) {
                let site = self.regions.as_ref().and_then(|r| r.by_call.get(arg).copied());
                let home = site.and_then(|s| {
                    self.regions.as_ref().and_then(|r| r.home_input.get(s).copied().flatten())
                });
                if let (Some(site), Some(input)) = (site, home) {
                    if roots.contains(&input) {
                        regions_seen(&mut self.regions, site);
                        continue;
                    }
                }
            }
            let value = &self.without_home(&roots, value);
            self.sink(*arg, value, Refusal::Passed(expression));
        }
        if self.homes.is_some() {
            self.homes_left_by(callee, args, bare_values, expression);
            self.homes_call(callee, args, bare_values, expression);
        }
        if self.regions.is_some() {
            self.region_clauses(callee, bare_recv.as_ref(), args, bare_values, expression);
        }
        if let Some(signature) = self.signature(callee, args, expression) {
            self.guards_handed(&signature.handed, span);
            if !signature.sig.lends.is_empty() {
                let recv_at = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        Some(self.body.expr(*recv).span)
                    }
                    _ => None,
                };
                let receiver = bare_recv.as_ref().zip(recv_at);
                self.record_lends(&signature, receiver, args, bare_values);
            }
            // A default left out is the callee's own expression, which cannot name the
            // caller's places: it kills nothing here, and its provenance is unknown, which
            // `invoke` reports only where a clause or tie depends on that parameter.
            // What an input leads to as the call starts, before what its `sends` adds.
            let reached = self.reached_by(&signature, recv.as_ref(), &values);
            self.hold_sent(&signature, recv.as_ref(), &values, span);
            let handles = self.handles_of(callee, args);
            let opened = self.opened(&handles, callee, args, expression);
            let receiver = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
                _ => None,
            };
            let lent = std::iter::once(receiver).chain(args.iter().copied().map(Some));
            self.through = lent
                .enumerate()
                .filter_map(|(i, e)| Some((i, self.written_through(e?)?)))
                .collect();
            let mut result =
                self.invoke(&signature, recv.as_ref(), &values, &arg_spans, &opened, span, reached);
            self.through.clear();
            if self.gives_from_the_first(&signature, args) {
                for origin in result.origins_mut() {
                    origin.shifted = false;
                }
            }
            if let Some(i) = signature.sig.params.iter().position(|p| p.frees) {
                if let Some(value) = values.get(i) {
                    let root = args.get(i).and_then(|a| crate::freed::named_by(self.body, *a));
                    self.freed_at(&value.places.clone(), root, span);
                }
            }
            // What an `in self@home` result takes out of a container of views points where
            // it did, not into the container.
            let holders = recv.as_ref().map(|r| self.view_holders(r)).unwrap_or_default();
            if !holders.is_empty() {
                let ret = self.body.ty(expression);
                let ret_views = crate::ties::points(ret)
                    || self.table.stored_as_view(ret)
                    || matches!(ret, Ty::Optional(inner) if crate::ties::points(inner)
                        || self.table.stored_as_view(inner));
                if !signature.sig.ret_home.is_empty() && ret_views {
                    let views = self.held_views(&holders);
                    // A container given nothing but text that never dies holds nothing that
                    // does, and what comes out of it is followed (T-0865).
                    let exact = views.is_empty()
                        && !result.unknown
                        && holders
                            .iter()
                            .all(|h| self.state.get(h).is_some_and(|v| v.exact && !v.unknown));
                    let lenders = result.lenders();
                    result = Value { views, unknown: result.unknown, exact, ..Value::default() }
                        .lent(&lenders);
                }
            }
            if !signature.sig.lends.is_empty() {
                let recv_at = match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        Some(self.body.expr(*recv).span)
                    }
                    _ => None,
                };
                self.lent_apart(
                    &signature,
                    bare_recv.as_ref(),
                    recv_at,
                    args,
                    bare_values,
                    &handles,
                    span,
                );
            }
            if let Callee::Method { owner, recv: indexed, .. } = callee {
                let index = self.table.prelude_trait_named("Index") == Some(*owner)
                    || self.table.prelude_trait_named("IndexMut") == Some(*owner);
                // A program's own `Index` hands back what its body says, at any index: the
                // result is where its signature puts it, `s.items[*]`, and no two indices are
                // apart (spec §6.7, D-0272, T-1233). Only `std`'s are known to give the
                // element they are asked for.
                let (own, given) = match self.body.ty(*indexed).peeled_refs() {
                    Ty::Named { sym, .. } => {
                        let std = self.res.symbol(*sym).module == self.res.prelude;
                        (!std, std)
                    }
                    _ => (false, false),
                };
                if index && !own {
                    if let Some(recv) = &recv {
                        let parents =
                            if recv.places.is_empty() { &recv.pointed() } else { &recv.places };
                        // `xs[1]` on a `List` is this call; its argument may say which element.
                        let element = args
                            .first()
                            .filter(|_| given)
                            .and_then(|a| self.index_key(*a))
                            .map_or(Step::Elements, Step::Element);
                        let mut elements = Vec::new();
                        for parent in parents {
                            // The result is spelt canonically, as the tie that names it:
                            // `self.m_books@items` is `self@items` where a struct declares
                            // `tie @items = m_books@items` (T-0207).
                            let canonical = self.canonical(parent.clone()).target;
                            if parent.anywhere() {
                                elements.push(parent.clone());
                                continue;
                            }
                            for origin in &result.views {
                                if parent.target.covers(&origin.target)
                                    || canonical.covers(&origin.target)
                                {
                                    let mut origin = origin.clone();
                                    origin.target =
                                        parent.target.followed_by(std::slice::from_ref(&element));
                                    elements.push(origin);
                                }
                            }
                        }
                        // Never fewer views than the call said: a result no parent covers
                        // keeps the ones it has, where `index` put it (T-0275).
                        if !elements.is_empty() || result.points_nowhere() {
                            let lenders = result.lenders();
                            result.views = elements;
                            result = result.lent(&lenders);
                        }
                    }
                }
            }
            return result;
        }
        // A call through a function value reads the function type's clause, the most a
        // function stored in it may kill, as a direct call reads its callee's (§6.7). A
        // pointer from C has none, and kills what its `&mut` arguments reach.
        if let Callee::Value(value) = callee {
            if let Ty::Fn { params, ret, kills, .. } = self.body.ty(*value) {
                let signature = Signature {
                    sig: dz_check::ties::fn_type_sig(params, ret, kills),
                    module: self.module(),
                    name: "the function value".into(),
                    self_ty: None,
                    owner: None,
                    which: Which::Plain,
                    known: crate::ties::Known::default(),
                    handed: Vec::new(),
                };
                // The type's `lends` is the call's, as a named function's is (§22.12).
                if !signature.sig.lends.is_empty() {
                    self.record_lends(&signature, None, args, bare_values);
                }
                let reached = self.reached_by(&signature, None, &values);
                self.hold_sent(&signature, None, &values, span);
                let handles = self.handles_of(callee, args);
                let opened = self.opened(&handles, callee, args, expression);
                let mut result =
                    self.invoke(&signature, None, &values, &arg_spans, &opened, span, reached);
                // A closure that returns a view and takes nothing it could be in hands out what
                // it captured (spec §7.8), and what that was got from.
                let given = called.as_ref().map(Value::held_views).unwrap_or_default();
                if self.is_view(&signature.sig.ret)
                    && result.points_nowhere()
                    && given.iter().any(|o| !o.lender)
                {
                    let views = given.iter().flat_map(Origin::anywhere_in).collect();
                    result = Value { views, ..Value::default() };
                }
                if !signature.sig.lends.is_empty() {
                    self.lent_apart(&signature, None, None, args, bare_values, &handles, span);
                }
                return result;
            }
        }
        self.incomplete(span, "the callee's signature is unknown");
        let ret = self.body.ty(expression);
        let carries = crate::ties::points(ret) || crate::ties::contains_views(ret, self.table);
        Value { unknown: carries, ..Value::default() }
    }

    /// Whether argument `k` is copied out of its place where it runs, and never read there again:
    /// plain data that holds no view, for a parameter that takes it by value. One lent, as an
    /// operator's `rhs: &Self` is, is read by the callee.
    fn copied_as_it_runs(
        &self,
        callee: &Callee,
        args: &[ExprId],
        k: usize,
        expression: ExprId,
    ) -> bool {
        let ty = self.body.ty(args[k]);
        if !self.follows_views()
            || crate::ties::points(ty)
            || crate::ties::contains_views(ty, self.table)
            || !self.table.plain(ty)
            || matches!(self.parallel, Some((at, _)) if at == expression)
        {
            return false;
        }
        let signature = self.signature_at(callee, args, expression);
        let takes = signature.as_ref().and_then(|s| s.sig.params.get(k)).map(|p| &p.ty);
        takes.is_some_and(|t| !crate::ties::points(t))
    }

    /// [`call_signature`] of the call `expression`, worked out once: a call is asked for it
    /// several times, and walked again for each pass over the loops it is in.
    pub(super) fn signature(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) -> Option<Rc<Signature>> {
        if let Some(known) = self.signatures.borrow().get(&expression) {
            return known.clone();
        }
        let found = call_signature(self.body, callee, args, expression, self.table, self.res);
        let found = found.map(Rc::new);
        self.signatures.borrow_mut().insert(expression, found.clone());
        found
    }

    pub(super) fn signature_at(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) -> Option<Rc<Signature>> {
        if let Some(s) = self.signature(callee, args, expression) {
            return Some(s);
        }
        let Callee::Value(value) = callee else { return None };
        let Ty::Fn { params, ret, kills, .. } = self.body.ty(*value) else { return None };
        Some(Rc::new(Signature {
            sig: dz_check::ties::fn_type_sig(params, ret, kills),
            module: self.module(),
            name: "the function value".into(),
            self_ty: None,
            owner: None,
            which: Which::Plain,
            known: crate::ties::Known::default(),
            handed: Vec::new(),
        }))
    }

    /// The module this body is in, which a function type's clause is read in.
    pub(super) fn module(&self) -> ModuleId {
        let sym = match &self.body.owner {
            BodyOwner::Fn(s)
            | BodyOwner::Copy(s)
            | BodyOwner::Drop(s)
            | BodyOwner::Const(s)
            | BodyOwner::Static(s) => Some(*s),
            BodyOwner::Method { owner, .. }
            | BodyOwner::Ctor { owner, .. }
            | BodyOwner::AssocConst { owner, .. }
            | BodyOwner::FieldDefault { owner, .. }
            | BodyOwner::PayloadDefault { owner, .. }
            | BodyOwner::TraitDefaults { owner, .. } => Some(*owner),
            BodyOwner::ImplMethod { imp, .. } => {
                return self.table.impls()[*imp as usize].module;
            }
            #[allow(unreachable_patterns)]
            _ => None,
        };
        sym.map_or(ModuleId(0), |s| self.res.symbol(s).module)
    }

    /// Whether `p` is a view's own storage, as distinct from what it views (D-0093, option A of
    /// r95): a field holding no view, or the view itself behind a reference that `returned` is. A
    /// result elided to a view struct, or `in` it whole, is in what it views, so it may be neither.
    ///
    /// But a view behind a reference may be handed on, `-> &mut &[]T in p` (T-1140): it is the
    /// caller's, and where the result's type refers to a view every caller takes it that the result
    /// may be at the view's own place ([`Self::in_what_it_views`]).
    pub(super) fn own_storage(&self, p: &Place, returned: &Ty) -> bool {
        let ty = &crate::ties::local_ty(self.body, self.table, p.local);
        if !self.table.placed_as_view(ty.peeled()) {
            return false;
        }
        match p.steps.first() {
            // `self` is lent too, though its type does not say so.
            None => matches!(
                returned,
                Ty::Ref { inner, .. } | Ty::Ptr { inner, .. }
                    if self.table.placed_as_view(inner)
                        && !((matches!(ty, Ty::Ref { .. }) || self.self_local() == Some(p.local))
                            && self.callers_know_of_the_place())
            ),
            Some(Step::Field(name)) => crate::ties::field_of(self.table, ty, name)
                .is_some_and(|f| !dz_check::ties::holds_view(self.table, &f, true)),
            Some(_) => false,
        }
    }

    /// Whether the result's type refers to a view for every caller of this body: one that calls a
    /// trait's method, whose result is `Item` there, does not know that it does.
    fn callers_know_of_the_place(&self) -> bool {
        let refers = |ret: &Ty| self.leads_to_views(ret, false);
        let BodyOwner::ImplMethod { imp, name } = &self.body.owner else {
            return refers(&self.body.ret);
        };
        let of = self.table.impls()[*imp as usize].trait_ref.trait_sym;
        let declared = self.table.methods_sig(of).and_then(|t| t.methods.get(name));
        refers(&self.body.ret) && declared.is_some_and(|d| refers(&d.ret))
    }

    /// An array given where a slice is wanted, `evens(&mut xs)`, is the place the slice points
    /// into: the argument is the array itself, which views nothing, and a slice parameter is
    /// bound by what its argument views, so a result `in` it would point nowhere (T-0298).
    fn arrays_as_slices(
        &self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
        values: &mut [Value],
    ) {
        for i in sliced_args(self.body, callee, args, expression, self.table, self.res) {
            // One made here holds what its elements view, `[s.as_str()]`, and is itself viewed.
            let made = self.body.made.iter().any(|(e, _)| *e == args[i]);
            if let Some(value) = values.get_mut(i).filter(|v| made || v.points_nowhere()) {
                for at in value.places.clone() {
                    if !value.views.contains(&at) {
                        value.views.push(at);
                    }
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn invoke(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        args: &[Value],
        arg_spans: &[Span],
        handles: &Handles,
        span: Span,
        reached: Reached,
    ) -> Value {
        // The `in` a help is trying out on this callee ([`analyse_body_assuming`]).
        let names = |who: &Called| {
            signature.owner == Some(who.home)
                && signature.name == who.name
                && signature.which == who.which
        };
        let assumed = self
            .assumed
            .ins
            .as_ref()
            .filter(|(who, _)| names(who) && signature.sig.ret_ties.is_empty())
            .map(|(_, paths)| {
                let mut s = signature.clone();
                s.sig.ret_ties = paths.clone();
                s
            });
        let signature = assumed.as_ref().unwrap_or(signature);
        // The `kills` a help is trying out on it ([`analyse_body_killing`]).
        let assumed = self
            .assumed
            .kills
            .iter()
            .find(|(who, _)| names(who) && !signature.sig.kills_unknown)
            .map(|(_, paths)| {
                let mut s = signature.clone();
                s.sig.kills = paths.clone();
                s
            });
        let signature = assumed.as_ref().unwrap_or(signature);
        let outer_foreign = self.foreign;
        self.foreign |= signature.sig.kills_unknown;
        let scope = signature.scope(self.table, self.res);
        let origins = |value: &Value, reference: bool| {
            if reference {
                value.reaches()
            } else {
                value.places.clone()
            }
        };
        let receiver = recv
            .map(|r| if r.places.is_empty() { r.pointed() } else { r.places.clone() })
            .unwrap_or_default();
        // A view taken by value is bound by what it views, as a reference is by what it
        // refers to (D-0093).
        let params = signature
            .sig
            .params
            .iter()
            .enumerate()
            .map(|(i, p)| {
                let view = crate::ties::given_views(&p.ty, self.table);
                args.get(i).map(|v| origins(v, view)).unwrap_or_default()
            })
            .collect::<Vec<_>>();
        let first = |origins: &[Origin]| origins.first().map(|o| o.target.clone());
        let initial = Bindings {
            receiver: first(&receiver),
            params: params.iter().map(|o| first(o)).collect(),
        };
        let mut variants = vec![initial.clone()];
        // Every tie has exactly one root, so varying one argument at a time gives the
        // union without a Cartesian product of branch-merged argument origins.
        for origin in receiver.iter().skip(1) {
            variants.push(Bindings { receiver: Some(origin.target.clone()), ..initial.clone() });
        }
        for (i, origins) in params.iter().enumerate() {
            for origin in origins.iter().skip(1) {
                let mut bindings = initial.clone();
                bindings.params[i] = Some(origin.target.clone());
                variants.push(bindings);
            }
        }
        let mut value = Value::default();
        // Where a result may be, beyond the inputs and what each of them views.
        let mut led = reached.further.clone();
        led.extend(reached.params.iter().flatten().cloned());
        let mut kills = Vec::new();
        for bindings in variants {
            match signature.effects(&scope, &bindings) {
                Ok(effects) => {
                    // A kill through a temporary, `make().push(x)`: nothing this body can
                    // still use is in it, since a view of a temporary cannot be kept (DZ0407).
                    let temporary = |v: Option<&Value>| {
                        v.is_some_and(|v| v.places.is_empty() && v.points_nowhere() && !v.unknown)
                    };
                    let unbound_are_temporaries = (bindings.receiver.is_some()
                        || signature.sig.takes_self.is_none()
                        || temporary(recv))
                        && signature.sig.params.iter().enumerate().all(|(i, p)| {
                            !crate::ties::mutable_input(&p.ty)
                                || bindings.params.get(i).is_some_and(Option::is_some)
                                || temporary(args.get(i))
                        });
                    // A raw pointer given for a parameter the clause kills through, with
                    // nothing known of what it points at: C's handle, most often. It has
                    // its own help, which names the binding that makes it safe (T-0678).
                    let raw = signature.sig.params.iter().enumerate().any(|(i, p)| {
                        matches!(p.ty, Ty::Ptr { .. })
                            && bindings.params.get(i).is_some_and(Option::is_none)
                            && args.get(i).is_some_and(|v| v.points_nowhere() && v.unknown)
                    });
                    if effects.incomplete && !unbound_are_temporaries {
                        self.incomplete(
                            span,
                            if raw {
                                RAW_POINTER_KILLED
                            } else {
                                "a call effect has unknown provenance"
                            },
                        );
                    }
                    for kill in effects.kills {
                        if !kills.contains(&kill.place) {
                            kills.push(kill.place);
                        }
                    }
                    match &effects.result {
                        ReturnTie::Explicit(_) | ReturnTie::Elided(_) => {
                            // A Dazzle body held to its tie, not C's or an `unsafe fn`'s.
                            value.vouched = !signature.sig.is_unsafe
                                && (signature.sig.has_body || signature.sig.takes_self.is_some());
                            // `in (a, b)`: the result may be in either, so it holds a view
                            // of each, and a kill of any ends it.
                            let paths: Vec<Option<&TiePath>> = match &effects.result {
                                ReturnTie::Explicit(_) => effects
                                    .result_paths
                                    .iter()
                                    .map(|i| signature.sig.ret_ties.get(*i))
                                    .collect(),
                                _ => vec![None],
                            };
                            for (place, path) in effects.result.places().iter().zip(paths) {
                                // Bound through an input that may be anywhere under a value,
                                // `hero.pack.first()` with `hero` from a result with no `in`:
                                // anywhere under it too, whatever the signature says it is
                                // in relative to that input (T-0324).
                                let root = match path {
                                    Some(p) => signature.known.one(&scope, p).ok().map(|n| n.root),
                                    None if bindings.receiver.as_ref() == Some(place) => {
                                        Some(dz_check::ties::Root::SelfValue)
                                    }
                                    None => bindings
                                        .params
                                        .iter()
                                        .position(|b| b.as_ref() == Some(place))
                                        .map(dz_check::ties::Root::Param),
                                };
                                let (bound, inputs): (Option<&Place>, &[Origin]) = match root {
                                    Some(dz_check::ties::Root::SelfValue) => {
                                        (bindings.receiver.as_ref(), &receiver)
                                    }
                                    Some(dz_check::ties::Root::Param(i)) => (
                                        bindings.params.get(i).and_then(Option::as_ref),
                                        params.get(i).map_or(&[][..], Vec::as_slice),
                                    ),
                                    _ => (None, &[]),
                                };
                                if let Some(input) =
                                    inputs.iter().find(|o| Some(&o.target) == bound && o.anywhere())
                                {
                                    let origin = Origin { dead: None, ..input.clone() };
                                    if !value.views.contains(&origin) {
                                        value.views.push(origin);
                                    }
                                    continue;
                                }
                                // A result `in` a place is that place's own bytes, not what it
                                // owns: `-> &mut Actor in w.hero` is the `Actor`, so a push
                                // into its pack does not end it (T-0460). `@*` and a result
                                // with no `in` are anywhere under the place, what it owns
                                // included. A storage, `in self@items`, was always exact.
                                //
                                // A result of another type than the place, `-> &mut Actor in
                                // w`, is somewhere inside its bytes, but where is not known: a
                                // change made through it cannot be placed, so it is taken as
                                // anywhere under the place, as before. Naming the place itself,
                                // `in w.hero`, which `dz fix` writes, makes it exact.
                                let storage = matches!(place.steps.last(), Some(Step::Storage));
                                let elided = path.is_none();
                                // A tie is the memory its type says, whatever the type of the
                                // first field it names: `in self@text` on a `String` is the
                                // text, a `&str` into it is in it, as the type's `kills
                                // self@text` ends it.
                                let tie = path.is_some_and(|p| {
                                    matches!(
                                        p.steps.last(),
                                        Some(dz_ast::TieStep::Tie(t)) if t.name != "*"
                                    ) || matches!(
                                        p.steps.last(),
                                        Some(dz_ast::TieStep::Keyed(_, _, true))
                                    )
                                });
                                let itself = tie
                                    || path
                                        .and_then(|p| crate::ties::path_ty(&scope, p))
                                        .is_some_and(|t| {
                                            t.peeled() == view_result(&signature.sig.ret).peeled()
                                        });
                                let broad = !storage
                                    && (elided
                                        || !itself
                                        || path.is_some_and(dz_check::ties::ends_anywhere));
                                // Through a view struct's view field: in what the input
                                // holds, not in the local holding it (spec §6.7).
                                if let Some(held) = path.and_then(|p| {
                                    self.through_view_field(signature, &scope, p, recv, args, broad)
                                }) {
                                    for origin in held {
                                        if !value.views.contains(&origin) {
                                            value.views.push(origin);
                                        }
                                    }
                                    continue;
                                }
                                // In a view struct whole: anywhere in what it views (D-0093).
                                // Not where it views, though a struct built by a literal views
                                // an exact place: its method may return anything under that
                                // place, an element of the list it views say (T-0461).
                                let whole = path.is_none_or(|p| {
                                    signature.known.one(&scope, p).is_ok_and(|n| n.steps.is_empty())
                                });
                                if let Some(held) = root
                                    .and_then(|r| signature.input_ty(r))
                                    .filter(|_| whole)
                                    .and_then(|ty| {
                                        self.in_what_it_views(
                                            &Origin::at(place.clone()),
                                            ty,
                                            &signature.sig.ret,
                                        )
                                    })
                                {
                                    for origin in held {
                                        for origin in origin.anywhere_in() {
                                            if !value.views.contains(&origin) {
                                                value.views.push(origin);
                                            }
                                        }
                                    }
                                    continue;
                                }
                                let target =
                                    logical_result(signature, &scope, &bindings, path, place);
                                // A tie reached through no pointer's storage is memory inside
                                // the input itself, a short `String`'s text say (T-0156). When
                                // the input lives in another value's storage, an element of a
                                // list, the view dies with that storage too, as a field read
                                // through the element would (`Origin::field`): growing or
                                // sorting the list moves the element and what is inside it.
                                let bound = bindings
                                    .receiver
                                    .iter()
                                    .chain(bindings.params.iter().flatten())
                                    .collect::<Vec<_>>();
                                let holders: Vec<Place> = receiver
                                    .iter()
                                    .chain(params.iter().flatten())
                                    .filter(|o| {
                                        o.tie != o.target
                                            && bound.contains(&&o.target)
                                            && o.target.covers(place)
                                            && !place.past(&o.target).contains(&Step::Storage)
                                    })
                                    .map(|o| o.tie.clone())
                                    // And named through `[*]`, `in xs[*]@text`: inside the
                                    // array the elements are in, as `&xs[0]` is (T-0462).
                                    .chain(path.into_iter().flat_map(|p| {
                                        crate::ties::element_arrays(&scope, p)
                                            .into_iter()
                                            .filter_map(|a| a.bind(&bindings))
                                    }))
                                    .collect();
                                for holder in holders {
                                    let inside = Origin {
                                        target: target.clone(),
                                        tie: holder,
                                        broad: false,
                                        payload: None,
                                        dead: None,
                                        unsaid: None,
                                        lender: false,
                                        shifted: true,
                                        twice: false,
                                    };
                                    if !value.views.contains(&inside) {
                                        value.views.push(inside);
                                    }
                                }
                                // Tied to the input whole only because the signature says
                                // no more: remembered, so a use a kill ends can say that an
                                // `in` there may be the cure (T-0308). A `virtual` method's
                                // `in` is its overriders' too, so it is not one to narrow.
                                let unsaid = signature
                                    .owner
                                    .filter(|_| {
                                        broad
                                            && matches!(effects.result, ReturnTie::Elided(_))
                                            && signature.sig.has_body
                                            && signature.sig.dispatch == dz_ast::Dispatch::Static
                                    })
                                    .map(|home| {
                                        let known = self.unsaid.iter().position(|u| {
                                            u.home == home
                                                && u.name == signature.name
                                                && u.which == signature.which
                                        });
                                        known.unwrap_or_else(|| {
                                            let name = signature.name.clone();
                                            let which = signature.which;
                                            self.unsaid.push(Called { home, name, which });
                                            self.unsaid.len() - 1
                                        }) as u32
                                    });
                                // Its own bytes may still change under it: a short `String`'s
                                // text is inside the string, rewritten when it grows. So any
                                // kill of the place, or of what holds it, ends it, as a kill of
                                // a union ends a view of its payload; one strictly inside it,
                                // into what it owns, does not.
                                let payload = (!storage && !broad)
                                    .then(|| Inside { whole: place.clone(), layers: None });
                                let origin = Origin {
                                    target,
                                    tie: place.clone(),
                                    broad,
                                    payload,
                                    dead: None,
                                    unsaid,
                                    lender: false,
                                    shifted: true,
                                    twice: false,
                                };
                                if !value.views.contains(&origin) {
                                    value.views.push(origin);
                                }
                            }
                            for root in result_roots(signature, &scope) {
                                let input = match root {
                                    dz_check::ties::Root::SelfValue => &receiver,
                                    dz_check::ties::Root::Param(i) => &params[i],
                                    // The clause bound the static's own place above.
                                    dz_check::ties::Root::Static(_) => continue,
                                };
                                // A result in an input that is a local view, a `str` say,
                                // is in what that local views too: `v.trim()` dies with
                                // the text `v` points into, not only with `v`. A view
                                // struct stands for what it views alone (D-0093).
                                let mut all = Vec::new();
                                let ty = signature.input_ty(root);
                                for origin in input {
                                    if let Some(held) = ty.and_then(|t| {
                                        self.in_what_it_views(origin, t, &signature.sig.ret)
                                    }) {
                                        all.extend(held.iter().flat_map(Origin::anywhere_in));
                                        continue;
                                    }
                                    all.push(origin.clone());
                                    if origin.target.steps.is_empty() {
                                        if let Some(v) = self.state.get(&origin.target.local) {
                                            all.extend(v.views.iter().cloned());
                                        }
                                    }
                                }
                                for origin in all {
                                    if !value.views.contains(&origin) {
                                        value.views.push(origin);
                                    }
                                }
                            }
                        }
                        // An elided result whose view inputs hold nothing that dies, static
                        // text say, holds nothing either: `"a b".split_whitespace()` is in
                        // the literal, which no place names (spec §6.7).
                        ReturnTie::Unknown if self.static_inputs(signature, recv, args) => {
                            value.exact = true;
                        }
                        // A view struct's constructor with a body keeps only what it says
                        // `into` of, which its body is held to and the arm after this binds:
                        // an argument with no `into` is only read (D-0155 point 5).
                        ReturnTie::Unknown
                            if signature.sig.takes_self.is_none()
                                && signature.sig.ret_ties.is_empty()
                                && signature.sig.has_body
                                && (matches!(signature.which, Which::Ctor(_))
                                    || !signature
                                        .sig
                                        .params
                                        .iter()
                                        .any(|p| self.is_view(&p.ty)))
                                && self.table.placed_as_view(&signature.sig.ret) =>
                        {
                            value.exact = true;
                        }
                        // One with none, which nothing checks, keeps what it is given: its
                        // value is in every view input, as `in (a, b)` says (D-0093). So does a
                        // function's, whose `view T` is given a tuple, an array or an optional of
                        // views, no view itself: `fn wrap<view T>(a: T) -> W<T> in a@home` (T-1325).
                        ReturnTie::Unknown
                            if signature.sig.takes_self.is_none()
                                && signature.sig.ret_ties.is_empty()
                                && (self.table.placed_as_view(&signature.sig.ret)
                                    || signature
                                        .sig
                                        .params
                                        .iter()
                                        .any(|p| self.holds_some(&p.ty))) =>
                        {
                            let mut exact = true;
                            for (i, p) in signature.sig.params.iter().enumerate() {
                                let some = self.holds_some(&p.ty);
                                if !some && !dz_check::ties::view_input(self.table, &p.ty) {
                                    continue;
                                }
                                let arg = args.get(i);
                                if arg.is_none_or(|a| a.unknown) {
                                    value.unknown = true;
                                }
                                exact &= arg.is_some_and(|a| a.exact);
                                // A container by value is bound by its place: what it holds.
                                let given = !crate::ties::given_views(&p.ty, self.table);
                                let kept = arg.filter(|_| given).map(Value::held_views);
                                for origin in kept.as_ref().unwrap_or(&params[i]) {
                                    let held = self
                                        .in_what_it_views(origin, &p.ty, &signature.sig.ret)
                                        .unwrap_or_else(|| vec![origin.clone()]);
                                    for o in held {
                                        if !value.views.contains(&o) {
                                            value.views.push(o);
                                        }
                                    }
                                }
                            }
                            // Given literals and `none`, it views nothing that dies.
                            value.exact |= exact && value.points_nowhere() && !value.unknown;
                        }
                        // `in (self, separator)` given a literal separator: a root that holds
                        // nothing that dies adds nothing, and the result is in the others.
                        ReturnTie::Unknown
                            if !signature.sig.ret_ties.is_empty()
                                && self
                                    .static_roots_only_unbound(signature, &scope, recv, args) =>
                        {
                            for root in result_roots(signature, &scope) {
                                let input = match root {
                                    dz_check::ties::Root::SelfValue => &receiver,
                                    dz_check::ties::Root::Param(i) => &params[i],
                                    dz_check::ties::Root::Static(_) => continue,
                                };
                                let ty = signature.input_ty(root);
                                for origin in input {
                                    // In the input somewhere, as `in self` says of a result
                                    // with one root (the arm above): any kill inside it ends
                                    // the result, `xs.clear()` ending `xs.filter(keep)`
                                    // (T-0448).
                                    let held = ty
                                        .and_then(|t| {
                                            self.in_what_it_views(origin, t, &signature.sig.ret)
                                        })
                                        .unwrap_or_else(|| origin.anywhere_in());
                                    for o in held {
                                        if !value.views.contains(&o) {
                                            value.views.push(o);
                                        }
                                    }
                                    if origin.target.steps.is_empty() {
                                        if let Some(v) = self.state.get(&origin.target.local) {
                                            for o in v.views.clone() {
                                                if !value.views.contains(&o) {
                                                    value.views.push(o);
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        }
                        // `m.remove(&k)`, `in self@home`: what comes out of a container of
                        // views is in what the container holds, which the caller of this
                        // reads, and in no other input.
                        ReturnTie::Unknown
                            if !signature.sig.ret_home.is_empty()
                                && recv.is_some_and(|r| !self.view_holders(r).is_empty()) =>
                        {
                            value.unknown = recv.is_some_and(|r| r.unknown);
                        }
                        ReturnTie::Unknown => {
                            value.unknown = true;
                            if !receiver.is_empty() || params.iter().any(|p| !p.is_empty()) {
                                // A raw pointer from an allocator, say: untied, so safe code
                                // can neither read through it nor make a reference of it
                                // (spec §5.2, T-0114), and losing where it points hides
                                // nothing.
                                let raw = matches!(
                                    signature.sig.ret,
                                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr
                                );
                                self.unsafe_depth += u32::from(raw);
                                self.unchecked(
                                    span,
                                    match signature.sig.ret_home.len() {
                                        0 | 1 => "a returned view has no unambiguous input tie",
                                        _ => SEVERAL_HOMES,
                                    },
                                );
                                self.unsafe_depth -= u32::from(raw);
                            }
                        }
                        // The signature's result holds no view: a plain `T` given static text at
                        // most, since a view there is refused (DZ0517, D-0093). Not when it owns
                        // memory: a `String` holds no view, but a view into it dies with it.
                        ReturnTie::None => {
                            value.exact = !self.table.needs_drop(&signature.sig.ret);
                        }
                    }
                }
                Err(_) => self.incomplete(span, "a callee's tie path does not resolve"),
            }
        }
        // A view struct made with `into @t` is kept in exactly what each such argument was
        // given, and in nothing an argument with no `into` gave, which it only read (spec
        // §6.7, D-0155): `Edit(&mut xs)` is at `xs`, and an argument already anywhere in
        // `world` stays so. Its ties are one span of validity, so a kill of any ends it.
        let filled: Vec<usize> = signature
            .sig
            .params
            .iter()
            .enumerate()
            .filter(|(_, p)| p.into.is_some())
            .map(|(i, _)| i)
            .collect();
        if !filled.is_empty() {
            value.views = Vec::new();
            for origin in filled.iter().flat_map(|i| params.get(*i).into_iter().flatten()) {
                let origin = Origin { dead: None, unsaid: None, ..origin.clone() };
                if !value.views.contains(&origin) {
                    value.views.push(origin);
                }
            }
            value.unknown = filled.iter().any(|i| args.get(*i).is_some_and(|a| a.unknown));
            value.vouched = !signature.sig.is_unsafe && signature.sig.has_body;
            // Given only literals, it views exactly nothing that dies.
            value.exact = true;
            value.given = self.given_by_ties(signature, &params);
        }
        // What a constructor is given of a `view T` it may keep in a field of `T`, and nothing
        // holds it to saying so: the value is in all of it (spec §6.7, T-1231).
        for i in self.given_of_a_view_param(signature) {
            let Some(arg) = args.get(i) else { continue };
            value.unknown |= arg.unknown;
            for origin in params.get(i).into_iter().flatten() {
                let ty = &signature.sig.params[i].ty;
                let mut held = self
                    .kept_in(origin)
                    .or_else(|| self.what_it_views(origin, ty))
                    .unwrap_or_default();
                // One that refers to a view may write it where it is kept, too (T-1136).
                let leads = self.follows_views() && self.leads_to_views(&signature.sig.ret, false);
                if held.is_empty() || leads {
                    held.push(origin.clone());
                }
                for o in held {
                    let o = Origin { dead: None, unsaid: None, ..o };
                    if !value.views.contains(&o) {
                        value.views.push(o);
                    }
                }
            }
        }
        // A result in an input that leads to views may be in any of them: what `h.r[0]` is in,
        // `h` a view struct whose `r` refers to a slice, is what that slice views.
        if !led.is_empty() && !value.points_nowhere() && self.is_view(&signature.sig.ret) {
            for origin in led.iter().filter(|o| !o.lender).flat_map(Origin::anywhere_in) {
                if !value.views.contains(&origin) {
                    value.views.push(origin);
                }
            }
        }
        // What this body stored in a parameter, `ps.push(P{ v: &l[0] })`, is in no local's views, so
        // a view read out of the parameter by a method may be one of it (T-1352).
        if self.follows_views() && !value.points_nowhere() && self.is_view(&signature.sig.ret) {
            let named = signature.sig.ret_ties.iter();
            let named = named.filter_map(|p| signature.known.one(&scope, p).ok()).map(|p| p.root);
            for root in named.chain(result_roots(signature, &scope)) {
                let input = match root {
                    dz_check::ties::Root::SelfValue => &receiver,
                    dz_check::ties::Root::Param(i) => &params[i],
                    dz_check::ties::Root::Static(_) => continue,
                };
                if !signature.input_ty(root).is_some_and(|t| self.is_view(t.peeled_refs())) {
                    continue;
                }
                for o in input.iter().filter(|o| !o.lender && self.is_param(o.target.local)) {
                    for held in self.contents(o.target.local).iter().flat_map(Origin::anywhere_in) {
                        if !value.views.contains(&held) {
                            value.views.push(held);
                        }
                    }
                }
            }
        }
        // Before the kills below, which may end one.
        let lenders = self.lenders_of_result(signature, &scope, (recv, &receiver), (args, &params));
        // What the call binds is spelt in the callee's frame, or in that of the type whose
        // method produced it (`List::index`'s `self@items` bound to `w.b`), so each place is
        // made canonical in this one before it meets this body's own: a tie standing for
        // several places names them by its first, `w.b@items` as `w.a@items`, and a kill
        // through any of them ends a view into any other (§6.7, T-0207).
        value.views = {
            let mut views: Vec<Origin> = Vec::new();
            for origin in std::mem::take(&mut value.views) {
                let origin = self.canonical(origin);
                if !views.contains(&origin) {
                    views.push(origin);
                }
            }
            views
        };
        // A view struct made from two inputs in the same place, as a literal of them is (T-1345).
        if value.views.iter().any(|o| !o.lender) && !crate::ties::points(&signature.sig.ret) {
            let own = (signature.sig.is_mut, receiver.clone());
            let given = signature.sig.params.iter().zip(&params);
            let given = given.map(|(p, o)| (self.may_write_through(&p.ty), o.clone()));
            let inputs: Vec<_> = std::iter::once(own).chain(given).collect();
            views::mark_met(&mut value.views, &inputs);
        }
        // The callee's `kills` paths in its own frame, worked out once for the call: each
        // kill below asks of each of them for each input, and resolving one is most of what
        // a call costs this walk (T-0291). One that does not resolve names nothing.
        let kill_paths: Vec<Rc<crate::ties::Path>> = if kills.is_empty() {
            Vec::new()
        } else {
            signature.sig.kills.iter().filter_map(|p| signature.known.one(&scope, p).ok()).collect()
        };
        // The places the inputs lead to that own memory, which a kill of all they are in frees.
        let owning: Vec<Place> = if kills.is_empty() {
            Vec::new()
        } else {
            let led = reached.recv.iter().chain(reached.params.iter().flatten());
            let all = receiver.iter().chain(params.iter().flatten()).chain(led);
            all.map(|o| &o.target).filter(|t| self.owns_memory(t)).cloned().collect()
        };
        for exact in kills {
            // The input the clause names this kill through. Where that input may be anywhere
            // under a value, so may what the call kills, and the kill is of that value whole:
            // `hero.pack.push(1)`, `hero` from a result with no `in`, kills `world` (T-0324).
            // Which input it was is still `exact`'s, so the call is not refused for it.
            let owner = |root: dz_check::ties::Root, origins: &[Origin]| {
                kill_paths.iter().find_map(|p| {
                    if p.root != root {
                        return None;
                    }
                    origins.iter().find(|o| o.target.followed_by(&p.steps) == exact).cloned()
                })
            };
            let wide = std::iter::once(owner(dz_check::ties::Root::SelfValue, &receiver))
                .chain(
                    params
                        .iter()
                        .enumerate()
                        .map(|(i, o)| owner(dz_check::ties::Root::Param(i), o)),
                )
                .flatten()
                .find(Origin::anywhere);
            let kill = wide.map_or_else(|| exact.clone(), |o| o.target);
            let canonical = self.canonical(Origin::at(kill.clone())).target;
            // Independent argument aliases that the call can invalidate cannot safely
            // be given to it. The argument through which this kill happens is allowed:
            // `reset(&mut world)` is what the clause is for.
            let receiver_owns_kill = kill_paths.iter().any(|p| {
                p.root == dz_check::ties::Root::SelfValue
                    && receiver.iter().any(|o| o.target.followed_by(&p.steps) == exact)
            }) || (signature.sig.kills_unknown
                && signature.sig.takes_self == Some(true)
                && signature.sig.is_mut
                && receiver.iter().any(|o| o.target == exact));
            // The inputs the clause kills this through, and the others that reach it, by
            // name and argument: the receiver first, then the parameters in order.
            let mut naming: Vec<(String, Option<Span>)> = Vec::new();
            let mut reaching: Vec<(String, Option<Span>)> = Vec::new();
            // And one inside what the clause names whole, `step(&w.bus, &mut w)` by `kills w`: all of `w`
            // dies, so what `w.bus` owns does (T-1369). A plain field of it owns nothing to lose.
            let inside = |o: &Origin, k: &Place| {
                !o.lender && k.covers(&o.target) && owning.contains(&o.target)
            };
            let reaches = |origins: &[Origin]| {
                origins.iter().any(|o| o.target.covers(&kill) || inside(o, &kill))
            };
            // What dies may be in the value of an `Rc`, which any `Rc` of a type whose value
            // may be the same one reaches, wherever it is held: an argument holding one
            // reaches what dies, by value too, since the callee can take a view through it
            // (spec §14.5, T-0272).
            let shared = self.shared_type_of(&kill).or_else(|| self.shared_type_of(&canonical));
            let through_handle = |held: &[Ty]| {
                shared.as_ref().is_some_and(|t| held.iter().any(|h| self.table.handles_meet(t, h)))
            };
            if receiver_owns_kill {
                naming.push(("self".into(), None));
            } else if reaches(&receiver) || through_handle(&handles.receiver) {
                reaching.push(("self".into(), None));
            }
            // One got from a view struct whose `drop` this call may run: the callee, which takes
            // its parameters as separate, would use it after (D-0226).
            let lent = recv.into_iter().zip([None]).chain(args.iter().zip((0..).map(Some)));
            for (value, i) in lent {
                let at = i.and_then(|i: usize| arg_spans.get(i).copied()).unwrap_or(span);
                for origin in value.lenders() {
                    let ended = origin.ended_by(&kill, Reach::Owned)
                        || origin.ended_by(&canonical, Reach::Owned);
                    if ended && origin.dead.is_none() && self.reported.insert(span) {
                        self.result.invalid_uses.push(InvalidUse {
                            span: at,
                            tie: origin.tie.clone(),
                            next_pass: false,
                            by_drop: false,
                            unsaid: None,
                            guard: true,
                            killed: BodyKill { place: kill.clone(), span, kind: KillKind::Call },
                        });
                    }
                }
            }
            // What the call may kill, for what its other inputs lead to: through a view's
            // field, the memory that is.
            let mut ends = vec![kill.clone(), canonical.clone()];
            let mut named_ends = ends.clone();
            if !(reached.recv.is_empty() && reached.params.iter().all(Vec::is_empty)) {
                ends.extend(self.viewed_through(&kill, false, 0));
                named_ends.extend(self.viewed_through(&kill, true, 0));
            }
            let ended_by = |ends: &[Place], origins: &[Origin]| {
                let ended =
                    |o: &&Origin| !o.lender && ends.iter().any(|k| o.ended_by(k, Reach::Owned));
                origins.iter().find(ended).cloned()
            };
            // A view of the owner of what dies is ended by none of it, `&xs` by `xs@items`, but the
            // callee may have got one of that through it: `f(W{ list: &xs }, &mut xs)` (T-1345).
            let owned = self.owns_memory(&kill);
            let over = |ends: &[Place], origins: &[Origin]| -> Vec<Origin> {
                let over = |o: &&Origin| {
                    owned
                        && !o.lender
                        && o.dead.is_none()
                        && ends.iter().any(|k| o.target.covers(k) || inside(o, k))
                };
                origins.iter().filter(over).cloned().collect()
            };
            let ended_by_it = |origins: &[Origin]| {
                ended_by(&ends, origins).or_else(|| over(&ends, origins).into_iter().next())
            };
            // And two such in the input the kill goes through, which has one of its own.
            // One place of what dies at a time: which field views what is not known of a struct.
            let doubled = |origins: &[Origin]| {
                named_ends.iter().find_map(|k| {
                    let over = over(std::slice::from_ref(k), origins);
                    let other = |o: &&Origin| o.twice || o.target != over[0].target;
                    over.iter().find(other).cloned()
                })
            };
            // Nor may two fields of one view struct be so, `W{ list: &mut xs, cur: xs[..] }`, for a
            // method that grows `list`: its body takes its fields as separate. Each is taken to be
            // in the place it names and no deeper, since a struct a call made from `&mut xs` may be
            // anywhere in it, and that is one view and not two. Nor is a slice ended by what its own
            // elements lose, `w.items[*].points`.
            let known = |origins: &[Origin]| {
                let named = origins.iter().map(|o| Origin { broad: false, ..o.clone() });
                ended_by(&named_ends, &named.collect::<Vec<_>>())
            };
            if receiver_owns_kill {
                if let Some(origin) = known(&reached.recv).or_else(|| doubled(&reached.recv)) {
                    self.led_into_a_kill(&origin, &kill, span, span);
                }
            }
            if !receiver_owns_kill {
                // The callee takes its inputs as separate, so what one leads to must not be what
                // another ends: `f(&mut s, &mut b)`, `s` a slice of `b`, which `f` grows and then
                // reads `s` (T-1136).
                if let Some(origin) = ended_by_it(&reached.recv).or_else(|| ended_by_it(&receiver))
                {
                    self.led_into_a_kill(&origin, &kill, span, span);
                }
                for origin in &receiver {
                    let ended = origin.ended_by(&kill, Reach::Owned)
                        || origin.ended_by(&canonical, Reach::Owned);
                    if ended && self.reported.insert(span) {
                        self.result.invalid_uses.push(InvalidUse {
                            span,
                            tie: origin.tie.clone(),
                            next_pass: false,
                            by_drop: false,
                            unsaid: None,
                            guard: false,
                            killed: BodyKill { place: kill.clone(), span, kind: KillKind::Call },
                        });
                    }
                }
            }
            for (i, origins) in params.iter().enumerate() {
                let owns_kill = kill_paths.iter().any(|p| {
                    p.root == dz_check::ties::Root::Param(i)
                        && origins.iter().any(|o| o.target.followed_by(&p.steps) == exact)
                }) || (signature.sig.kills_unknown
                    && crate::ties::mutable_input(&signature.sig.params[i].ty)
                    && origins.iter().any(|o| o.target == exact));
                // A value parameter is a copy made before the callee runs, so where it was
                // read from cannot dangle inside the call: `counts.insert(*n, 0)`.
                let holds = crate::ties::given_views(&signature.sig.params[i].ty, self.table);
                let name = signature.sig.params[i].name.clone();
                let held = handles.params.get(i).map_or(&[][..], Vec::as_slice);
                if owns_kill {
                    naming.push((name, arg_spans.get(i).copied()));
                } else if (holds && reaches(origins)) || through_handle(held) {
                    reaching.push((name, arg_spans.get(i).copied()));
                }
                // One that is itself a view of the owner is said as an alias, below.
                let said = holds && reaches(origins);
                let led = reached.params.get(i).and_then(|r| match said {
                    true => ended_by(&ends, r),
                    false => ended_by_it(r),
                });
                // Its own too, by a clause that names what a view struct's field refers to.
                let own = || ended_by(&ends, origins).filter(|_| holds);
                let apart = !crate::ties::points(&signature.sig.params[i].ty);
                let led = match owns_kill {
                    true => {
                        let further = reached.params.get(i);
                        let more = further.and_then(|r| known(r).or_else(|| doubled(r)));
                        more.or_else(|| doubled(origins).filter(|_| apart))
                    }
                    false => led.or_else(own),
                };
                if let Some(origin) = led {
                    let at = arg_spans.get(i).copied().unwrap_or(span);
                    self.led_into_a_kill(&origin, &kill, at, span);
                }
                if !owns_kill && holds {
                    for origin in origins {
                        let ended = origin.ended_by(&kill, Reach::Owned)
                            || origin.ended_by(&canonical, Reach::Owned);
                        if ended && self.reported.insert(span) {
                            self.result.invalid_uses.push(InvalidUse {
                                span,
                                tie: origin.tie.clone(),
                                next_pass: false,
                                by_drop: false,
                                unsaid: None,
                                guard: false,
                                killed: BodyKill {
                                    place: kill.clone(),
                                    span,
                                    kind: KillKind::Call,
                                },
                            });
                        }
                    }
                }
            }
            // A call may reach what it kills through one argument only (D-0094 point 1): the
            // callee was checked with its parameters taken as separate. Another argument
            // pointing at the owner of what dies (`append_copy(&mut ys, &ys)`), or naming
            // the same kill, would dangle inside it. Memory that cannot die, an `i32`
            // field, is no reason to refuse two arguments.
            // A static the clause names is one of the callee's roots too, apart from its
            // parameters inside it: `read_and_grow(&SCORES.list)`, whose body views `xs` and
            // grows `SCORES.list`, would read freed memory, so an argument reaching what a
            // static loses is refused as one reaching what a parameter loses is (T-0469).
            if naming.is_empty()
                && kill_paths.iter().any(|p| {
                    matches!(p.root, dz_check::ties::Root::Static(sym)
                        if crate::ties::static_of(exact.local) == Some(sym))
                })
            {
                let root = Place::local(exact.local);
                naming.push((
                    crate::ties::report::render(self.table, self.res, self.body, &root),
                    None,
                ));
            }
            if let Some((through, _)) = naming.first() {
                let other = naming.get(1).or_else(|| reaching.first());
                if let Some((other, other_span)) = other {
                    if self.owns_memory(&kill) && self.reported.insert(span) {
                        self.result.aliased_kills.push(AliasedKill {
                            span,
                            killed: kill.clone(),
                            through: through.clone(),
                            other: other.clone(),
                            other_span: *other_span,
                            by_handle: false,
                        });
                    }
                }
            }
            let also = (canonical != kill).then_some(&canonical);
            // Through a reference to a payload, `replace(p, v)`, the callee writes that payload
            // and not the union or optional it is in. The least of the inputs that name it.
            let layers = kill_paths
                .iter()
                .flat_map(|p| {
                    let given: &[Origin] = match p.root {
                        dz_check::ties::Root::SelfValue => &receiver,
                        dz_check::ties::Root::Param(i) => &params[i],
                        dz_check::ties::Root::Static(_) => &[],
                    };
                    given.iter().filter(|o| o.target.followed_by(&p.steps) == exact).map(|o| {
                        if p.steps.is_empty() {
                            o.layers()
                        } else {
                            0
                        }
                    })
                })
                .min()
                .filter(|_| kill == exact)
                .unwrap_or(0);
            // Of the references lent, only one the clause names this kill through is what the
            // change goes through: another argument, or a static the callee kills, may own
            // what this one refers to (T-1229).
            let lent = std::mem::take(&mut self.through);
            let named = |input: usize| {
                let (root, origins) = match input.checked_sub(1) {
                    None => (dz_check::ties::Root::SelfValue, &receiver),
                    Some(i) => match params.get(i) {
                        Some(origins) => (dz_check::ties::Root::Param(i), origins),
                        None => return false,
                    },
                };
                owner(root, origins).is_some()
            };
            self.through = lent.iter().copied().filter(|(i, _)| named(*i)).collect();
            // What C is lent may be written and may be freed, where it is something that owns
            // memory. A plain struct of C's is only written, whatever it is a part of.
            let through = params.iter().zip(&signature.sig.params);
            let mut through =
                through.filter(|(o, _)| o.iter().any(|o| o.target == exact)).peekable();
            let plain = signature.sig.kills_unknown
                && !receiver_owns_kill
                && through.peek().is_some()
                && through
                    .all(|(_, p)| pointee(&p.ty).is_some_and(|t| owns_nothing(t, self.table)));
            let said = self.result.kills.len();
            self.kill_spelt(kill.clone(), layers, also, span, KillKind::Call);
            if plain {
                self.result.kills.truncate(said);
            }
            self.through = lent;
            let mut roots = std::iter::once((dz_check::ties::Root::SelfValue, &receiver))
                .chain(params.iter().enumerate().map(|(i, o)| (dz_check::ties::Root::Param(i), o)));
            let widened =
                roots.any(|(r, o)| owner(r, o).is_some() && self.is_widened(signature, r));
            let named = kill_paths.iter().any(|p| {
                let origins = match p.root {
                    dz_check::ties::Root::SelfValue => &receiver,
                    dz_check::ties::Root::Param(i) => &params[i],
                    dz_check::ties::Root::Static(_) => return false,
                };
                owner(p.root, origins).is_some()
                    && (signature.input_ty(p.root))
                        .is_some_and(|t| behind::names_a_field(self.table, t, &p.steps))
            });
            let viewed = self.ended_in_elements(signature, &canonical, widened, named);
            for viewed in viewed.into_iter().filter(|_| !plain) {
                self.kill_spelt(viewed, 0, None, span, KillKind::Call);
            }
            if !self.keeps_order(signature) {
                self.forget_order(&kill);
                if let Some(also) = also {
                    self.forget_order(also);
                }
            }
        }
        // Trusted whatever was known of the inputs: the callee's body is held to the tie its
        // signature declares, `in` or elided to its one view input (T-0114).
        let inputs = usize::from(signature.sig.takes_self.is_some())
            + signature
                .sig
                .params
                .iter()
                .filter(|p| dz_check::ties::view_input(self.table, &p.ty))
                .count();
        let declares = !signature.sig.ret_ties.is_empty() || inputs == 1;
        value.vouched |= declares
            && !signature.sig.is_unsafe
            && (signature.sig.has_body || signature.sig.takes_self.is_some());
        // A C or C++ result in nothing but raw pointers it was given has no tie (T-0378): a
        // pointer is untied, so `or` on it needs `unsafe`, and a reference, which is safe to
        // use as it is, needs it at the call.
        if dz_check::ties::foreign_untied(self.table, &signature.sig) {
            if matches!(view_result(&signature.sig.ret), Ty::Ref { .. }) {
                if self.unsafe_depth == 0 && !self.result.untied_references.contains(&span) {
                    self.result.untied_references.push(span);
                }
            } else {
                value = Value { owned: value.owned, ..Value::default() };
            }
        }
        self.foreign = outer_foreign;
        // A slice it gives may start anywhere in what it is `in`.
        for origin in value.origins_mut() {
            origin.shifted = true;
        }
        value.lent(&lenders)
    }

    /// Whether `ty` is no view and holds some, `(&T, i32)`, `[2]&T`, `(&T)?`, `List<&T>`.
    fn holds_some(&self, ty: &Ty) -> bool {
        !dz_check::ties::view_input(self.table, ty) && self.holds_views(ty)
    }

    /// The parameters of a constructor whose declared type names a type parameter this call
    /// gives a view, and that say no `into`.
    fn given_of_a_view_param(&self, signature: &Signature) -> Vec<usize> {
        let (Some(owner), Which::Ctor(index)) = (signature.owner, signature.which) else {
            return Vec::new();
        };
        let Ty::Named { sym, args } = signature.sig.ret.peeled_refs() else { return Vec::new() };
        if *sym != owner || !self.table.view_by_args(owner, args) {
            return Vec::new();
        }
        let views: Vec<u32> = self
            .table
            .type_params(owner)
            .iter()
            .zip(args)
            .filter(|(p, a)| p.param.view && self.table.stored_as_view(a))
            .map(|(p, _)| p.param.id)
            .collect();
        let Some(declared) = self.table.struct_sig(owner).and_then(|s| s.ctors.get(index)) else {
            return Vec::new();
        };
        let params = declared.params.iter().enumerate();
        params
            .filter(|(_, p)| p.into.is_none() && views.iter().any(|v| p.ty.mentions_param(*v)))
            .map(|(i, _)| i)
            .collect()
    }

    /// An input of the call at `call`, given at `at`, leads to `origin`, which the call may end by
    /// killing `kill`, reached through another input.
    fn led_into_a_kill(&mut self, origin: &Origin, kill: &Place, at: Span, call: Span) {
        if origin.dead.is_some() || !self.reported.insert(call) {
            return;
        }
        self.result.invalid_uses.push(InvalidUse {
            span: at,
            tie: origin.tie.clone(),
            next_pass: false,
            by_drop: false,
            unsaid: None,
            guard: false,
            killed: BodyKill { place: kill.clone(), span: call, kind: KillKind::Call },
        });
    }

    /// Adds to `scopes` each temporary a branch held for the statement around it, which
    /// lives past the branch: what `self.scopes` has now and `entry`, before it, had not.
    pub(super) fn hoisted(&self, entry: &[Vec<Exit>], scopes: &mut [Vec<Exit>]) {
        for ((now, was), into) in self.scopes.iter().zip(entry).zip(scopes) {
            for exit in now.iter().skip(was.len()) {
                if !into.contains(exit) {
                    into.push(*exit);
                }
            }
        }
    }

    /// The blocks `e` takes its value from.
    pub(super) fn takes_value_of(&mut self, e: ExprId) {
        let mut blocks = Vec::new();
        match &self.body.expr(e).kind {
            hir::ExprKind::Block(b) | hir::ExprKind::Formatted { body: b, .. } => blocks.push(*b),
            hir::ExprKind::If { then, else_branch, .. }
            | hir::ExprKind::IfLet { then, else_branch, .. } => {
                blocks.push(*then);
                blocks.extend(*else_branch);
            }
            hir::ExprKind::Switch { arms, default, .. } => {
                blocks.extend(arms.iter().map(|a| a.body));
                blocks.extend(*default);
            }
            hir::ExprKind::Or { clause: hir::OrClause::Block { body, .. }, .. } => {
                blocks.push(*body);
            }
            _ => {}
        }
        self.value_blocks.extend(blocks);
    }
}
