//! Blocks, statements and the ways out of them.

use super::*;

impl Analysis<'_> {
    pub(super) fn block(&mut self, block: BlockId) -> Value {
        let marked = self.body.unsafe_blocks.contains(&block);
        // `unsafe` may write a handle through a pointer the walk does not follow (T-0002).
        if marked {
            self.guards_meet(None, KillKind::Assign);
        }
        self.unsafe_depth += u32::from(marked);
        let value = self.block_inner(block);
        if marked {
            self.end_moves_out(self.unsafe_depth);
        }
        self.unsafe_depth -= u32::from(marked);
        value
    }

    fn block_inner(&mut self, block: BlockId) -> Value {
        let frame = self.scopes.len();
        let held = self.held.len();
        if let Some(regions) = &mut self.regions {
            if regions.sites.iter().any(|(_, b)| *b == block) {
                regions.active.insert(block, frame);
                regions.active_held.insert(block, held);
            }
        }
        let value = self.block_scope(block);
        // The region is released after everything in the block has dropped (spec §14.6).
        if self.regions.as_ref().is_some_and(|r| r.active.contains_key(&block)) {
            self.region_end(block, frame, Some(&value), self.held.len());
            if let Some(regions) = &mut self.regions {
                regions.active.remove(&block);
                regions.active_held.remove(&block);
            }
        }
        value
    }

    fn block_scope(&mut self, block: BlockId) -> Value {
        let bound = self.bound_in.get(&block).into_iter().flatten();
        self.scopes.push(bound.map(|l| Exit::Drop(*l)).collect());
        let mut value = Value::default();
        let stmts = self.body.block(block).stmts.clone();
        let taken = self.value_blocks.contains(&block);
        // A constant's or a default's own block gives its value, with nothing to mark it.
        let given = block == self.body.root && dz_check::lift::is_value(&self.body.owner);
        for (i, &stmt) in stmts.iter().enumerate() {
            if !self.live {
                break;
            }
            value = match self.body.stmt(stmt).kind {
                hir::StmtKind::Expr(e)
                    if taken
                        && i + 1 == stmts.len()
                        && !matches!(self.body.ty(e), Ty::Void | Ty::Never) =>
                {
                    let value = self.on_its_own(e);
                    self.passed(e, value)
                }
                // What a call hands back that nothing takes is dropped as its statement ends,
                // the last statement of a function too: the block does not hand it on (T-0919).
                hir::StmtKind::Expr(_) if !taken && !given => {
                    self.stmt(stmt);
                    Value::default()
                }
                _ => self.stmt(stmt),
            };
        }
        // The guards taken in this block end with it, before its drops (T-0002).
        if self.drops.is_some() {
            self.guards_dropped(self.body.block(block).span, &mut value);
        }
        let depth = self.scopes.len();
        self.guard_watch.retain(|w| w.depth < depth);
        self.leave_scope(self.body.block(block).span, &mut value);
        value
    }

    /// The scope walked last ends at `span`: its locals drop and its defers run, the last
    /// declared first, and the views `value` hands on into any of them are dead.
    pub(super) fn leave_scope(&mut self, span: Span, value: &mut Value) {
        let exits = self.scopes.pop().unwrap();
        for exit in exits.into_iter().rev() {
            match exit {
                // Drops can end a view returned by the block. This includes a local
                // declared inside a nested block and referenced by a binding outside it.
                Exit::Drop(local) => {
                    self.drop_reads(local, self.body.local(local).span);
                    self.local_dropped(local, span, value);
                    self.kill(Place::local(local), span, KillKind::Drop);
                    self.state.remove(&local);
                    // The block's value is copied or moved out before its locals drop, so a
                    // local it was read from is not where it lives: `{ let q = 4  q }` is a
                    // temporary, as `&{ … }` of it is a reference to one. A view into the
                    // local still dies with it, below.
                    value.places.retain(|o| !o.ended_by(&Place::local(local), Reach::All));
                    for origin in value.origins_mut() {
                        if origin.dead.is_none()
                            && origin.ended_by(&Place::local(local), Reach::All)
                        {
                            origin.dead = Some(BodyKill {
                                place: Place::local(local),
                                span,
                                kind: KillKind::Drop,
                            });
                        }
                    }
                }
                Exit::Guard(guard) => self.guard_ends(guard, span, value),
                // A diverging edge still executes its defers, so liveness is restored for
                // this statement alone.
                Exit::Defer(stmt) => {
                    let live = std::mem::replace(&mut self.live, true);
                    self.deferred(stmt);
                    self.live = live;
                }
            }
        }
    }

    /// A deferred statement, run as its block ends, in a scope of its own: a temporary it
    /// holds is gone when it is done.
    pub(super) fn deferred(&mut self, stmt: StmtId) {
        self.scopes.push(Vec::new());
        self.stmt(stmt);
        let span = self.body.stmt(stmt).span;
        for exit in self.scopes.pop().unwrap_or_default().into_iter().rev() {
            match exit {
                Exit::Drop(local) => {
                    self.drop_reads(local, self.body.local(local).span);
                    self.local_dropped(local, span, &mut Value::default());
                    self.kill(Place::local(local), span, KillKind::Drop);
                }
                Exit::Guard(guard) => self.guard_ends(guard, span, &mut Value::default()),
                Exit::Defer(_) => {}
            }
        }
    }

    pub(super) fn stmt(&mut self, id: StmtId) -> Value {
        let outer = std::mem::replace(&mut self.held_scope, self.scopes.len().saturating_sub(1));
        let made = self.made.len();
        let own_block = std::mem::replace(&mut self.own_block, false);
        let mut value = self.stmt_inner(id);
        self.held_scope = outer;
        self.made_end(made, self.body.stmt(id).span, &mut value);
        self.own_block = own_block;
        if self.live {
            // What each pass of a loop runs is where the pass begins ([`Self::loop_body`]).
            if !matches!(self.body.stmt(id).kind, hir::StmtKind::For { .. }) {
                self.stmt_writes(id, &mut value);
            }
            let tys = self.drops.as_ref().map(|d| d.at_end(self.body, id)).unwrap_or_default();
            self.dropped(&tys, self.body.stmt(id).span, &mut value);
        }
        value
    }

    /// What the statement `id` writes by what it runs with no call written.
    pub(super) fn stmt_writes(&mut self, id: StmtId, value: &mut Value) {
        if self.shared.is_empty() && self.passes.is_empty() && !self.c_may_write() {
            return;
        }
        let w = self.assumed.writes.as_ref();
        let w = w.map(|w| w.stmt_of(self.table, self.res, self.body, id)).unwrap_or_default();
        let at = match &self.body.stmt(id).kind {
            hir::StmtKind::For { subject, .. } => self.body.expr(*subject).span,
            _ => self.body.stmt(id).span,
        };
        self.writes_end(w, at, value);
    }

    fn stmt_inner(&mut self, id: StmtId) -> Value {
        let node = self.body.stmt(id).clone();
        match node.kind {
            hir::StmtKind::Let { local, init } => {
                let value = init.map(|e| self.expr(e)).unwrap_or_default();
                let value = match init {
                    Some(e) => self.passed(e, value),
                    None => value,
                };
                if let Some(local) = local {
                    if let Some(e) = init.filter(|_| !self.body.local(local).mutable) {
                        if let hir::ExprKind::Closure { .. } = self.body.expr(e).kind {
                            self.closure_locals.insert(local, e);
                        }
                    }
                    self.bind(local, value);
                    self.scopes.last_mut().unwrap().push(Exit::Drop(local));
                }
            }
            hir::StmtKind::LetTuple { locals, init } => {
                // Each name takes its own part's views, as `t.0` would.
                let value = self.expr(init);
                let value = self.passed(init, value);
                let known = !value.parts.is_empty();
                // A tuple a call returns is in the call's tie as a whole (§6.7), so each
                // part that can hold a view may point anywhere the whole does.
                let whole = !known && !value.unknown && !value.points_nowhere();
                // One that holds exactly no view, as a call given only literals returns, is a
                // whole that points at nothing that dies, and so is each part (T-0531). An
                // empty value the walk lost track of is not `exact`, and is unknown (T-0275).
                let nothing = !known && !value.unknown && value.points_nowhere() && value.exact;
                if !known
                    && !whole
                    && !nothing
                    && crate::ties::contains_views(self.body.ty(init), self.table)
                {
                    self.unchecked(node.span, "tuple view destructuring is not modeled yet");
                }
                for (i, local) in locals.into_iter().enumerate() {
                    if let Some(local) = local {
                        let part = if known {
                            value.part(i)
                        } else if whole {
                            Value { views: value.views.clone(), ..Value::default() }
                        } else if nothing {
                            Value { exact: true, ..Value::default() }
                        } else {
                            Value { unknown: true, ..Value::default() }
                        };
                        // A region held by the tuple as a whole may be any part's.
                        let mut part = part;
                        for site in &value.owned {
                            if !part.owned.contains(site) {
                                part.owned.push(*site);
                            }
                        }
                        self.bind(local, part);
                        self.scopes.last_mut().unwrap().push(Exit::Drop(local));
                    }
                }
            }
            hir::StmtKind::Assign { target, op, value: value_expr, bind } => {
                // The emitter evaluates the RHS before the destination.
                let value = self.expr(value_expr);
                let value = self.passed(value_expr, value);
                // A constructor binding a reference field: nothing was there to kill, and the
                // struct being built is in what the constructor's elided result names
                // (§6.7).
                if bind {
                    self.kept_in_field(target, &value, node.span);
                    self.bound_field(target, &value);
                    self.lost(&value.all_owned(), "a reference field", node.span);
                    return Value::default();
                }
                self.region_assign(target, op, &value, node.span);
                self.homes_assign(target, op, &value, node.span);
                let ty = self.body.ty(target);
                // What is written: through a reference it is what that refers to. A `&T`
                // that is an element of an array or a part of a tuple, the only one that is
                // assigned, is itself replaced, as a `&str` is (§5.2, T-0916).
                let written = match ty {
                    Ty::Ref { mutable: true, inner } => &**inner,
                    _ => ty,
                };
                // Writing a local replaces any `Rc` in it, which the ties check counts as no
                // kill, since guards are what keep a view of its value valid (T-0002).
                if let hir::ExprKind::Local(local) = self.body.expr(target).kind {
                    if !matches!(ty, Ty::Ref { .. }) {
                        self.guards_meet(Some(&Place::local(local)), KillKind::Assign);
                    }
                }
                if op == hir::AssignOp::Assign {
                    if let hir::ExprKind::Local(local) = self.body.expr(target).kind {
                        if crate::ties::points(ty) && !matches!(ty, Ty::Ref { .. }) {
                            // Pointer/slice/str assignment retargets the local; assigning
                            // to a reference writes the referent instead.
                            self.bind(local, value);
                            return Value::default();
                        }
                        if !crate::ties::points(ty) && crate::ties::contains_views(ty, self.table) {
                            // A struct or tuple holding views takes the new value's; the
                            // old ones are read only by the old value's `drop`, and what
                            // the old value owned dies.
                            self.drop_reads(local, node.span);
                            if moves_memory(ty, self.table) {
                                self.kill(Place::local(local), node.span, KillKind::Assign);
                            }
                            self.bind(local, value);
                            return Value::default();
                        }
                    }
                    // So does assigning one of a local tuple's parts: `t.0 = b.first()`.
                    if crate::ties::points(ty) && !matches!(ty, Ty::Ref { mutable: true, .. }) {
                        if let Some((local, path)) = self.tuple_path(target) {
                            let part = self.state.get_mut(&local).and_then(|value| {
                                path.iter().try_fold(value, |v, &i| v.parts.get_mut(i))
                            });
                            if let Some(part) = part {
                                *part = value.held();
                                return Value::default();
                            }
                        }
                    }
                }
                let given = self.body.ty(value_expr).clone();
                // As the emitter tells them apart (`assign`): a reference given to a `&T` slot
                // replaces it, and anything else is written to what the target refers to.
                let through = match ty {
                    Ty::Ref { mutable, inner } => {
                        !matches!(given, Ty::Ref { .. })
                            || *mutable && matches!(**inner, Ty::Ref { .. })
                    }
                    _ => false,
                };
                let stores = op == hir::AssignOp::Assign && self.is_view(written);
                if op == hir::AssignOp::Assign {
                    self.only_written(target);
                }
                // `t.a = v`, `a` all of `t` that holds a view: a dead one there is replaced.
                if stores && !through && !self.table.needs_drop(written) {
                    self.replaced_by(target);
                }
                let destination = self.expr(target);
                let at = self.written_at(target, through, &destination, &given);
                // Not what is written through a reference the struct holds, which is put there.
                if at.iter().all(|o| Some(o.target.local) == self.self_local()) {
                    self.kept_in_field(target, &value, node.span);
                }
                // A place reached through a reference must still be there to be written.
                if self.follows_views() && through {
                    self.read(&Value { views: at.clone(), ..Value::default() }, node.span);
                }
                self.guards_meet_origins(&at, destination.unknown);
                let mut value = value;
                if stores
                    && !through
                    && matches!(self.body.expr(target).kind, hir::ExprKind::Field { .. })
                {
                    // Beside what the struct's other fields refer to (T-1345).
                    let kept: Vec<Origin> = at
                        .iter()
                        .flat_map(|o| self.held_at(&Place::local(o.target.local)))
                        .collect();
                    let given = value.held_views();
                    views::mark_met(&mut value.views, &[(true, kept), (true, given)]);
                }
                if stores {
                    if !self.followed(value_expr, &value) {
                        self.unchecked(node.span, "what this view points into is not known");
                    }
                    let whole = match destination.unknown {
                        true => None,
                        false => self.replaced_whole(target, through, &at),
                    };
                    self.stored_in_part(target, &at, whole, through, &value, node.span);
                }
                if op == hir::AssignOp::Assign {
                    if matches!(self.body.expr(target).kind, hir::ExprKind::Field { .. })
                        && matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                    {
                        // A tied pointer field now names other memory. Only a tied one
                        // has views; an untied one stays unchecked (§6.7).
                        for origin in &destination.pointed() {
                            self.kill(origin.target.clone(), node.span, KillKind::Assign);
                        }
                    } else if moves_memory(written, self.table) {
                        // The slot itself stays where it is: a view of it, or of another
                        // element, survives, and only what the old value owned dies.
                        self.through =
                            self.written_through(target).map(|l| (0, l)).into_iter().collect();
                        for place in &at {
                            let (target, layers) = (place.target.clone(), place.layers());
                            // What a tuple or an optional the caller gave refers to has no name but
                            // the parameter's, and is not the parameter written over (T-1153).
                            let given =
                                target.steps.is_empty() && self.body.params.contains(&target.local);
                            let inside = through
                                && given
                                && !crate::ties::points(&self.body.local(target.local).ty);
                            if inside {
                                let owned = target.followed_by(&[Step::Storage]);
                                let kind = KillKind::Call;
                                self.result.kills.push(BodyKill {
                                    place: owned,
                                    span: node.span,
                                    kind,
                                });
                            }
                            self.kill_spelt(target, layers, None, node.span, KillKind::Assign);
                        }
                        self.through.clear();
                        if at.is_empty() {
                            self.incomplete(node.span, "assignment through unknown storage");
                        }
                    }
                }
            }
            // A block's value, `default { name.clone() }`, is taken by value as a `let`'s
            // is: a copy there builds in its own placement (T-0334).
            hir::StmtKind::Expr(e) => {
                self.discarded = Some(e);
                let value = self.expr(e);
                return self.passed(e, value);
            }
            hir::StmtKind::While { cond, body, label, .. } => {
                self.loop_body(Some(cond), body, label.map(|l| l.id), &[], None);
            }
            hir::StmtKind::For { bindings, subject, body, label, parallel, .. } => {
                let span = self.body.stmt(id).span;
                // A container is walked through the `iter()` its loop calls, whose result
                // is a struct holding a view. Its elements are the container's `[*]`
                // (§6.7), so they and the iterator are followed from the container itself.
                let walked = self.iterated_container(subject);
                let mut followed = walked.is_some();
                let mut static_subject = false;
                // A container no place holds, `for &s in make()`, which owns its elements and
                // is dropped when the loop ends (spec §6.5).
                let mut temporary = false;
                // The regions, or the homes, of what the loop takes its elements out of: each
                // is where the array was (T-1068).
                let mut taken = Vec::new();
                // The type of the elements of an array of references to views.
                let mut of_refs: Option<Ty> = None;
                // The guards its elements are got from, the loop's own iterator among them.
                let mut lenders;
                let one = match bindings.as_slice() {
                    [Some(l)] => Some(&self.body.local(*l).ty),
                    _ => None,
                };
                let (element, iterator) = match walked {
                    Some(container) => {
                        let mut value = self.expr(container);
                        // What the `iter()` it calls writes through an `Rc` (T-0943).
                        if let (hir::ExprKind::Call { callee, args }, Some(writes)) =
                            (&self.body.expr(subject).kind, self.assumed.writes.clone())
                        {
                            let w =
                                writes.call(self.table, self.res, self.body, callee, args, subject);
                            self.writes_end(w, self.body.expr(subject).span, &mut value);
                        }
                        let element = self.iterated_origins(container, &value, span);
                        lenders = self.lenders_of_elements(container, &value, one);
                        // Whether or not it holds a view: a `List<String>` holds none, and
                        // still frees its elements when dropped.
                        temporary = element.is_empty()
                            && value.places.is_empty()
                            && self.table.needs_drop(self.body.ty(container).peeled_refs());
                        // What `iter()` made is the loop's, and what it hands out may be in it.
                        let mut own = Value::default();
                        self.made_here(subject, &mut own);
                        let mut element = element;
                        if self.reaches_guard(self.body.ty(subject)) {
                            lenders.extend(own.places.iter().map(|o| self.lender(o, true)));
                        }
                        element.extend(own.places);
                        let iterator = Value { views: element.clone(), ..Value::default() };
                        (element, iterator)
                    }
                    None => {
                        let outer = std::mem::replace(&mut self.own_block, true);
                        let value = self.expr(subject);
                        self.own_block = outer;
                        taken = value.all_owned();
                        lenders = self.lenders_of_elements(subject, &value, one);
                        // `for &mut h in rows` over an array lends its own elements, which
                        // are written there, not what they view.
                        // So does one over an array of references to views, `[&mut s, &mut t]`:
                        // what is written through one is kept in `s`, not where `s` points
                        // (T-1136).
                        let lent = match self.body.ty(subject) {
                            Ty::Array { elem, .. } => {
                                if self.follows_views() && self.leads_to_views(elem, false) {
                                    of_refs = Some((**elem).clone());
                                }
                                of_refs.is_some()
                                    || bindings.iter().flatten().any(|l| {
                                        let ty = &self.body.local(*l).ty;
                                        matches!(ty, Ty::Ref { mutable: true, .. })
                                    })
                            }
                            _ => false,
                        };
                        let refers = self.follows_views()
                            && bindings
                                .iter()
                                .flatten()
                                .any(|l| self.leads_to_views(&self.body.local(*l).ty, false));
                        let viewed = match lent {
                            true => None,
                            false => self.iterated_view(subject, &value, refers),
                        };
                        // The elements of an array of views, or of one made here, are followed
                        // as what they view, so a name that refers to one is read through to
                        // there: there is no place between.
                        if (viewed.is_some() || value.places.is_empty())
                            && matches!(self.body.ty(subject), Ty::Array { .. })
                        {
                            let refs = bindings.iter().flatten();
                            self.stands_for_views.extend(
                                refs.filter(|l| matches!(self.body.local(**l).ty, Ty::Ref { .. })),
                            );
                        }
                        match viewed {
                            // A view struct's `Iterate` (T-0206): what `get` hands back is
                            // in what the struct views, named whole at `[*]` as an iterable
                            // type's elements are, so any kill under it ends both a binding
                            // and the loop's next pass.
                            Some(viewed) => {
                                followed = true;
                                // Over static text alone: its elements hold nothing that dies.
                                static_subject = viewed.iter().all(|o| o.lender);
                                lenders.extend(viewed.iter().filter(|o| o.lender).cloned());
                                let element: Vec<Origin> = viewed
                                    .iter()
                                    .filter(|o| !o.lender)
                                    .map(|o| {
                                        if o.anywhere() {
                                            o.clone()
                                        } else {
                                            Origin {
                                                target: o.target.followed_by(&[Step::Elements]),
                                                // In the memory the struct's view is tied to, not
                                                // at the place it points: `c` from `row.split(" ")`,
                                                // `row` itself taken from `line.split(",")`, is in
                                                // `line`, and a kill of `line@text` must reach it as
                                                // it reaches `row` (T-0321).
                                                tie: o.tie.clone(),
                                                broad: true,
                                                payload: None,
                                                dead: o.dead.clone(),
                                                unsaid: None,
                                                lender: false,
                                                shifted: true,
                                                twice: false,
                                            }
                                        }
                                    })
                                    .collect();
                                let iterator = Value { views: element.clone(), ..Value::default() };
                                (element, iterator)
                            }
                            None => {
                                // An array of literals, a `const` table, or an iterator over
                                // static text holds nothing that dies: its elements are
                                // followed, holding no view.
                                // Static only if it owns nothing: an iterator that owns its
                                // items, though it holds no view, frees them when dropped.
                                let owns =
                                    self.table.needs_drop(self.body.ty(subject).peeled_refs());
                                static_subject = value.exact && !value.unknown && !owns;
                                followed |= static_subject;
                                let mut element = self.index_origins(subject, &value, span);
                                // An array made here is in no place, and its elements point
                                // where its views do.
                                if element.is_empty()
                                    && matches!(self.body.ty(subject), Ty::Array { .. })
                                {
                                    element = value.held_views();
                                    element.retain(|o| !o.lender);
                                }
                                // An iterator over a temporary that owns its memory,
                                // `format!(…).split_whitespace()`, or a temporary iterator that
                                // owns its items: as a temporary container's elements, they die
                                // with the loop.
                                let owning_temporary = owns && value.places.is_empty();
                                if element.is_empty()
                                    && !static_subject
                                    && (owning_temporary || self.over_temporary(subject))
                                {
                                    temporary = true;
                                    followed = true;
                                }
                                let iterator = Value {
                                    views: self.targets(subject, &value),
                                    unknown: value.unknown,
                                    ..Value::default()
                                };
                                (element, iterator)
                            }
                        }
                    }
                };
                let iterator = iterator.lent(&lenders);
                // What each name is copied from, where the elements are such references: it refers
                // to what the element does, and one that refers to the element, `&p`, to the array.
                let part = |i: usize| match of_refs.as_ref()? {
                    Ty::Tuple(parts) if bindings.len() > 1 => parts.get(i),
                    whole => Some(whole),
                };
                let fresh = bindings
                    .iter()
                    .copied()
                    .enumerate()
                    .filter_map(|(i, local)| Some((i, local?)))
                    .map(|(i, local)| {
                        // A view struct or a `view T` element is in the same memory as a
                        // reference to one would be (D-0093).
                        let ty = &self.body.local(local).ty;
                        let mut value =
                            if temporary && (crate::ties::points(ty) || self.holds_views(ty)) {
                                // Into the temporary, which nothing else names: the binding stands
                                // for it, so a view of it kept past the pass, returned say, is one
                                // of a local that dies (spec §6.5).
                                Value {
                                    views: vec![Origin::at(Place::local(local))],
                                    ..Value::default()
                                }
                            } else if crate::ties::points(ty) || self.holds_views(ty) {
                                // An element of a static table, a literal array or static
                                // text's words: nothing that dies. Not a temporary container's,
                                // which dies with the loop.
                                let exact = static_subject && element.is_empty();
                                // An element copied out of a container of views, `for w in words`
                                // binding a `&str`: it points where the container's views do, not
                                // into its array (T-0313).
                                let copied = self.copied_from_holders(&element, ty);
                                if !copied.is_empty() {
                                    let views = self.held_views(&copied);
                                    Value { views, ..Value::default() }
                                } else if part(i) == Some(ty) {
                                    let mut views = self.load(&element);
                                    views.retain(|o| !o.lender);
                                    Value { views, ..Value::default() }
                                } else {
                                    Value { views: element.clone(), exact, ..Value::default() }
                                }
                            } else {
                                Value::default()
                            };
                        if crate::ties::points(ty) || self.holds_views(ty) {
                            value = value.lent(&lenders);
                        }
                        if crate::storing::owns(self.table, ty) {
                            value.owned = taken.clone();
                        }
                        (local, value)
                    })
                    .collect::<Vec<_>>();
                // Each ends with the pass, but for one that stands for the temporary: what is in it
                // lasts as long as the loop. One taken by value whose `drop` gives something back
                // is dropped with the pass, wherever it came from (D-0226).
                let stands = |l: &LocalId| {
                    let ty = &self.body.local(*l).ty;
                    let kept =
                        crate::ties::points(ty) || self.holds_views(ty) && !self.gives_back(ty);
                    temporary && kept
                };
                let ended = bindings.iter().copied().flatten().filter(|l| !stands(l)).collect();
                self.bound_in.insert(body, ended);
                // `parallel for &mut e`: every element is written on some other thread, and
                // grown there if it may own memory, so what it is in is lent (spec §22.6,
                // §22.12): on the heap if it is this body's, in `lends` if a parameter's.
                if parallel {
                    self.thread_local_lent(&element, self.body.expr(subject).span);
                    let writes_growing = bindings.iter().flatten().any(|l| {
                        matches!(&self.body.local(*l).ty,
                            Ty::Ref { mutable: true, inner } if may_grow(self.table, inner))
                    });
                    if writes_growing {
                        let at = self.body.expr(subject).span;
                        for o in element.clone() {
                            let target = self.canonical(o).target;
                            self.lend_to_thread(target.local, at);
                            self.lend_place(target.local, leading_fields(&target.steps), at);
                        }
                    }
                    let writes = bindings
                        .iter()
                        .flatten()
                        .any(|l| matches!(&self.body.local(*l).ty, Ty::Ref { mutable: true, .. }));
                    if writes {
                        let at = self.body.expr(subject).span;
                        for o in element.clone() {
                            let local = self.canonical(o).target.local;
                            self.written_on_thread(local, at);
                        }
                    }
                }
                // The parts of a container's element all point into it, and an iterator's
                // into what the iterator views, since `get`'s result is in `self` (§6.7): a
                // tuple's parts are where a single binding would be. Only an element not
                // followed at all is lost, and only where a binding can hold a view: an
                // owned iterator's `i32`s point nowhere.
                let viewing = bindings.iter().flatten().any(|l| {
                    let ty = &self.body.local(*l).ty;
                    crate::ties::points(ty) || self.holds_views(ty)
                });
                if viewing && !followed && element.is_empty() {
                    // Any binding, `&u` as much as `(i, &u)`: what the loop runs over was
                    // not followed, so neither is where its elements point (T-0448).
                    self.unchecked(
                        node.span,
                        "a loop's element, from a value whose views are not followed",
                    );
                }
                if parallel {
                    let first = bindings.iter().flatten().map(|l| l.index()).min();
                    let first_local = first.unwrap_or_else(|| self.next_local());
                    let subject_root = self.place_root(subject);
                    self.passes.push(PassFrame {
                        first_local,
                        handles: Vec::new(),
                        subject_root,
                        subject: self.body.expr(subject).span,
                        reads: Vec::new(),
                    });
                }
                self.loop_body(
                    None,
                    body,
                    label.map(|l| l.id),
                    &fresh,
                    Some((self.body.expr(subject).span, iterator, id)),
                );
                if parallel {
                    let mut frame = self.passes.pop().expect("pushed above");
                    let reads = std::mem::take(&mut frame.reads);
                    self.pass_alias_reads(&bindings, &element, reads, self.body.expr(subject).span);
                    self.pass_handle_reads(
                        &bindings,
                        &element,
                        frame,
                        self.body.expr(subject).span,
                    );
                }
            }
            hir::StmtKind::Defer(stmt) => self.scopes.last_mut().unwrap().push(Exit::Defer(stmt)),
            // Walked one call after another, each call's kills before the next call's
            // arguments: every argument is evaluated before any call starts, but a place one
            // call kills is one it writes, which no other call may reach (spec §22.3), so
            // the order cannot show.
            // A call's result is bound to the local it is written into as a `let` binds one:
            // a view it returns is tied as its signature says, and the `let` after the block
            // takes it from there (T-0267).
            hir::StmtKind::Parallel { calls, results } => {
                let mut reached = Vec::new();
                for (i, call) in calls.into_iter().enumerate() {
                    let saved = self.parallel.replace((call, Vec::new()));
                    let value = self.expr(call);
                    let found = std::mem::replace(&mut self.parallel, saved);
                    reached.push((call, found.map(|(_, f)| f).unwrap_or_default()));
                    if let Some(result) = results.get(i).copied().flatten() {
                        let value = self.passed(call, value);
                        self.bind(result, value);
                        self.scopes.last_mut().unwrap().push(Exit::Drop(result));
                    }
                }
                if self.regions.is_none() && self.homes.is_none() {
                    self.parallel_conflicts(&reached);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
        Value::default()
    }

    pub(super) fn unwind(&mut self, depth: usize) {
        // Capture jumps after exited scopes drop. Taking the work prevents defers
        // from running twice as the enclosing structured blocks return.
        for index in (depth..self.scopes.len()).rev() {
            self.made_left(index + 1);
            let exits = std::mem::take(&mut self.scopes[index]);
            for exit in exits.into_iter().rev() {
                match exit {
                    Exit::Drop(local) => {
                        self.drop_reads(local, self.body.local(local).span);
                        let span = self.body.local(local).span;
                        self.local_dropped(local, span, &mut Value::default());
                        self.kill(Place::local(local), span, KillKind::Drop);
                        self.state.remove(&local);
                    }
                    Exit::Guard(guard) => {
                        let span = self.body.local(guard).span;
                        self.guard_ends(guard, span, &mut Value::default());
                    }
                    Exit::Defer(stmt) => self.deferred(stmt),
                }
            }
            // A jump out of a region's block releases the region too, after its drops and
            // defers: the region is declared first in its block, so it ends last.
            let released = self
                .regions
                .as_ref()
                .and_then(|r| r.active.iter().find(|(_, f)| **f == index).map(|(b, _)| *b));
            if let Some(block) = released {
                // `n.push(x or return 0)`: the receiver held for the call the jump abandons
                // dies with the jump, and is not something that outlives the region. What
                // was held before the block began is still live (T-0138).
                let held = self
                    .regions
                    .as_ref()
                    .and_then(|r| r.active_held.get(&block).copied())
                    .unwrap_or(self.held.len());
                self.region_end(block, index, None, held);
            }
        }
    }
}
