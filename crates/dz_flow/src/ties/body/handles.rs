//! What is behind an `Rc`, a `Box` or a lock's guard, and what a write there ends.

use super::*;

impl Analysis<'_> {
    /// Where each handle of the program may have been made (T-0543), when the whole program
    /// is known; `None` where only signatures are read, and every `Rc<T>`'s value is one
    /// place.
    pub(super) fn births(&self) -> Option<&crate::births::Births> {
        self.assumed.writes.as_deref().map(|w| &w.births)
    }

    /// Add to `into` the birthplaces of the handles argument `e` reaches.
    fn births_reached(&self, e: ExprId, into: &mut Option<crate::births::BirthSet>) {
        if let (Some(births), Some(all)) = (self.births(), into.as_mut()) {
            all.union(&births.reached(self.table, self.res, self.body, e));
        }
    }

    /// What argument or receiver `e` reaches through the `Rc`s and `Weak`s in it, one access
    /// for each type of value, with the birthplaces of the handles it reaches when known.
    pub(super) fn handle_accesses(&self, e: ExprId, write: bool, at: Span) -> Vec<Access> {
        let mut found = handles(self.table, self.body.ty(e), write, at);
        if let Some(births) = self.births() {
            let reached = births.reached(self.table, self.res, self.body, e);
            for a in &mut found {
                a.births = Some(reached.clone());
            }
        }
        found
    }

    /// What the call `callee(args)` writes through `Rc`s in the bodies it runs, worked out
    /// over the whole program (T-0544); nothing where only signatures are read. `at` is the call.
    pub(super) fn call_writes(
        &self,
        callee: &Callee,
        args: &[ExprId],
        at: ExprId,
    ) -> crate::rc_writes::Writes {
        match &self.assumed.writes {
            Some(w) => w.call(self.table, self.res, self.body, callee, args, at),
            None => crate::rc_writes::Writes::default(),
        }
    }

    /// See [`BodyAnalysis::shared_kills`].
    pub(super) fn shared_kills(&self) -> Vec<(Ty, Vec<Step>)> {
        if !self.result.incomplete.is_empty() || !self.result.unfollowed.is_empty() {
            return self.shared.iter().map(|(t, _)| (t.clone(), Vec::new())).collect();
        }
        let mut out: Vec<(Ty, Vec<Step>)> = Vec::new();
        for k in &self.result.kills {
            let Some((ty, _)) = self.shared.iter().find(|(_, r)| *r == k.place.local) else {
                continue;
            };
            // Past the pointer and the handle's birthplace: the guard itself going is no write.
            let Some([Step::Storage, _, path @ ..]) = k.place.steps.get(..) else { continue };
            if !self.owns_memory(&k.place) {
                continue;
            }
            let freed = (ty.clone(), path.to_vec());
            if !out.contains(&freed) {
                out.push(freed);
            }
        }
        out
    }

    /// Those of `handles` whose values the call may take a view into: it opens one that may
    /// be the same. `push(kid)` opens none (T-0817).
    pub(super) fn opened(
        &self,
        handles: &Handles,
        callee: &Callee,
        args: &[ExprId],
        at: ExprId,
    ) -> Handles {
        let some = !handles.receiver.is_empty() || handles.params.iter().any(|p| !p.is_empty());
        let known = some && !self.shared.is_empty() && self.assumed.writes.is_some();
        let w = known.then(|| self.call_writes(callee, args, at));
        let opens = |held: &Vec<Ty>| -> Vec<Ty> {
            let kept = |t: &&Ty| w.as_ref().is_none_or(|w| w.opens(self.table, t));
            held.iter().filter(kept).cloned().collect()
        };
        Handles {
            receiver: opens(&handles.receiver),
            params: handles.params.iter().map(opens).collect(),
        }
    }

    /// Where the values of `root`'s type may be that handles made at `births` hold, or all of
    /// them where that is not known: only those this body has views of (T-0543).
    fn values_of(&self, root: LocalId, births: Option<&crate::births::BirthSet>) -> Vec<Place> {
        let steps: Vec<Step> = match (births, self.shared_births.get(&root)) {
            (Some(b), Some(here)) => {
                here.iter().filter(|x| b.contains(*x)).map(birth_step).collect()
            }
            (Some(_), None) => Vec::new(),
            (None, _) => vec![Step::Elements],
        };
        let at = |step| Place::local(root).followed_by(&[Step::Storage, step]);
        steps.into_iter().map(at).collect()
    }

    /// A call may not free, through an `Rc` it reaches some other way, what its receiver or one
    /// of its arguments views (spec §14.5, D-0185): inside it they are taken as separate, so the
    /// view would be read after. Tested by path, so a function that replaces `names` may be
    /// given a view of `children`; what each frees is worked out from the bodies.
    pub(super) fn freed_through_an_rc(
        &mut self,
        callee: &Callee,
        (recv, called): (Option<&Value>, Option<&Value>),
        args: &[ExprId],
        values: &[Value],
        expression: ExprId,
    ) {
        if self.shared.is_empty() && !self.c_may_write() || self.assumed.writes.is_none() {
            return;
        }
        // What is given: the receiver, each argument, and a closure called, which hands its
        // body what it captured as arguments are handed.
        let mut given: Vec<(String, Option<Span>, Vec<Origin>)> = Vec::new();
        if let Some(r) = recv {
            let at = if r.places.is_empty() { &r.views } else { &r.places };
            given.push(("self".into(), None, at.clone()));
        }
        let names = self.signature(callee, args, expression);
        let name = |i: usize| {
            let p = names.as_ref().and_then(|s| s.sig.params.get(i));
            p.map_or_else(|| NO_NAME.to_owned(), |p| p.name.clone())
        };
        for (i, (a, v)) in args.iter().zip(values).enumerate() {
            given.push((name(i), Some(self.body.expr(*a).span), v.held_views()));
        }
        if let (Callee::Value(f), Some(v)) = (callee, called) {
            let at = self.body.expr(*f).span;
            given.push(("the closure".into(), Some(at), v.held_views()));
        }
        let shared = |o: &Origin| self.shared.iter().any(|(_, root)| *root == o.target.local);
        given.retain(|(.., origins)| {
            origins.iter().any(|o| shared(o) || self.ended_by_c(o).is_some())
        });
        if given.is_empty() {
            return;
        }
        // C itself is taken to do what its manual says with what it is given.
        let is_c = match callee {
            Callee::Value(f) => matches!(
                self.body.ty(*f).peeled_refs(),
                Ty::Fn { kills: dz_hir::ty::FnKills::Unknown, .. }
            ),
            _ => names.as_ref().is_some_and(|s| s.sig.kills_unknown),
        };
        let written = self.call_writes(callee, args, expression);
        let freed = self.places_freed(&written);
        let span = self.body.expr(expression).span;
        for (other, other_span, origins) in given {
            let meets = |f: &&Place| {
                origins.iter().any(|o| o.ended_by(f, Reach::Owned) || self.leads_to(o, f))
            };
            let by_c = || match written.into_c && !is_c {
                true => origins.iter().find_map(|o| self.ended_by_c(o)),
                false => None,
            };
            let Some(killed) = freed.iter().find(meets).cloned().or_else(by_c) else { continue };
            if self.reported.insert(span) {
                self.result.aliased_kills.push(AliasedKill {
                    span,
                    killed,
                    through: String::new(),
                    other,
                    other_span,
                    by_handle: true,
                });
            }
            return;
        }
    }

    /// The copy `copy` runs a `clone` that writes `w`: where that frees what is being copied, the
    /// `clone` goes on over memory that is gone, as a method does whose receiver it frees
    /// ([`Self::freed_through_an_rc`]). `from` is the value copied (T-1262).
    pub(super) fn copy_frees_its_source(
        &mut self,
        w: &crate::rc_writes::Writes,
        from: &Value,
        copy: ExprId,
    ) {
        if w.is_empty() {
            return;
        }
        let at = if from.places.is_empty() { &from.views } else { &from.places };
        let freed = self.places_freed(w);
        let meets =
            |f: &&Place| at.iter().any(|o| o.ended_by(f, Reach::Owned) || self.leads_to(o, f));
        let Some(killed) = freed.iter().find(meets) else { return };
        let span = self.body.expr(copy).span;
        if self.reported.insert(span) {
            self.result.aliased_kills.push(AliasedKill {
                span,
                killed: killed.clone(),
                through: String::new(),
                other: "self".into(),
                other_span: None,
                by_handle: true,
            });
        }
    }

    /// Where the locals not yet bound begin, for a `parallel for _ in …`, which names none of its
    /// own to tell what is from outside it (T-0943): locals are numbered as they are written.
    pub(super) fn next_local(&self) -> usize {
        let temporary =
            |l: &LocalId| self.body.held.iter().chain(&self.body.made).any(|t| t.1 == *l);
        let exits = self.scopes.iter().flatten().filter_map(|e| match e {
            Exit::Drop(l) => Some(*l),
            _ => None,
        });
        let bound = self.state.keys().copied().chain(exits).chain(self.body.params.iter().copied());
        bound
            .filter(|l| l.index() < self.body.locals.len() && !temporary(l))
            .map(|l| l.index() + 1)
            .max()
            .unwrap_or(0)
    }

    /// A pass of the innermost `parallel for` being walked writes the value of an `Rc` at
    /// `at`: any two `Rc`s of a type may hold one value, so another pass may write it too
    /// (spec §22.4, T-0544).
    pub(super) fn pass_writes_handle(&mut self, rc: Option<Ty>, at: Span, call: bool) {
        let Some(frame) = self.passes.last() else { return };
        let w = PassWritesHandle { rc, at, call, subject: frame.subject };
        if !self.result.pass_handle_writes.contains(&w) {
            self.result.pass_handle_writes.push(w);
        }
    }

    /// A call that may write the value of an `Rc` ends this body's views into the value of
    /// every `Rc` whose value may be the same (spec §14.5, T-0527). A callee writes one through
    /// a handle it reaches writably, `&mut` or given by value, and no clause says it: in its
    /// body the value is one place for its type, under no parameter. So the call is taken to
    /// write the value of each `Rc` type its writable arguments and receiver reach, of each a
    /// closure given to it captures other than through `&`, and of every one when it calls a
    /// `view fn` whose captures are not known. `std`'s functions write none of their own: its
    /// generic code cannot open a caller's `T`, only call what the program wrote for it, which
    /// `written` counts; and `Rc`'s and `Weak`'s own methods only count owners.
    /// What dies is what the value owns: a view of a plain field, `n.hits`, still reads valid
    /// memory, as after a write of the field.
    pub(super) fn rc_values_written(
        &mut self,
        callee: &Callee,
        args: &[ExprId],
        expression: ExprId,
    ) {
        if self.shared.is_empty() && !self.c_may_write() || self.assumed.freeing {
            return;
        }
        // What the callee's body writes, through handles of any kind: one it is lent through
        // `&` and clones, one it reaches through a `#[thread_local]` (T-0544).
        let written = self.call_writes(callee, args, expression);
        let read_only = |t: &Ty| {
            matches!(
                t,
                Ty::Ref { mutable: false, .. }
                    | Ty::Slice { mutable: false, .. }
                    | Ty::ConstSlice(_)
            )
        };
        let prelude = |sym: SymbolId, trait_too: bool| {
            let s = self.res.symbol(sym);
            s.module == self.res.prelude && (trait_too || s.kind != dz_resolve::SymbolKind::Trait)
        };
        let in_std = match callee {
            Callee::Fn { sym, .. } => prelude(*sym, false),
            Callee::Ctor { owner, .. } | Callee::Assoc { owner, .. } => prelude(*owner, false),
            // A trait's method may run the program's own implementation.
            // but on a type of `std`'s, `ds[0]`, it runs `std`'s; what that runs of the
            // program's is in `written` (T-0796).
            Callee::Method { recv, owner, .. } | Callee::BaseMethod { recv, owner, .. } => {
                let on = self.body.ty(*recv).peeled().named();
                prelude(*owner, on.is_some_and(|s| prelude(s, false)))
            }
            _ => false,
        };
        self.writes_freed(&written, self.body.expr(expression).span);
        // What the call is given a handle to write: its types, and the birthplaces of each, or
        // `None` where one is not known.
        let mut births = self.births().map(|_| crate::births::BirthSet::default());
        let mut reached: Vec<Ty> = Vec::new();
        let mut every = written.every;
        // A closure's captures are what it is given: one bound here is known, any other
        // function value may capture anything.
        let closure_of = |this: &Self, mut e: ExprId| {
            if let hir::ExprKind::Move(inner) = this.body.expr(e).kind {
                e = inner;
            }
            if let hir::ExprKind::Local(l) = this.body.expr(e).kind {
                e = this.closure_locals.get(&l).copied().unwrap_or(e);
            }
            this.closure_envs.get(&e).map(|env| env.iter().map(|(c, _)| *c).collect::<Vec<_>>())
        };
        let captured = |this: &Self, captures: Vec<ExprId>, reached: &mut Vec<Ty>| {
            // A capture is a reference to what it captures, or the value moved in: through
            // `&` it still writes what a `&mut` it captured points at.
            for c in captures {
                let t = match this.body.ty(c) {
                    Ty::Ref { mutable: false, inner } => inner.as_ref(),
                    t => t,
                };
                let writes = match t {
                    Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } => *mutable,
                    _ => !matches!(this.body.ty(c), Ty::Ref { mutable: false, .. }),
                };
                if writes {
                    reached.extend(this.table.handles_reached(t));
                }
            }
        };
        if let Callee::Value(f) = callee {
            match closure_of(self, *f) {
                Some(captures) => {
                    births = None;
                    captured(self, captures, &mut reached)
                }
                None => every = self.table.holds_view_fn(self.body.ty(*f)),
            }
        }
        if every {
            births = None;
        }
        if !in_std {
            let signature = self.signature(callee, args, expression);
            if let Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } = callee {
                if signature.as_ref().is_none_or(|s| s.sig.takes_self != Some(false)) {
                    reached.extend(self.table.handles_reached(self.body.ty(*recv)));
                    self.births_reached(*recv, &mut births);
                }
            }
            for (i, arg) in args.iter().enumerate() {
                if matches!(self.body.expr(*arg).kind, hir::ExprKind::DefaultArg(_)) {
                    continue;
                }
                let ty = self.body.ty(*arg);
                let param_reads = signature
                    .as_ref()
                    .and_then(|s| s.sig.params.get(i))
                    .is_some_and(|p| read_only(&p.ty));
                if !read_only(ty) && !param_reads {
                    reached.extend(self.table.handles_reached(ty));
                    self.births_reached(*arg, &mut births);
                }
            }
        }
        for arg in args {
            if let Some(captures) = closure_of(self, *arg) {
                births = None;
                captured(self, captures, &mut reached);
            }
        }
        let span = self.body.expr(expression).span;
        self.values_written(reached, every, births.as_ref(), span);
    }

    /// The values of the `Rc`s `reached`, or of `every` one, are written at `at`, through
    /// handles made at `births` when that is known: this body's views of what they own end.
    fn values_written(
        &mut self,
        reached: Vec<Ty>,
        every: bool,
        births: Option<&crate::births::BirthSet>,
        at: Span,
    ) {
        for (ty, root) in self.shared.clone() {
            if every || reached.iter().any(|rc| self.table.handles_meet(&ty, rc)) {
                // Only the values of the handles written through, where their birthplaces
                // are known, and only those this body has views of can be ended: one kill
                // each, not one for every birthplace the call may write, which may be
                // thousands.
                for value in self.values_of(root, births) {
                    self.kill(value, at, KillKind::Call);
                }
            }
        }
        self.now_written(reached);
    }

    /// `w` is written at `at`: this body's views of what it frees end, each by its path in the
    /// value (D-0185).
    fn writes_freed(&mut self, w: &crate::rc_writes::Writes, at: Span) {
        for freed in self.places_freed(w) {
            self.kill(freed, at, KillKind::Call);
        }
        self.now_written(w.rcs.iter().map(|(t, _)| t.clone()));
        if w.into_c {
            self.written_by_c(at);
        }
    }

    /// Whether a call into C may end a view anywhere: the program names a C global that has a tag
    /// or is a C++ object.
    pub(super) fn c_may_write(&self) -> bool {
        self.assumed.writes.as_ref().is_some_and(|w| !w.c_globals.is_empty())
    }

    /// The place C may write that ends `origin`: one of the library's globals, or what a
    /// parameter refers to, which may be one (spec §15.2, T-1146).
    fn ended_by_c(&self, origin: &Origin) -> Option<Place> {
        let root = origin.tie.local;
        let mut may_be = Vec::new();
        if root.index() < self.body.locals.len() && self.body.params.contains(&root) {
            let local = self.body.local(root);
            let to = pointee(&local.ty).or((local.name == "self").then_some(&local.ty));
            may_be.extend(to.map(|t| (t.clone(), Place::local(root))));
            // Further in: a member of the `&c::Val` a view struct keeps.
            if let Some(p) = &origin.payload {
                may_be.extend(self.place_ty(&p.whole).map(|t| (t, p.whole.clone())));
            }
        }
        // A struct of Dazzle's is in none of them, whatever its `T` is: a `HashMap<K, V>` is its
        // own, where a `T` alone may be the library's struct.
        let is_dazzle_s = |t: &Ty| {
            let Some(sym) = t.peeled_refs().named() else { return false };
            matches!(self.table.get(sym), Some(ItemSig::Struct(_)))
                && self.res.cpp_path(sym).is_none()
        };
        may_be.retain(|(t, _)| !is_dazzle_s(t));
        self.assumed.writes.as_ref()?.c_globals.iter().find_map(|g| {
            let global = Place::local(crate::ties::static_local(*g));
            if origin.ended_within(&global, 0, Reach::Owned) {
                return Some(global);
            }
            let ty = crate::ties::static_ty(self.table, *g);
            may_be
                .iter()
                .filter(|(t, _)| may_hold(self.table, &ty, t.peeled_refs()))
                .find(|(_, at)| origin.ended_within(at, 0, Reach::Owned))
                .map(|(_, at)| at.clone())
        })
    }

    /// C runs at `at` and may write its globals. No clause says so, and none has to: what it ends
    /// is followed through the bodies, as what is written through an `Rc` is.
    fn written_by_c(&mut self, at: Span) {
        let mut state = std::mem::take(&mut self.state);
        let mut held = std::mem::take(&mut self.held);
        for value in state.values_mut().chain(&mut held) {
            for origin in value.origins_mut() {
                if origin.dead.is_some() {
                    continue;
                }
                if let Some(place) = self.ended_by_c(origin) {
                    origin.dead = Some(BodyKill { place, span: at, kind: KillKind::Call });
                }
            }
        }
        self.state = state;
        self.held = held;
    }

    /// Where, in the values this body has views of, `w` frees something.
    fn places_freed(&self, w: &crate::rc_writes::Writes) -> Vec<Place> {
        let mut out: Vec<Place> = Vec::new();
        for (ty, root) in &self.shared {
            if w.every {
                out.extend(self.values_of(*root, None));
                continue;
            }
            for (rc, births, path) in &w.frees {
                if self.table.handles_meet(ty, rc) {
                    let at = self.values_of(*root, self.births().map(|_| births));
                    out.extend(at.into_iter().map(|p| p.followed_by(path)));
                }
            }
        }
        out
    }

    /// Notes the types of `Rc` whose values were written, for [`Self::guards_dropped`].
    fn now_written(&mut self, tys: impl IntoIterator<Item = Ty>) {
        if self.drops.is_some() {
            for ty in tys {
                if !self.written.contains(&ty) {
                    self.written.push(ty);
                }
            }
        }
    }

    /// Values of the types `tys` die at `at`: what their `drop`s, their fields' and their
    /// elements' write through a handle ends this body's views of it, as a call that wrote it
    /// would (spec §14.5, T-0795). `value` is one being handed on past the drop.
    pub(super) fn dropped(&mut self, tys: &[Ty], at: Span, value: &mut Value) {
        let Some(writes) = self.assumed.writes.clone() else { return };
        for ty in tys {
            self.writes_end(writes.drop_of(self.table, ty), at, value);
        }
    }

    /// Code no line of the program calls by name, a `drop` or a `clone`, writes `w` at `at`.
    pub(super) fn writes_end(&mut self, w: crate::rc_writes::Writes, at: Span, value: &mut Value) {
        if !w.is_empty() || w.into_c {
            if !self.passes.is_empty() {
                if w.every {
                    self.pass_writes_handle(None, at, true);
                }
                for (rc, _) in &w.rcs {
                    self.pass_writes_handle(Some(rc.clone()), at, true);
                }
            }
            self.held.push(std::mem::take(value));
            self.writes_freed(&w, at);
            *value = self.held.pop().unwrap_or_default();
        }
    }

    /// `local` goes out of scope at `at`, and is dropped there unless it was moved out.
    pub(super) fn local_dropped(&mut self, local: LocalId, at: Span, value: &mut Value) {
        if self.drops.as_ref().is_some_and(|d| d.locals.contains(&local)) {
            self.dropped(&[self.body.local(local).ty.clone()], at, value);
        }
    }

    /// The guards taken in the block now ending are dropped. One holds the last share of its
    /// value only when the handle it came from went meanwhile, and dropping that one counted
    /// what the value's own drop writes: if nothing did, this drops nothing.
    pub(super) fn guards_dropped(&mut self, at: Span, value: &mut Value) {
        let depth = self.scopes.len();
        while let Some(&(guard, d, before)) = self.guards_open.last() {
            if d < depth {
                break;
            }
            self.guards_open.pop();
            let ty = self.body.local(guard).ty.clone();
            let Some(writes) = &self.assumed.writes else { continue };
            let w = writes.drop_of(self.table, &ty);
            if w.rcs.iter().any(|(t, _)| self.written[before.min(self.written.len())..].contains(t))
            {
                self.dropped(&[ty], at, value);
            }
        }
    }

    /// The value a guarded `Box` holds, as views of its `@value`, when `init` is the guard
    /// of a `Box` named by a place: `h.node`, a local, or one through a reference. `None`
    /// for anything else, whose target stays a view of its guard. A place expression is
    /// walked again here, which reads but changes nothing.
    /// The places of the `Rc` a guard is taken on, `init` being its `h.guard()`, when the
    /// handle is a place the walk can name without running anything (a local, a field, a
    /// tuple's part, through references) and it knows where that is. `None` keeps the guard:
    /// a temporary `Rc`, one in an element, a `Weak` or another handle (T-0002).
    pub(super) fn rc_handle(&mut self, init: ExprId) -> Option<Vec<Place>> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } =
            &self.body.expr(init).kind
        else {
            return None;
        };
        let recv = *recv;
        let rc = self.res.lookup(self.res.prelude, "Rc");
        if !matches!(self.body.ty(recv).peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == rc) {
            return None;
        }
        fn place(body: &Body, e: ExprId) -> bool {
            match body.expr(e).kind {
                hir::ExprKind::Local(_) => true,
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => place(body, base),
                _ => false,
            }
        }
        if !place(self.body, recv) {
            return None;
        }
        let value = self.expr(recv);
        if value.unknown {
            return None;
        }
        let places: Vec<Place> =
            self.targets(recv, &value).into_iter().map(|o| self.canonical(o).target).collect();
        let known = |p: &Place| crate::ties::static_of(p.local).is_none();
        (!places.is_empty() && places.iter().all(known)).then_some(places)
    }

    /// The block of the `if let` or `or` that took `guard`, a strong `Rc` of its own, ends at `span`,
    /// handing on `value`. It may have been the last one, so nothing got through it may be used
    /// after, even where the `Rc` it was taken of is still there: that one may be written over
    /// with nothing said, being no owner the ties check follows (spec §14.5, T-1323).
    pub(super) fn guard_ends(&mut self, guard: LocalId, span: Span, value: &mut Value) {
        let place = Place::local(guard);
        let held = self.held.iter_mut();
        for value in self.state.values_mut().chain(held).chain(std::iter::once(value)) {
            for origin in value.origins_mut() {
                if origin.lender && origin.dead.is_none() && origin.tie == place {
                    let place = place.clone();
                    origin.dead = Some(BodyKill { place, span, kind: KillKind::Drop });
                }
            }
        }
    }

    /// A kill of `place`, or a loss of track, while guards on `Rc`s are watched: a guard
    /// whose handle the kill may replace, or every one for a loss of track, must stay.
    ///
    /// Only a place at or above the handle's counts, `a.texture` or `a`: what is under it is
    /// in the value, `t.width` of `if let &mut t = a.texture`, or in the handle's own private
    /// fields, and writing there leaves the handle, and its count, where they are. A drop is
    /// not counted: one at a scope's end drops what that scope declared, which holds the
    /// handle only if something moved it there, a kill of its own; one at a `return`,
    /// `break` or `continue` leaves the code that could use the reference (T-0002).
    pub(super) fn guards_meet(&mut self, place: Option<&Place>, kind: KillKind) {
        if self.guard_watch.is_empty() || kind == KillKind::Drop {
            return;
        }
        let place = place.map(|p| self.canonical(Origin::at(p.clone())).target);
        for w in &self.guard_watch {
            let meets = match &place {
                Some(p) => w.handle.iter().any(|h| p.covers(h)),
                None => true,
            };
            if meets {
                self.guards_kept.insert(w.guard);
            }
        }
    }

    /// [`Self::guards_meet`] for memory a write or a `&mut` reaches: `origins`, or anything
    /// at all when where it is was lost.
    pub(super) fn guards_meet_origins(&mut self, origins: &[Origin], unknown: bool) {
        if self.guard_watch.is_empty() {
            return;
        }
        if unknown {
            self.guards_meet(None, KillKind::Assign);
        }
        for o in origins {
            self.guards_meet(Some(&o.target), KillKind::Assign);
        }
    }

    /// The `Box` a guard is made on, where it is a place: a local, a field or an element.
    pub(super) fn box_receiver(&self, init: ExprId) -> Option<ExprId> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } =
            &self.body.expr(init).kind
        else {
            return None;
        };
        let recv = *recv;
        let boxed = self.res.lookup(self.res.prelude, "Box");
        if !matches!(self.body.ty(recv).peeled_refs(), Ty::Named { sym, .. } if Some(*sym) == boxed)
        {
            return None;
        }
        let mut at = recv;
        loop {
            at = match &self.body.expr(at).kind {
                hir::ExprKind::Local(_) => return Some(recv),
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Ref { place: base, .. } => *base,
                // `xs[i]` on a container (spec §11).
                hir::ExprKind::Call { callee: Callee::Method { recv, owner, .. }, .. }
                    if ["Index", "IndexMut"]
                        .iter()
                        .any(|t| self.table.prelude_trait_named(t) == Some(*owner)) =>
                {
                    *recv
                }
                _ => return None,
            };
        }
    }

    /// Where the value of the `Box` that [`Self::box_receiver`] found is, `value` being what
    /// the box was evaluated to.
    pub(super) fn box_handle(&mut self, recv: ExprId, value: &Value) -> Option<Vec<Origin>> {
        let boxed = self.res.lookup(self.res.prelude, "Box");
        let ptr = Step::Field(crate::ties::canonical_field(self.table, boxed?, "m_ptr"));
        let views: Vec<Origin> = self
            .targets(recv, value)
            .into_iter()
            .map(|o| {
                if o.anywhere() {
                    return o;
                }
                // As `&xs[i]` is: the value, `@value`, kept valid by the allocation, which
                // a write, `null` or a move of the box ends (spec §6.7).
                let origin = Origin {
                    target: o.target.followed_by(&[ptr.clone(), Step::Storage, Step::Elements]),
                    tie: o.target.followed_by(&[ptr.clone(), Step::Storage]),
                    broad: false,
                    payload: None,
                    dead: o.dead,
                    unsaid: None,
                    lender: false,
                    shifted: false,
                    twice: false,
                };
                self.canonical(origin)
            })
            .collect();
        (!views.is_empty()).then_some(views)
    }
}
