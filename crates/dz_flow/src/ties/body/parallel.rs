//! What runs on other threads: what each may read, write and be lent (spec §22).

use super::*;

impl Analysis<'_> {
    /// What each argument of the `parallel` call `expression`, and its receiver or the function
    /// value it calls, reaches,
    /// and whether it writes it (spec §22.3): a `&mut` writes what it refers to, a `&` reads
    /// it; a view taken by value writes what it views unless it is `Share`; any other value
    /// is moved out of its place, a write, unless it is copied, which reads it.
    pub(super) fn record_parallel(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        recv: Option<&Value>,
        values: &[Value],
        expression: ExprId,
    ) {
        let mut found = Vec::new();
        // `grows`: what is reached may own memory, which the call could grow; only that is lent
        // (spec §22.12), while every write counts for the conflict check (§22.3).
        let reach =
            |this: &Self, origins: &[Origin], unknown: bool, write: bool, grows: bool, at: Span| {
                let moves = false;
                let mut out = Vec::new();
                if origins.is_empty() && unknown && write {
                    let births = None;
                    out.push(Access { place: None, shared: None, births, write, moves, grows, at });
                }
                for o in origins {
                    let place = Some(this.canonical(o.clone()).target);
                    let births = None;
                    out.push(Access { place, shared: None, births, write, moves, grows, at });
                }
                out
            };
        let signature = self.signature(callee, args, expression);
        // The callee grows an input only where its `kills` clause says, growing killing
        // `@items` (§6.7), and a clause is the most it may kill (T-0137): `age(&mut w.units)`
        // that kills nothing grows nothing, however its parameter's type could grow
        // (T-0529). With no signature, or its kills unknown, it may grow anything.
        let killed: Option<Vec<dz_check::ties::Root>> = signature.as_ref().and_then(|s| {
            if s.sig.kills_unknown {
                return None;
            }
            let scope = s.scope(self.table, self.res);
            let roots = s.sig.kills.iter().filter_map(|k| dz_check::ties::resolve(&scope, k).ok());
            Some(roots.map(|t| t.root).collect())
        });
        let may_kill =
            |root: dz_check::ties::Root| killed.as_ref().is_none_or(|k| k.contains(&root));
        if let (Some(value), Callee::Method { recv: r, .. } | Callee::BaseMethod { recv: r, .. }) =
            (recv, callee)
        {
            // A closure it holds may write what it captured, however the receiver is lent.
            let closure = self.table.holds_view_fn(self.body.ty(*r));
            let write =
                closure || signature.as_ref().is_none_or(|s| s.sig.takes_self != Some(false));
            let mut origins =
                if value.places.is_empty() { value.views.clone() } else { value.places.clone() };
            if closure {
                self.with_captured(&mut origins);
            }
            let origins = &origins;
            let grows =
                may_grow(self.table, self.body.ty(*r)) && may_kill(dz_check::ties::Root::SelfValue);
            let at = self.body.expr(*r).span;
            found.extend(reach(self, origins, value.unknown, write, grows, at));
            // A receiver taken by value is copied before the block starts.
            if signature.as_ref().is_none_or(|s| s.sig.takes_self.is_some()) {
                self.thread_local_lent(&origins.clone(), at);
            }
            let ty = self.body.ty(*r);
            let grows = may_kill(dz_check::ties::Root::SelfValue);
            found.extend(self.led_accesses(ty, value, !write, grows, at));
            // Its handles are read here; what the method writes through them, or any other
            // handle, is its body's, below (spec §22.4, D-0165).
            found.extend(self.handle_accesses(*r, false, at));
        }
        // A closure given to the call is each of its captures given to it: a `&mut` capture
        // writes its place and a `&` one reads it, as such an argument would (spec §22.7,
        // T-0470). Taken as one value, a closure reached its captures' views but wrote none.
        // A capture's node is the compiler's, at the closure's first byte: what is said about
        // it is said at the closure.
        let mut given: Vec<(Option<usize>, ExprId, Value, Span)> = Vec::new();
        // One the block calls is given what it captured as one given to a call is (T-0929).
        let run = match (callee, recv) {
            (Callee::Value(f), Some(value)) => Some((None, f, value)),
            _ => None,
        };
        let passed = args.iter().zip(values).enumerate().map(|(i, (a, v))| (Some(i), a, v));
        for (i, arg, value) in run.into_iter().chain(passed) {
            let span = self.body.expr(*arg).span;
            let mut closure = *arg;
            if let hir::ExprKind::Move(inner) = self.body.expr(closure).kind {
                closure = inner;
            }
            if let hir::ExprKind::Local(l) = self.body.expr(closure).kind {
                closure = self.closure_locals.get(&l).copied().unwrap_or(closure);
            }
            match self.closure_envs.get(&closure) {
                Some(env) => given.extend(env.iter().map(|(e, v)| (None, *e, v.clone(), span))),
                None => given.push((i, *arg, value.clone(), span)),
            }
        }
        for (i, arg, value, span) in &given {
            if matches!(self.body.expr(*arg).kind, hir::ExprKind::DefaultArg(_)) {
                continue;
            }
            // What the callee can do with it is what its parameter says: `&ys[0..1]` of a
            // writable list is a `&mut []i32` made before the block starts, and given to a
            // `&[]i32` parameter the call only reads it (T-0281).
            let read_only = |t: &Ty| {
                matches!(
                    t,
                    Ty::Ref { mutable: false, .. }
                        | Ty::Slice { mutable: false, .. }
                        | Ty::ConstSlice(_)
                )
            };
            let param_reads = signature
                .as_ref()
                .and_then(|s| s.sig.params.get((*i)?))
                .is_some_and(|p| read_only(&p.ty));
            self.thread_local_lent(&self.views_given(*arg, value), *span);
            let ty = self.body.ty(*arg);
            // A handle it reaches is read, however it is lent: the call writes an `Rc`'s value
            // only where its body does, which `call_writes` below says (spec §22.4, D-0165).
            // Replacing or dropping a handle writes the place that holds it, seen above as
            // the argument's own, and lowers a count that is atomic here (D-0154).
            found.extend(self.handle_accesses(*arg, false, *span));
            let mut captured = value.views.clone();
            let (origins, write) = match ty {
                // A view closure whose captures are not known here, or a value holding one, lent
                // or not: it may write any of them. Before the views below, which only read
                // (T-0929, T-1162).
                t if self.table.holds_view_fn(t) => {
                    self.with_captured(&mut captured);
                    (&captured, true)
                }
                Ty::Ref { mutable, .. } | Ty::Slice { mutable, .. } | Ty::Ptr { mutable, .. } => {
                    (&value.views, *mutable && !param_reads)
                }
                t if crate::ties::points(t) => (&value.views, false),
                t if self.table.placed_as_view(t) => (&value.views, !self.table.shareable(t)),
                // Moved, where the checker wrapped it so: its place is written. Otherwise a
                // copy, which reads its place, or a temporary, which has none.
                _ => match self.moved_from.get(arg) {
                    Some(from) => {
                        let at = *span;
                        for o in from {
                            let place = Some(self.canonical(o.clone()).target);
                            let a = Access {
                                place,
                                shared: None,
                                births: None,
                                write: true,
                                moves: true,
                                grows: false,
                                at,
                            };
                            found.push(a);
                        }
                        continue;
                    }
                    None => (&value.places, false),
                },
            };
            // A closure's capture, with no parameter of its own, may be grown by any.
            let grows = may_grow(self.table, ty)
                && i.is_none_or(|i| may_kill(dz_check::ties::Root::Param(i)));
            let at = *span;
            let mut reached = reach(self, origins, value.unknown, write, grows, at);
            // A view given by value reaches each type's part as what it holds of it says: a
            // query reading `Velocity` beside writing `Position` reads that part (§22.8).
            if write && self.table.placed_as_view(ty) && !matches!(ty, Ty::Ref { .. }) {
                for access in &mut reached {
                    let read = access.place.as_ref().is_some_and(|place| {
                        crate::ties::access::reads_part(self.table, self.res, ty, place)
                    });
                    if read {
                        access.write = false;
                        access.grows = false;
                    }
                }
            }
            found.extend(reached);
            let grows = i.is_none_or(|i| may_kill(dz_check::ties::Root::Param(i)));
            found.extend(self.led_accesses(ty, value, param_reads, grows, at));
        }
        // What the callee writes through `Rc`s itself, however it reached the handles: one it
        // was lent through `&` and cloned, one in a `#[thread_local]` (spec §22.4, T-0544).
        // Said at the call, which is what writes.
        let written = self.call_writes(callee, args, expression);
        let at = self.body.expr(expression).span;
        let (write, moves, grows) = (true, false, false);
        for (rc, births) in written.rcs {
            let (shared, births) = (Some(rc), Some(births));
            found.push(Access { place: None, shared, births, write, moves, grows, at });
        }
        if written.every {
            found.push(Access { place: None, shared: None, births: None, write, moves, grows, at });
        }
        // What a call changes on another thread, where it may grow it, is lent: placed on the
        // heap if it is a local of this body, said in the `lends` clause if it is a
        // parameter's (spec §22.12). A value moved in is the call's own, and placement follows
        // it already.
        for a in &found {
            if let (true, false, true, Some(place)) = (a.write, a.moves, a.grows, &a.place) {
                self.lend_to_thread(place.local, a.at);
                self.lend_place(place.local, leading_fields(&place.steps), a.at);
            }
            // Written there at all, a parameter is in `lends`, so callers keep it apart from
            // what else they give this function (T-0268).
            if let (true, false, Some(place)) = (a.write, a.moves, &a.place) {
                self.written_on_thread(place.local, a.at);
            }
        }
        if let Some((_, accesses)) = &mut self.parallel {
            accesses.extend(found);
        }
    }

    /// Adds what each place of `origins` that may hold a closure views itself: what a closure in
    /// `s` captured, for `&s`.
    fn with_captured(&self, origins: &mut Vec<Origin>) {
        let mut seen: Vec<LocalId> = Vec::new();
        let mut i = 0;
        while let Some(o) = origins.get(i) {
            i += 1;
            let local = o.target.local;
            if seen.contains(&local) {
                continue;
            }
            seen.push(local);
            if let Some(held) = self.state.get(&local) {
                origins.extend(held.held_views().into_iter().filter(|o| !o.lender));
            }
        }
    }

    /// What a call of a `parallel` block reaches through the views kept where `value`, of type
    /// `ty`, refers: `&mut xs[..]` given as a `&mut &mut []T` writes `xs`, and so does a `&mut` of
    /// a view struct that holds one (spec §22.3, T-1136).
    fn led_accesses(
        &self,
        ty: &Ty,
        value: &Value,
        reads: bool,
        grows: bool,
        at: Span,
    ) -> Vec<Access> {
        // A view struct's place holds the views itself; a reference to one leads there.
        let of = match ty {
            Ty::Ref { inner, .. } => &**inner,
            Ty::Slice { elem, .. } => &**elem,
            ty => ty,
        };
        if !self.is_view(of) {
            return Vec::new();
        }
        let mut from = value.pointed();
        from.extend(value.places.iter().cloned());
        let shared =
            matches!(ty, Ty::Ref { mutable: false, .. } | Ty::Slice { mutable: false, .. });
        let write = !reads && !shared && !self.table.shareable(of);
        let grows = grows && write && may_grow(self.table, of);
        let access = |o: Origin| {
            let place = self.canonical(o).target;
            let part = crate::ties::access::reads_part(self.table, self.res, of, &place);
            let (write, grows) = (write && !part, grows && !part);
            let (place, moves) = (Some(place), false);
            Access { place, shared: None, births: None, write, moves, grows, at }
        };
        self.led_to(&from).into_iter().filter(|o| !o.lender).map(access).collect()
    }

    /// `origins` are reached by code on another thread: each that is in a `#[thread_local]`
    /// static is this thread's copy, which this thread goes on writing by name (D-0187).
    pub(super) fn thread_local_lent(&mut self, origins: &[Origin], at: Span) {
        if self.regions.is_some() || self.homes.is_some() {
            return;
        }
        for o in origins {
            let local = self.canonical(o.clone()).target.local;
            if self.assumed.giving && self.body.params.contains(&local) {
                self.result.read_on_threads.push((local, at));
            }
        }
        self.thread_local_given(origins, at, None);
    }

    /// `origins` go to another thread at `at`, or are given there to a function that gives
    /// them to one at `through`.
    fn thread_local_given(
        &mut self,
        origins: &[Origin],
        at: Span,
        through: Option<(FileId, Span)>,
    ) {
        for o in origins {
            let Some(sym) = static_of(self.canonical(o.clone()).target.local) else { continue };
            let said = self.result.thread_locals_lent.iter().any(|(s, a, _)| (*s, *a) == (sym, at));
            if self.table.is_thread_local(sym) && !said {
                self.result.thread_locals_lent.push((sym, at, through));
            }
        }
    }

    /// What the call `callee(args)` is given, against what the functions it may run give to
    /// another thread, which no signature says of what is only read there (T-0897).
    pub(super) fn gives_to_threads(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        recv: Option<&Value>,
        values: &[Value],
        expression: ExprId,
    ) {
        if !self.asks_threads() {
            return;
        }
        let target = Target::of(self.body, callee);
        if let (Some(v), Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }) =
            (recv, callee)
        {
            let signature = self.signature(callee, args, expression);
            let by_value = signature.is_some_and(|s| s.sig.takes_self.is_none());
            let origins = if by_value || v.places.is_empty() { &v.views } else { &v.places };
            self.given(&target, At::Receiver, &origins.clone(), self.body.expr(*recv).span);
        }
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            let at = match callee {
                Callee::Value(_) => At::Through(i, args.len()),
                _ => At::Arg(i),
            };
            self.given(&target, at, &self.views_given(*a, v), self.body.expr(*a).span);
        }
    }

    /// What the argument `arg` views. One read out of a reference to a view, as a closure
    /// reads a view it captured, has only the place it was read from: what that views, too.
    fn views_given(&self, arg: ExprId, value: &Value) -> Vec<Origin> {
        let mut views = value.held_views();
        if views.is_empty() && crate::ties::points(self.body.ty(arg)) {
            for o in &value.places {
                if let Some(held) = self.state.get(&o.target.local) {
                    views.extend(held.held_views());
                }
                views.push(o.clone());
            }
        }
        views
    }

    pub(super) fn asks_threads(&self) -> bool {
        self.regions.is_none()
            && self.homes.is_none()
            && (self.assumed.giving
                || self.assumed.writes.as_ref().is_some_and(|w| !w.threads.is_empty()))
    }

    pub(super) fn given(&mut self, target: &Target, at: At, origins: &[Origin], span: Span) {
        if self.assumed.giving {
            for o in origins {
                let local = self.canonical(o.clone()).target.local;
                if self.body.params.contains(&local) {
                    self.result.params_given.push((local, target.clone(), at, span));
                }
            }
            return;
        }
        let Some(writes) = &self.assumed.writes else { return };
        if let Some(through) = writes.threads.read(self.table, self.res, target, at) {
            self.thread_local_given(origins, span, Some(through));
        }
    }

    /// Record that this body lets another thread change what `local` reaches.
    pub(super) fn lend_to_thread(&mut self, local: LocalId, at: Span) {
        if !self.result.lent.iter().any(|(l, _)| *l == local) {
            self.result.lent.push((local, at));
        }
    }

    /// Record that another thread may grow what is under `fields` of `local` (T-0529).
    pub(super) fn lend_place(&mut self, local: LocalId, fields: Vec<String>, at: Span) {
        if !self.result.lent_places.iter().any(|(l, f, _)| *l == local && *f == fields) {
            self.result.lent_places.push((local, fields, at));
        }
    }

    /// A call to a function that `lends` some of its parameters: what this body gives it
    /// there is lent too (spec §22.12).
    pub(super) fn record_lends(
        &mut self,
        signature: &Signature,
        recv: Option<(&Value, Span)>,
        args: &[ExprId],
        values: &[Value],
    ) {
        let scope = signature.scope(self.table, self.res);
        for path in &signature.sig.lends {
            let Ok(tie) = dz_check::ties::resolve(&scope, path) else { continue };
            let (value, at) = match tie.root {
                dz_check::ties::Root::SelfValue => {
                    let Some((v, at)) = recv else { continue };
                    let origins = if v.places.is_empty() { &v.views } else { &v.places };
                    (origins.clone(), Some(at))
                }
                dz_check::ties::Root::Param(i) => {
                    let (Some(v), Some(a)) = (values.get(i), args.get(i)) else { continue };
                    (v.views.clone(), Some(self.body.expr(*a).span))
                }
                dz_check::ties::Root::Static(_) => continue,
            };
            let at = at.unwrap_or(signature.sig.span);
            self.thread_local_lent(&value, at);
            // The callee may grow what it lends only where its clause kills it: growing
            // kills `@items` (§6.7). Only then does its memory need the heap, and only what
            // the kill names, by the fields it goes through below the lent path: `kills
            // w.names@items lends w` grows `w.names`, not `w.units` (T-0529). Fields that
            // part from the lent path name nothing lent.
            let lent_fields = check_fields(&tie.steps);
            let grown: Vec<Vec<String>> = if signature.sig.kills_unknown {
                vec![lent_fields.clone()]
            } else {
                signature
                    .sig
                    .kills
                    .iter()
                    .filter_map(|k| dz_check::ties::resolve(&scope, k).ok())
                    .filter(|t| t.root == tie.root)
                    .filter_map(|t| {
                        let killed = check_fields(&t.steps);
                        if killed.starts_with(&lent_fields) {
                            Some(killed)
                        } else if lent_fields.starts_with(&killed) {
                            Some(lent_fields.clone())
                        } else {
                            None
                        }
                    })
                    .collect()
            };
            let grows =
                signature.sig.kills_unknown
                    || signature.sig.kills.iter().any(|k| {
                        dz_check::ties::resolve(&scope, k).is_ok_and(|t| t.root == tie.root)
                    });
            for o in value {
                let target = self.canonical(o).target;
                if grows {
                    self.lend_to_thread(target.local, at);
                }
                // Below the argument's own place, when that is a path of fields: `&mut
                // w.inner` lent, and `inner.names` killed, is `w.inner.names`.
                let own = leading_fields(&target.steps);
                let whole = own.len() == target.steps.len();
                for fields in &grown {
                    let mut place = own.clone();
                    if whole {
                        place.extend(fields.iter().cloned());
                    }
                    self.lend_place(target.local, place, at);
                }
                self.written_on_thread(target.local, at);
            }
        }
    }

    /// Record that another thread writes what the parameter `local` reaches, when it is one.
    pub(super) fn written_on_thread(&mut self, local: LocalId, at: Span) {
        let parameter = self.body.params.contains(&local);
        if parameter && !self.result.written_on_threads.iter().any(|(l, _)| *l == local) {
            self.result.written_on_threads.push((local, at));
        }
    }

    /// A call to a function that `lends`: nothing else it is given may reach what it lends,
    /// which another thread writes while the function may read the rest (spec §22.12,
    /// T-0268). As a `kills` clause keeps its argument apart (DZ0420), with every `Rc` of a
    /// type taken as one place (§14.5).
    #[allow(clippy::too_many_arguments)]
    pub(super) fn lent_apart(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        recv_at: Option<Span>,
        args: &[ExprId],
        values: &[Value],
        handles: &Handles,
        span: Span,
    ) {
        let scope = signature.scope(self.table, self.res);
        let mut inputs: Vec<Input<'_>> = Vec::new();
        if let Some(r) = recv {
            let origins = if r.places.is_empty() { &r.views } else { &r.places };
            let places = origins.iter().map(|o| self.canonical(o.clone()).target).collect();
            inputs.push(Input {
                index: None,
                name: "self".into(),
                at: recv_at,
                places,
                held: &handles.receiver,
            });
        }
        for (i, p) in signature.sig.params.iter().enumerate() {
            // A value taken by value is copied or moved in before the call starts, so it
            // reaches nothing of the caller's, but the `Rc`s in it still do.
            let view = crate::ties::given_views(&p.ty, self.table);
            let places = match values.get(i) {
                Some(v) if view => {
                    v.held_views().iter().map(|o| self.canonical(o.clone()).target).collect()
                }
                _ => Vec::new(),
            };
            let held = handles.params.get(i).map_or(&[][..], Vec::as_slice);
            let at = args.get(i).map(|a| self.body.expr(*a).span);
            inputs.push(Input { index: Some(i), name: p.name.clone(), at, places, held });
        }
        for path in &signature.sig.lends {
            let Ok(tie) = dz_check::ties::resolve(&scope, path) else { continue };
            let lent = match tie.root {
                dz_check::ties::Root::SelfValue => None,
                dz_check::ties::Root::Param(i) => Some(i),
                dz_check::ties::Root::Static(_) => continue,
            };
            let Some(l) = inputs.iter().position(|x| x.index == lent) else { continue };
            for o in 0..inputs.len() {
                if o == l {
                    continue;
                }
                let (lent_places, lent_held) = (&inputs[l].places, inputs[l].held);
                let (other_places, other_held) = (&inputs[o].places, inputs[o].held);
                let through = |places: &[Place], held: &[Ty]| {
                    places.iter().find_map(|p| {
                        let t = self.shared_type_of(p)?;
                        held.iter().any(|h| self.table.handles_meet(&t, h)).then_some(t)
                    })
                };
                let direct = lent_places
                    .iter()
                    .any(|p| other_places.iter().any(|q| p.covers(q) || q.covers(p)));
                let shared =
                    through(lent_places, other_held).or_else(|| through(other_places, lent_held));
                if (direct || shared.is_some()) && self.reported.insert(span) {
                    self.result.lent_aliases.push(LentAlias {
                        span,
                        callee: signature.name.clone(),
                        lent: inputs[l].name.clone(),
                        lent_at: inputs[l].at,
                        other: inputs[o].name.clone(),
                        other_at: inputs[o].at,
                        shared: if direct { None } else { shared },
                    });
                }
            }
        }
    }

    /// Hold the calls of one `parallel` block to §22.3's rule: a place one call writes is
    /// touched by no other call. One finding per pair of calls.
    pub(super) fn parallel_conflicts(&mut self, calls: &[(ExprId, Vec<Access>)]) {
        for (i, (a, a_reach)) in calls.iter().enumerate() {
            for (b, b_reach) in &calls[i + 1..] {
                // Two writes first, so a pair that both write is said as such, though one of
                // them also reads what it is lent (T-0544).
                let clash =
                    [true, false].into_iter().find_map(|both| self.clash(a_reach, b_reach, both));
                let Some((x, y)) = clash else { continue };
                let (writer, w, other, o) = if x.write { (a, x, b, y) } else { (b, y, a, x) };
                let place = match (&w.place, &o.place) {
                    (Some(p), Some(q)) => Some(if p.covers(q) { q.clone() } else { p.clone() }),
                    _ => None,
                };
                let shared = w.shared.clone().or_else(|| o.shared.clone());
                self.result.parallel_conflicts.push(ParallelConflict {
                    place: if shared.is_some() { None } else { place },
                    shared,
                    writer: *writer,
                    writer_at: w.at,
                    writer_moves: w.moves,
                    other: *other,
                    other_at: o.at,
                    other_writes: o.write,
                });
            }
        }
    }

    /// The first two accesses of two calls that meet, one a write, or both when `both`.
    fn clash(
        &self,
        a_reach: &[Access],
        b_reach: &[Access],
        both: bool,
    ) -> Option<(Access, Access)> {
        a_reach.iter().find_map(|x| {
            b_reach.iter().find_map(|y| {
                if !x.write && !y.write || both && !(x.write && y.write) {
                    return None;
                }
                let births_meet = match (&x.births, &y.births) {
                    (Some(a), Some(b)) => a.meets(b),
                    _ => true,
                };
                let meet = match (&x.shared, &y.shared) {
                    (Some(a), Some(b)) => self.table.handles_meet(a, b) && births_meet,
                    (Some(rc), None) => self.meets_shared(rc, x.births.as_ref(), &y.place),
                    (None, Some(rc)) => self.meets_shared(rc, y.births.as_ref(), &x.place),
                    (None, None) => match (&x.place, &y.place) {
                        (Some(p), Some(q)) => p.covers(q) || q.covers(p),
                        _ => true,
                    },
                };
                meet.then(|| (x.clone(), y.clone()))
            })
        })
    }

    /// A `parallel for` whose passes write their elements, in a container in an `Rc`'s value
    /// (`element` rooted where this body's views through one are), while the body reads an
    /// `Rc` that may hold that value: a pass would read what another writes (spec §22.4).
    pub(super) fn pass_handle_reads(
        &mut self,
        bindings: &[Option<LocalId>],
        element: &[Origin],
        frame: PassFrame,
        subject: Span,
    ) {
        let writes = bindings
            .iter()
            .flatten()
            .any(|l| matches!(self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
        if !writes {
            return;
        }
        let roots: Vec<Ty> = element
            .iter()
            .filter_map(|o| {
                let local = self.canonical(o.clone()).target.local;
                self.shared.iter().find(|(_, root)| *root == local).map(|(t, _)| t.clone())
            })
            .collect();
        let found = frame
            .handles
            .into_iter()
            .find(|(rc, _)| roots.iter().any(|container| self.table.handles_meet(container, rc)));
        if let Some((rc, read)) = found {
            let r = PassReadsHandle { rc, read, subject };
            if !self.result.pass_handle_reads.contains(&r) {
                self.result.pass_handle_reads.push(r);
            }
        }
    }

    /// A `parallel for` whose passes write their elements (`element`) while the body reads a
    /// local from outside that reaches them: one pass would read what another writes (spec
    /// §22.3). The subject's own local is `dz_check`'s, which tells its fields apart; this is
    /// every other name for the same memory, which only the ties walk can see (T-0276).
    pub(super) fn pass_alias_reads(
        &mut self,
        bindings: &[Option<LocalId>],
        element: &[Origin],
        reads: Vec<(LocalId, Vec<Origin>, Span)>,
        subject: Span,
    ) {
        let writes = bindings
            .iter()
            .flatten()
            .any(|l| matches!(self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
        if !writes {
            return;
        }
        // The container whose elements the passes write: `xs` of `xs[*]`, `ls[0]` of
        // `ls[0][*]`. What a read reaches is compared with it, not with the elements, since a
        // slice of the list is in its `@items`, `xs.m_data` and its storage, a place the
        // elements' `xs[*]` neither covers nor is under.
        let written: Vec<Place> = element
            .iter()
            .map(|o| {
                let mut place = self.canonical(o.clone()).target;
                if matches!(place.steps.last(), Some(Step::Elements | Step::Element(_))) {
                    place.steps.pop();
                }
                place
            })
            .collect();
        for (local, reach, read) in reads {
            let meets = reach.into_iter().any(|o| {
                let target = self.canonical(o).target;
                written.iter().any(|w| w.covers(&target) || target.covers(w))
            });
            if meets {
                let local = self.body.local(local).name.to_string();
                let r = PassReadsAlias { local, read, subject };
                if !self.result.pass_alias_reads.contains(&r) {
                    self.result.pass_alias_reads.push(r);
                }
            }
        }
    }

    /// The local an expression is a place in, through fields, parts, indexing, slicing,
    /// references and the calls that index or iterate a receiver.
    pub(super) fn place_root(&self, e: ExprId) -> Option<LocalId> {
        match &self.body.expr(e).kind {
            hir::ExprKind::Local(l) => Some(*l),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Index { base, .. }
            | hir::ExprKind::SliceRange { base, .. }
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Ref { place: base, .. } => self.place_root(*base),
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                self.place_root(*recv)
            }
            _ => None,
        }
    }

    /// The `Rc` types a call's receiver and each argument reach, for [`Self::invoke`].
    pub(super) fn handles_of(&self, callee: &Callee, args: &[ExprId]) -> Handles {
        let receiver = match callee {
            Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                handles_reached(self.table, self.body.ty(*recv))
            }
            _ => Vec::new(),
        };
        let params = args.iter().map(|a| handles_reached(self.table, self.body.ty(*a))).collect();
        Handles { receiver, params }
    }

    /// The `Rc` type whose value `place` is in, when it is rooted where this body's views
    /// through one are (see [`Self::shared_root`]).
    pub(super) fn shared_type_of(&self, place: &Place) -> Option<Ty> {
        self.shared.iter().find(|(_, root)| *root == place.local).map(|(t, _)| t.clone())
    }

    /// Whether `place` may be in the value of an `Rc` of type `rc`: it is rooted where this
    /// body's views through such an `Rc` are (see `shared_root`), or it cannot be followed.
    fn meets_shared(
        &self,
        rc: &Ty,
        births: Option<&crate::births::BirthSet>,
        place: &Option<Place>,
    ) -> bool {
        let Some(p) = place else { return true };
        // The value of one birthplace's handles is under its own element of the root
        // (T-0543): apart from an access reaching none of that birthplace.
        let born = match (births, p.steps.get(1)) {
            (Some(b), Some(Step::Element(Index::Literal(at)))) => b.contains(*at as u32),
            _ => true,
        };
        born && self
            .shared
            .iter()
            .any(|(t, root)| *root == p.local && self.table.handles_meet(t, rc))
    }

    /// Whether a method can do nothing with parameter `i` but keep it, drop it or hand it on: it is
    /// declared of a type parameter with no bound. Not a trait's or a `virtual` method, whose
    /// implementation may know the type. A call's own signature has the type it is given instead.
    fn kept_whole(&self, signature: &Signature, i: usize) -> bool {
        let Some(owner) = signature.owner.filter(|_| signature.which == Which::Plain) else {
            return false;
        };
        if !matches!(self.table.get(owner), Some(ItemSig::Struct(_))) {
            return false;
        }
        let methods = self.table.methods_sig(owner).map(|s| &s.methods);
        let Some(sig) = methods.and_then(|m| m.get(&signature.name)) else { return false };
        let Some(Ty::Param(p)) = sig.params.get(i).map(|p| &p.ty) else { return false };
        let mut known = sig.generics.iter().chain(self.table.type_params(owner));
        sig.has_body
            && sig.dispatch == dz_ast::Dispatch::Static
            && p.bounds.is_none()
            && known.any(|d| d.param.id == p.id && d.bounds.is_empty())
    }

    /// The signature a call's clauses are read from: its callee's, or, through a function
    /// value, the function type's, whose `sends` and `in … @home` place a call through it as
    /// a declaration's place a direct call (§6.7, T-0202).
    /// A container of views holds what it is given (T-0313): every `sends v to x` whose `x`
    /// is one, `self` or a parameter, hands it what `v` views. Called before the call's
    /// kills, which reach what it hands over as much as the rest. A call through a function
    /// value has no receiver, and a method named as one has its receiver as a parameter named
    /// `self` (T-0329), so there `self` is looked up as any parameter is.
    pub(super) fn hold_sent(
        &mut self,
        signature: &Signature,
        recv: Option<&Value>,
        values: &[Value],
        span: Span,
    ) {
        let param_at = |name: &str| signature.sig.params.iter().position(|p| p.name == name);
        for s in &signature.sig.sends {
            let within = s.what.root.name == s.to.root.name;
            if within || s.what.root.name == "self" && recv.is_some() {
                self.hold_sent_within(signature, s, recv, values, span);
                continue;
            }
            let Some(from) = param_at(&s.what.root.name) else {
                self.hold_sent_static(signature, s, recv, values, span);
                continue;
            };
            let Some(value) = values.get(from) else { continue };
            // What is behind the reference holds no view, so neither does what is handed over
            // of it, `other[*]` of `append` (T-1230).
            let plain = match &signature.sig.params[from].ty {
                Ty::Ref { inner, .. } if !s.what.steps.is_empty() => {
                    !inner.has_params()
                        && !matches!(**inner, Ty::Error)
                        && !self.table.stored_as_view(inner)
                        && !self.holds_views(inner)
                        && !crate::ties::contains_views(inner, self.table)
                }
                _ => false,
            };
            if plain {
                continue;
            }
            let to = match (s.to.root.name == "self", recv) {
                (true, Some(r)) => Some(r),
                _ => param_at(&s.to.root.name).and_then(|i| values.get(i)),
            };
            let Some(to) = to else { continue };
            // Held broad: what `sends s to xs` hands over may point anywhere under `s`, so a
            // kill of `s@text` ends it as much as one of `s`.
            // The contents of what a reference refers to, `other[*]`, hold the views kept there:
            // the reference itself is not handed over (T-1230).
            let inside =
                !s.what.steps.is_empty() && matches!(signature.sig.params[from].ty, Ty::Ref { .. });
            // But a body that knows nothing of its `T` can only keep the value itself: what
            // `o.push(&mut l)` keeps refers to `l`, so `o[0].push(1)` ends what `l` owns and not
            // `l`, and can be written twice (T-1343).
            let itself = s.what.steps.is_empty() && self.kept_whole(signature, from);
            let mut sent: Vec<Origin> = Vec::new();
            for o in value.held_views() {
                let kept = if inside { self.kept_in(&o) } else { None };
                for o in kept.unwrap_or_else(|| vec![o]) {
                    let all = if itself { vec![o] } else { o.anywhere_in() };
                    for o in all {
                        if !sent.contains(&o) {
                            sent.push(o);
                        }
                    }
                }
            }
            let nowhere = sent.iter().all(|o| o.lender);
            let lost = value.unknown || (nowhere && !value.exact);
            for h in self.kept_by(to) {
                if lost {
                    self.not_exact(h);
                }
                if sent.is_empty() {
                    continue;
                }
                let at = self.sent_at(signature, s, to, h);
                self.hold(h, &at, &sent, span);
            }
        }
    }

    /// `sends NAMES to t`: what `t` is keeps a view into the static from now on (T-1366).
    fn hold_sent_static(
        &mut self,
        signature: &Signature,
        send: &dz_ast::Send,
        recv: Option<&Value>,
        values: &[Value],
        span: Span,
    ) {
        let scope = signature.scope(self.table, self.res);
        let Ok(what) = dz_check::ties::resolve(&scope, &send.what) else { return };
        let dz_check::ties::Root::Static(sym) = what.root else { return };
        let to = match (send.to.root.name == "self", recv) {
            (true, Some(r)) => Some(r),
            _ => {
                let i = signature.sig.params.iter().position(|p| p.name == send.to.root.name);
                i.and_then(|i| values.get(i))
            }
        };
        let Some(to) = to else { return };
        let of = Origin::at(Place::local(crate::ties::static_local(sym))).broadened();
        for h in self.kept_by(to) {
            let at = self.sent_at(signature, send, to, h);
            self.hold(h, &at, std::slice::from_ref(&of), span);
        }
    }

    /// Where in `holder`, which `to` is or is a part of, a call puts what `send` hands on.
    fn sent_at(
        &self,
        signature: &Signature,
        send: &dz_ast::Send,
        to: &Value,
        holder: LocalId,
    ) -> Vec<Lent> {
        let steps = self.clause_steps(signature, &send.to);
        let pointed = to.pointed();
        let at = if to.places.is_empty() { &pointed } else { &to.places };
        let mut found: Vec<Lent> = at
            .iter()
            .filter(|o| o.target.local == holder)
            .map(|o| self.lent_at(&o.target.followed_by(&steps), false))
            .collect();
        // Behind something else that leads there, if what is given may put it any further, and by where
        // it leads to: a list of `&T` keeps what is pushed, and writes nothing its elements refer to.
        if found.is_empty() {
            let further = |o: &Origin, steps: &[Step]| {
                !matches!(self.lent_at(&o.target.followed_by(steps), false), Lent::Own)
            };
            let there = self.led_to(at);
            let mut there = there.iter().filter(|o| o.target.local == holder).peekable();
            let goes = at.iter().any(|o| further(o, &steps))
                && (there.peek().is_none() || there.any(|o| further(o, &[])));
            found.push(if goes { Lent::Maybe } else { Lent::Own });
        }
        found
    }

    /// What `send` hands on from the receiver, or from a value to another part of it, `sends
    /// self.text to self.out`: what a view struct views goes where a `&mut` it keeps leads
    /// (T-1321). Which of its views the path names is not told apart.
    fn hold_sent_within(
        &mut self,
        signature: &Signature,
        send: &dz_ast::Send,
        recv: Option<&Value>,
        values: &[Value],
        span: Span,
    ) {
        let of = |name: &str| match (name == "self", recv) {
            (true, Some(r)) => Some((r, signature.self_ty.clone())),
            _ => {
                let i = signature.sig.params.iter().position(|p| p.name == name)?;
                Some((values.get(i)?, Some(signature.sig.params[i].ty.clone())))
            }
        };
        let (Some((from, ty)), Some((to, _))) = (of(&send.what.root.name), of(&send.to.root.name))
        else {
            return;
        };
        if !ty.as_ref().is_none_or(|t| self.is_view(t.peeled_refs())) {
            return;
        }
        let scope = signature.scope(self.table, self.res);
        // A list of values that hold no view keeps none of what it is given.
        if let Some(goes) = crate::ties::path_ty(&scope, &send.to) {
            let goes = if let Ty::Ref { inner, .. } = &goes { &**inner } else { &goes };
            if !self.is_view(goes) && !goes.has_params() {
                return;
            }
        }
        // Where the value is: what it views is in `held_views`.
        let places = if from.places.is_empty() { from.pointed() } else { from.places.clone() };
        let mut sent: Vec<Origin> = Vec::new();
        let mut add = |o: Origin| {
            if !sent.contains(&o) {
                sent.push(o);
            }
        };
        let named = crate::ties::path_ty(&scope, &send.what);
        for o in &places {
            // Memory of its own, which is where it is, or views of other places.
            let own = named.as_ref().is_none_or(|t| !self.is_view(t.peeled_refs()));
            if own || self.is_param(o.target.local) {
                o.anywhere_in().into_iter().for_each(&mut add);
            }
        }
        // What the struct views, and what is kept there in turn where a view of that may be handed on:
        // not what a list it was lent holds, for a slice of numbers.
        let deeper = named.as_ref().is_none_or(|t| self.leads_to_views(t, false));
        let held = match deeper {
            true => self.led_to(&places),
            false => self.load(&places).into_iter().filter(|o| !places.contains(o)).collect(),
        };
        for o in held.into_iter().chain(from.held_views()) {
            o.anywhere_in().into_iter().for_each(&mut add);
        }
        if sent.is_empty() {
            return;
        }
        let within = send.what.root.name == send.to.root.name;
        for h in self.kept_by(to) {
            // The value views what it does already.
            if within && !deeper && !self.is_param(h) && places.iter().any(|o| o.target.local == h)
            {
                continue;
            }
            let given: Vec<Origin> = match self.is_param(h) {
                true => sent.clone(),
                // Nothing is a view of itself.
                false => sent.iter().filter(|o| o.target.local != h).cloned().collect(),
            };
            let at = self.sent_at(signature, send, to, h);
            self.hold(h, &at, &given, span);
        }
    }
}
