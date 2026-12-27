//! Expressions.

use super::*;

impl Analysis<'_> {
    /// Whether `e` reads a place by value without moving it, which for a copyable type is
    /// a copy (spec §6.3): `counts.insert(word, 1)`, `let y = x`. `move(x)` is not one,
    /// and a move-only place read by value is `DZ0403` before this runs.
    pub(super) fn is_copy(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            hir::ExprKind::Local(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        ) && self.table.copyable(self.body.ty(e))
    }

    /// `value`, as computed by `e`, where it is taken by value: a copy carries none of the
    /// regions of what it copies, since a copy builds in its own placement, the heap unless
    /// it is placed (T-0117 step 3). The check trusts that rule of `List::copy`,
    /// `HashMap::copy` and the member-wise copies as it trusts std's clauses (§6.7). A copy
    /// that is a proposed site carries its own region (T-0140).
    pub(super) fn passed(&mut self, e: ExprId, value: Value) -> Value {
        let mut value = self.only_views_are_lent(e, value);
        // A `&mut` read out of what a parameter holds, `t[0]` or `t.0`: no state says what it was
        // given, so what it refers to is named by where it is kept (T-1306).
        let ty = self.body.ty(e);
        if crate::ties::mutable_input(ty)
            && self.follows_views()
            && value.points_nowhere()
            && !value.exact
            && value.places.iter().any(|o| self.is_param(o.target.local))
        {
            value.views.extend(self.viewed_at(ty, &value));
        }
        if self.regions.is_some() && self.is_copy(e) {
            self.region_site(e, value.without_owned())
        } else if self.homes.is_some() && self.is_copy(e) {
            value.without_owned()
        } else {
            value
        }
    }

    /// Whether argument `arg` of a call to `callee` stays in the call ([`Staying`]).
    pub(super) fn stays_in_call(&self, callee: &Callee, args: &[ExprId], arg: usize) -> bool {
        let (Some(staying), Some(module)) = (self.staying, self.walk_module()) else {
            return false;
        };
        staying.stays(self.table, self.res, self.body, module, callee, args, arg)
    }

    /// Whether what the callee is given for its input `input`, its `self` when `None`, may
    /// leave in the call for somewhere no clause names ([`Staying::leaves`]).
    pub(super) fn leaves_in_call(
        &self,
        callee: &Callee,
        args: &[ExprId],
        input: Option<usize>,
    ) -> bool {
        match (self.staying, self.walk_module()) {
            (Some(staying), Some(module)) => {
                staying.leaves(self.body, self.res, module, callee, args, input)
            }
            _ => false,
        }
    }

    pub(super) fn expr(&mut self, id: ExprId) -> Value {
        let mut value = self.expr_inner(id);
        for (_, seen) in self.seen.iter_mut().filter(|(e, _)| *e == id) {
            *seen = Some(value.clone());
        }
        if self.live {
            self.made_here(id, &mut value);
            if self.homes.as_ref().is_some_and(|h| h.left.is_some())
                && matches!(self.body.expr(id).kind, hir::ExprKind::Call { .. })
                && crate::ties::points(self.body.ty(id))
                && !value.unknown
            {
                let into = value.views.iter().chain(&value.places);
                let into = into.map(|o| self.canonical(o.clone()).target.local).collect();
                self.homes.as_mut().unwrap().returned_into.insert(id, into);
            }
            if !self.shared.is_empty() || !self.passes.is_empty() || self.c_may_write() {
                let w = self.assumed.writes.as_ref();
                let w = w.map(|w| w.expr_of(self.table, self.res, self.body, id));
                let w = w.unwrap_or_default();
                if self.body.is_clone(id) {
                    self.copy_frees_its_source(&w, &value, id);
                }
                self.writes_end(w, self.body.expr(id).span, &mut value);
            }
            if !self.guard_watch.is_empty() {
                let (body, table, res) = (self.body, self.table, self.res);
                self.guards_replaced_by(|w| w.expr_of(table, res, body, id));
            }
            if let Some(tys) = self.drops.as_ref().and_then(|d| d.after.get(&id)).cloned() {
                self.dropped(&tys, self.body.expr(id).span, &mut value);
            }
            if self.live {
                self.read_through(id, &value, self.body.expr(id).span);
            }
        }
        value
    }

    fn expr_inner(&mut self, id: ExprId) -> Value {
        if !self.live {
            return Value::default();
        }
        if self.discarded.take() != Some(id) {
            self.takes_value_of(id);
        }
        let node = self.body.expr(id).clone();
        let mut value = match node.kind {
            hir::ExprKind::Local(local) => {
                let mut value = self.state.get(&local).cloned().unwrap_or_default();
                if !value.given.is_empty() && !self.stays_as_made(local) {
                    value.given.clear();
                }
                self.pass_read(local, &value, node.span);
                if let Some(places) = self.elements.get(&local) {
                    value.places = places.clone();
                } else if matches!(node.ty, Ty::Ref { .. })
                    || self.body.local(local).name == "self"
                {
                    value.places = value.pointed();
                } else {
                    value.places = vec![Origin::at(Place::local(local))];
                }
                // What is only written may hold what ended: this may be what replaces it.
                if !self.replaced.contains(&id) {
                    self.read(&value, node.span);
                }
                value
            }
            hir::ExprKind::Ref { place, mutable, .. } => {
                let value = self.expr(place);
                // Lent as `&mut`, a container may have an element taken out where the walk
                // cannot see it, so what was stored into it is lost (T-0145): unless it is
                // lent to a call whose clauses say all that leaves (D-0097).
                let kept = self.regions.as_ref().is_some_and(|r| r.lend_kept.contains(&id));
                if mutable && !kept {
                    self.lend(place, node.span);
                }
                // A reference to a temporary view struct has no place to point at; it
                // stands for what the temporary views, which is all a result given it may
                // be in (spec §6.7, D-0093).
                let place_ty = self.body.ty(place);
                let pointee_views = crate::ties::points(place_ty) || self.table.placed_as_view(place_ty);
                if pointee_views {
                    self.pointees.insert(id, value.views.clone());
                }
                let held = match self.body.held.iter().any(|(e, _)| *e == id) {
                    true => value.held_views(),
                    false => Vec::new(),
                };
                let lenders = value.lenders();
                // One held in a temporary has a place after all, which nothing names: what is
                // stored through the reference is kept there, and what it views is read from
                // there (T-1136).
                let named = self.follows_views() && self.is_held(id);
                // `&refs[0]`, `&t.0` or `&o.r` of a part that is itself a reference is that
                // reference, since there is none to a reference (§5.2): what it refers to, and not
                // where it is kept (T-1350).
                let itself = matches!(place_ty, Ty::Ref { .. })
                    && self.follows_views()
                    && !value.points_nowhere();
                let views = if itself {
                    value.pointed()
                } else if value.places.is_empty() && self.table.placed_as_view(place_ty) {
                    if named { value.lenders() } else { value.views }
                } else if !mutable
                    && self.table.placed_as_view(place_ty)
                    && !self.element_of_container(place)
                {
                    // `&look`, a view struct or a slice in a local: whoever is given it reaches
                    // what it views, as well as the local itself, so a call killing `xs`
                    // cannot be given `&look` of `Look(&xs)` beside `&mut xs` (§6.7, T-0276).
                    let mut views = value.places;
                    for origin in value.views {
                        if !views.contains(&origin) {
                            views.push(origin);
                        }
                    }
                    views
                } else {
                    value.places
                };
                // A temporary `&` holds, `&make()`, dies as its block ends, as a local
                // declared there would: a view of it kept past that is dangling (T-0767).
                let mut views = views;
                views.extend(self.temporary_holding(id, &held));
                // Any other reference to a value that holds no view is a formatting macro's
                // argument, whose value lasts as long as its statement does and is never kept
                // (spec §6.5, §12.9).
                let exact =
                    views.is_empty() && !value.unknown && (value.exact || self.in_object(place));
                Value { views, unknown: value.unknown, exact, ..Value::default() }.lent(&lenders)
            }
            hir::ExprKind::Deref(inner) => {
                let value = self.expr(inner);
                // `*&x` is `x`, and when `x` is itself a view, what it views is what the
                // result views: `f(&mut xs, &xs[0..1])` gives `f` a slice into `xs@items`
                // (spec §6.7, T-0276).
                let mut views = self.pointees.remove(&inner).unwrap_or_default();
                // A view read out of a list of views points where what the list holds does
                // (T-0313): `parts[0]` of a `List<&str>` into the text, not the list.
                if views.is_empty() {
                    let holders: Vec<LocalId> = value
                        .views
                        .iter()
                        .filter(|o| !o.lender)
                        .map(|o| o.target.local)
                        .filter(|l| self.is_view_holder(*l))
                        .collect();
                    views = self.held_views(&holders);
                    // Or, out of a parameter, where what this body put in it does (T-1352).
                    if self.follows_views() && self.is_view(&node.ty) {
                        for l in holders.iter().filter(|l| self.is_param(**l)) {
                            views.extend(self.contents(*l));
                        }
                    }
                }
                // And out of an array of views, by a reference to one: `for &x in [s.as_str()]`.
                let through = matches!(self.body.expr(inner).kind, hir::ExprKind::Local(l)
                    if self.stands_for_views.contains(&l));
                if through && self.is_view(&node.ty) {
                    views = value.views.clone();
                }
                if views.is_empty() && self.is_view(&node.ty) {
                    let element = |o: &&Origin| {
                        o.target.steps.iter().any(|s| matches!(s, Step::Element(_) | Step::Elements))
                    };
                    for held in value.views.iter().filter(element).filter_map(|o| self.kept_in(o)) {
                        for o in held {
                            if !views.contains(&o) {
                                views.push(o);
                            }
                        }
                    }
                }
                // A view read through a reference to where it is kept, as it is there now.
                let by_reference = matches!(self.body.ty(inner), Ty::Ref { .. });
                if views.is_empty()
                    && by_reference
                    && self.is_view(&node.ty)
                    && self.follows_views()
                {
                    views = self.load(&value.pointed());
                }
                let lenders = value.lenders();
                let places = value.pointed();
                Value { places, views, unknown: value.unknown, ..Value::default() }.lent(&lenders)
            }
            hir::ExprKind::Field { base, index } => self.field(base, index),
            hir::ExprKind::TupleIndex { .. } => {
                let value = self.tuple_part(id);
                self.read(&value, node.span);
                value
            }
            hir::ExprKind::Index { base, index } => {
                let value = self.expr(base);
                let (value, at) = self.held_while(base, value, &[index]);
                let at = at.into_iter().next().unwrap_or_default();
                if !self.live {
                    return Value::default();
                }
                self.sink(index, &at, Refusal::Unfollowed("used as an index"));
                let of_fields = matches!(self.body.expr(index).kind, hir::ExprKind::FieldIndex(_));
                let places = if of_fields {
                    let part = Step::Part(crate::ties::Index::Walked);
                    let whole = self.targets(base, &value);
                    whole.iter().map(|o| self.canonical(o.field(part.clone()))).collect()
                } else {
                    let key = self.index_key(index);
                    self.index_origins_at(base, &value, key, node.span)
                };
                // A view read out of an array points where the array's do, not into it.
                let mut views: Vec<Origin> = Vec::new();
                for held in places.iter().filter_map(|o| self.kept_in(o)).flatten() {
                    if !views.contains(&held) {
                        views.push(held);
                    }
                }
                // Out of a parameter, one this body stored there, or one the caller did (T-1352).
                // A slice or a text is read through what it views, and not through its place, so
                // the caller's is named where this body stored none too (T-1359), and the reference
                // in an optional has no place but the optional's (T-1308).
                if self.follows_views() && self.is_view(&node.ty) {
                    let read_through =
 matches!(node.ty, Ty::Slice { .. } | Ty::Str | Ty::CStr | Ty::Optional(_));
                    for o in places.iter().filter(|o| self.is_param(o.target.local)) {
                        let stored = self.contents(o.target.local);
                        if !stored.is_empty() || read_through && views.is_empty() {
                            views.push(o.clone());
                            views.extend(stored);
                        }
                    }
                }
                // An array made where it is indexed, `[s.as_str(), "c"][0]`, is in no place, and
                // the element points where the array's do all the same.
                let lenders = if of_fields {
                    self.lenders_of_field(base, &value, &node.ty)
                } else {
                    self.lenders_of_elements(base, &value, Some(&node.ty))
                };
                if places.is_empty() && matches!(self.body.ty(base), Ty::Array { .. }) {
                    views = value.held_views();
                }
                // An element that is a reference refers to what the array keeps there, as a view
                // struct's field does: `let x = refs[0]` is no view of `refs` (T-1350).
                let refers = matches!(node.ty, Ty::Ref { .. });
                let mut exact = false;
                if refers && self.follows_views() && !places.is_empty() {
                    views = self.load(&places);
                    exact = views.is_empty() && !value.unknown;
                } else if refers && !self.follows_views()
                    || !views.is_empty() && !self.is_view(&node.ty)
                {
                    views.clear();
                }
                Value { places, views, unknown: value.unknown, exact, ..Value::default() }
                    .lent(&lenders)
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                let value = self.expr(base);
                let ends: Vec<ExprId> = [start, end].into_iter().flatten().collect();
                let (value, _) = self.held_while(base, value, &ends);
                if !self.live {
                    return Value::default();
                }
                let mut views = self.targets(base, &value);
                let first = |e: ExprId| matches!(self.body.expr(e).kind, hir::ExprKind::Int(0));
                let cut = start.is_some_and(|e| !first(e));
                let of_slice =
                    matches!(self.body.ty(base).peeled_refs(), Ty::Slice { .. } | Ty::ConstSlice(_));
                for o in &mut views {
                    o.shifted = cut || of_slice && o.shifted;
                }
                views.extend(self.temporary_holding(id, &value.held_views()));
                let exact = views.is_empty() && !value.unknown && self.in_object(base);
                Value { views, unknown: value.unknown, exact, ..Value::default() }
                    .lent(&value.lenders())
            }
            hir::ExprKind::DataPtr(base) => {
                let value = self.expr(base);
                Value {
                    views: self.targets(base, &value),
                    unknown: value.unknown,
                    ..Value::default()
                }
                .lent(&value.lenders())
            }
            hir::ExprKind::Len(base) => {
                self.expr(base);
                Value::default()
            }
            // A pack's tuple passed on as its elements: what it holds is what they hold
            // (spec §8.7).
            hir::ExprKind::Spread { base: inner, .. } => self.expr(inner),
            // A pattern over a pack: its tuple, then the pattern, whose value is what the
            // expansion holds.
            hir::ExprKind::Expand { over, elem, pattern, .. } => {
                // Each tuple walked: a pattern that takes the element took the tuple, and has
                // nothing in place.
                for (o, el) in over.iter().zip(&elem) {
                    let moved = matches!(self.body.expr(*o).kind, hir::ExprKind::Move(_));
                    let tuple = self.expr(*o);
                    if !moved {
                        self.elements.insert(*el, tuple.places.clone());
                        self.state.insert(*el, tuple);
                    }
                }
                let value = self.expr(pattern);
                for el in &elem {
                    self.elements.remove(el);
                    self.state.remove(el);
                }
                value
            }
            hir::ExprKind::Move(inner) => {
                let mut value = self.expr(inner);
                // What a call of a `parallel` block is given by value: the place it was moved
                // out of, which it writes (spec §22.3).
                if self.parallel.is_some() {
                    let from = match self.body.expr(inner).kind {
                        hir::ExprKind::Local(local) => vec![Origin::at(Place::local(local))],
                        _ => value.places.clone(),
                    };
                    self.moved_from.insert(id, from);
                }
                if let hir::ExprKind::Local(local) = self.body.expr(inner).kind {
                    self.kill(Place::local(local), node.span, KillKind::Move);
                    // Moved out, it is not dropped here: its views went with the value.
                    self.state.remove(&local);
                } else {
                    self.kill_places(&value.places, node.span, KillKind::Move);
                    // A part of a value nothing holds, `make().name`, has no place to end.
                    if value.places.is_empty() && self.body.part_of_temporary(inner).is_none() {
                        self.incomplete(node.span, "a move out of unknown storage");
                    }
                }
                // The moved value's owned storage gets a new home. Views into its
                // source are dead; preserving move-destination provenance is a later
                // placement concern. Moving a reference still copies its provenance.
                value.places.clear();
                value
            }
            hir::ExprKind::Call { callee, args } => {
                let mut value = self.call(&callee, &args, id);
                for site in std::mem::take(&mut self.contents) {
                    if !value.owned.contains(&site) {
                        value.owned.push(site);
                    }
                }
                self.region_site(id, value)
            }
            hir::ExprKind::Block(block) => self.block(block),
            hir::ExprKind::If { cond, then, else_branch } => {
                self.expr(cond);
                if !self.live {
                    return Value::default();
                }
                self.branches(&[Some(then), else_branch])
            }
            hir::ExprKind::IfLet { binding, operand, then, else_branch } => {
                // A C block of its own: what it binds by value ends with it, and so does a guard
                // its operand made (D-0226).
                self.scopes.push(Vec::new());
                let value = self.expr(operand);
                if !self.live {
                    self.scopes.pop();
                    return Value::default();
                }
                // The same conversion as `or`, in every binding form: `&v` and `&mut v` refer
                // to the pointee, and `v` reads through the pointer (spec §5.2, T-0126).
                if crate::ties::or_pointer(self.body.ty(operand))
                    && self.unsafe_depth == 0
                    && !self.vouched(operand)
                    && !self.tied_pointer(&value)
                {
                    let at = self.body.expr(operand).span;
                    self.result.untied_conversions.push((at, at));
                }
                let value = self.kept_reference(operand, value);
                // `if let &v = opt` refers to the payload where it lives (§9); `if let v`
                // copies it out, and `if let &v = ptr` is the pointee, as the value is.
                let bound = match self.body.ty(operand).peeled_refs() {
                    Ty::Optional(inner)
                        if matches!(self.body.local(binding).ty, Ty::Ref { .. })
                            && self.body.local(binding).ty != **inner =>
                    {
                        self.payload_ref(operand, &value)
                    }
                    _ => self.unwrapped(operand, value, node.span),
                };
                let bound = self.passed(operand, bound);
                self.bind(binding, bound);
                self.bound_in.insert(then, vec![binding]);
                let mut value = self.branches(&[Some(then), else_branch]);
                self.leave_scope(node.span, &mut value);
                // A guarded `if let` is a C++ block of its own, so its guard, and the
                // reference it keeps valid, end with it (T-0002).
                self.guard_watch.retain(|w| w.guard != operand);
                value
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                let value = self.expr(subject);
                if !self.live {
                    return Value::default();
                }
                let skips = self.body.switch_may_skip(subject, &arms, default);
                let mut blocks = Vec::new();
                for arm in arms {
                    if let Some(binding) = arm.binding {
                        // `case Circle(&c)` refers to the payload; `case Circle(c)` is a
                        // copy, whose own views `bind` cannot follow yet.
                        let bound = if matches!(self.body.local(binding).ty, Ty::Ref { .. }) {
                            self.payload_ref(subject, &value)
                        } else {
                            Value { unknown: value.unknown, ..Value::default() }
                        };
                        self.bind(binding, bound);
                        self.bound_in.insert(arm.body, vec![binding]);
                    }
                    blocks.push(Some(arm.body));
                }
                if let Some(default) = default {
                    blocks.push(Some(default));
                }
                // No arm has to match: what follows is reached with nothing done (T-0786).
                if skips {
                    blocks.push(None);
                }
                self.branches(&blocks)
            }
            hir::ExprKind::Or { operand, clause } => {
                let value = self.expr(operand);
                if !self.live {
                    return Value::default();
                }
                // Only a tied pointer becomes a reference safely; an untied one is the
                // programmer's word, in `unsafe` (spec §5.2, D-0093 point 11).
                if crate::ties::or_pointer(self.body.ty(operand))
                    && self.unsafe_depth == 0
                    && !self.vouched(operand)
                    && !self.tied_pointer(&value)
                {
                    self.result.untied_conversions.push((self.body.expr(operand).span, node.span));
                }
                let value = self.kept_reference(operand, value);
                let mut value = self.unwrapped(operand, value, node.span);
                let entry = self.state.clone();
                let held_entry = self.held.clone();
                let scope_entry = self.scopes.clone();
                // A failed call's error is built where its result is (T-0617), and `{ e -> … }`
                // binds that memory. `or return` hands the error on with its message copied
                // into the result placement when the call was placed anywhere else, so the
                // call is checked as its value is used.
                let error = matches!(self.body.ty(operand), Ty::Fallible(_));
                let fallback = match clause {
                    hir::OrClause::Value(e) => self.on_its_own(e),
                    hir::OrClause::Block { binding, body } => {
                        if let Some(binding) = binding {
                            let owned = if error { value.owned.clone() } else { Vec::new() };
                            self.bind(binding, Value { owned, ..Value::default() });
                            self.bound_in.insert(body, vec![binding]);
                        }
                        self.block(body)
                    }
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => Value::default(),
                };
                // A value that owns nothing carries none of the error's memory on.
                if let Ty::Fallible(inner) = self.body.ty(operand) {
                    if !crate::placement::keeps_allocator(self.table, self.res, inner) {
                        value.owned.clear();
                    }
                }
                if self.live {
                    merge_value(&mut value, &fallback);
                    merge_state(&mut self.state, &entry);
                    merge_held(&mut self.held, &held_entry);
                } else {
                    self.state = entry;
                    self.held = held_entry;
                    self.scopes = scope_entry;
                    self.live = true;
                }
                value
            }
            hir::ExprKind::Return(value) => {
                let held_start = self.held.len();
                // A local returned as it is moves to the caller there (spec §6.4).
                let given = value.and_then(|v| match self.body.expr(v).kind {
                    hir::ExprKind::Local(l) if !self.body.is_clone(v) => Some(l),
                    _ => None,
                });
                let given = given.filter(|l| {
                    let ty = &self.body.local(*l).ty;
                    !matches!(ty, Ty::Ref { .. }) && !self.table.plain(ty)
                });
                if let Some(returned_id) = value {
                    let returned_ty = self.body.ty(returned_id).clone();
                    let value = self.expr(returned_id);
                    let value = self.only_views_are_lent(returned_id, value);
                    // `return x` moves a local, copyable or not, so a local returned is
                    // never a copy here, but for one returned as `x.clone()` (T-0895).
                    let moved = !self.body.is_clone(returned_id)
                        && matches!(self.body.expr(returned_id).kind, hir::ExprKind::Local(_));
                    let kept = if moved {
                        value.all_owned()
                    } else {
                        self.passed(returned_id, value.clone()).all_owned()
                    };
                    // What is in the result placement is where the caller wants it.
                    let kept: Vec<usize> = match &self.regions {
                        Some(r) => kept.into_iter().filter(|s| !r.results[*s]).collect(),
                        None => kept,
                    };
                    self.refuse(&kept, Refusal::Returned, node.span);
                    if let Some(h) = &mut self.homes {
                        h.returned.extend(kept.iter().map(|s| (*s, node.span)));
                    }
                    // A tuple hands out the views in its parts as well.
                    let returned = value.held_views();
                    // Scope-exit kills are applied below; returning a view of a local
                    // must be diagnosed before that local disappears from the state.
                    for origin in &returned {
                        // What gives the right back dies here, whatever the view points at.
                        if origin.lender {
                            // Gone already, and said of the part of the result that is it.
                            let said = origin.dead.is_some()
                                && self.reported.iter().any(|s| {
                                    node.span.start <= s.start && s.end <= node.span.end
                                });
                            if !said
                                && self.dies_here(&origin.target)
                                && self.reported.insert(node.span)
                            {
                                let place = origin.target.clone();
                                self.result.invalid_uses.push(InvalidUse {
                                    span: node.span,
                                    tie: origin.tie.clone(),
                                    next_pass: false,
                                    by_drop: false,
                                    unsaid: None,
                                    guard: true,
                                    killed: BodyKill { place, span: node.span, kind: KillKind::Drop },
                                });
                            }
                            continue;
                        }
                        // A static outlives every call; a view of one is checked against
                        // the result's `in` below, as any other (spec §6.7).
                        if crate::ties::static_of(origin.target.local).is_some() {
                            continue;
                        }
                        let local = self.body.local(origin.target.local);
                        let caller_owned = self.body.params.contains(&origin.target.local)
                            && (local.name == "self"
                                || crate::ties::given_views(&local.ty, self.table));
                        if !caller_owned {
                            let killed = BodyKill {
                                place: Place::local(origin.target.local),
                                span: node.span,
                                kind: KillKind::Drop,
                            };
                            if self.reported.insert(node.span) {
                                self.result.invalid_uses.push(InvalidUse {
                                    span: node.span,
                                    tie: origin.tie.clone(),
                                    next_pass: false,
                                    by_drop: false,
                                    unsaid: None,
                                    guard: false,
                                    killed,
                                });
                            }
                        }
                    }
                    if !self.reported.contains(&node.span) {
                        match &self.expected_return {
                            ReturnTie::Explicit(_) | ReturnTie::Elided(_) => {
                                let expected = self.expected_return.places();
                                let exact = |i: usize| self.expected_exact.get(i) == Some(&true);
                                // A result in a view struct whole is in what it views, so
                                // its own storage is not covered by it (D-0093).
                                let covered = |p: &Place| {
                                    expected.iter().enumerate().any(|(i, e)| {
                                        !exact(i)
                                            && e.contains(p)
                                            && !(e.steps.is_empty()
                                                && self.own_storage(p, &returned_ty))
                                    })
                                };
                                // A place held to its own bytes covers a view inside them,
                                // and not one in what it owns behind a pointer, nor in a
                                // part of it whose bytes change under a kill of that part (a
                                // payload, a short string's text), nor one that may be
                                // anywhere under somewhere (T-0460).
                                let own = |e: &Place, p: &Place| {
                                    e.contains(p) && !p.past(e).contains(&Step::Storage)
                                };
                                // A view anywhere under a place fits only when that place is
                                // the one named and owns nothing, so anywhere in it is in its
                                // own bytes: a short string's text, `in s.name@text`.
                                let fits = |o: &Origin| {
                                    expected.iter().enumerate().any(|(i, e)| {
                                        if !exact(i) {
                                            return false;
                                        }
                                        if o.anywhere() {
                                            return o.target.covers(e)
                                                && e.covers(&o.target)
                                                && self.expected_plain.get(i) == Some(&true);
                                        }
                                        // Or what holds it: a view inside an element dies with
                                        // the storage the element is in too, which is above.
                                        let tied = own(e, &o.tie)
                                            || (own(e, &o.target)
                                                && o.tie.local == e.local
                                                && o.tie.steps.last() == Some(&Step::Storage)
                                                && !e.covers(&o.tie));
                                        tied && o.payload.as_ref().is_none_or(|p| p.whole.covers(e))
                                    })
                                };
                                // Spelt as the ties that name them, as the signature's
                                // `in` is: `self.m_books[*]` is `self[*]` (§6.7).
                                let views: Vec<Origin> =
                                    value.pointed().into_iter().map(|o| self.canonical(o)).collect();
                                // Each view held to its own bytes must fit them itself: the
                                // element a short string's text is in does not excuse the text.
                                // But an element itself, read through a call, is at once at the
                                // element and tied to the array it is in: it is in the array's
                                // own bytes when that tie fits. A part of it, its text, is not.
                                let element = |o: &Origin| {
                                    o.tie == o.target
                                        && matches!(
                                            o.target.steps.last(),
                                            Some(Step::Element(_) | Step::Elements)
                                        )
                                        && views.iter().any(|other| {
                                            other.target == o.target
                                                && other.tie.steps.last() == Some(&Step::Storage)
                                                && fits(other)
                                        })
                                };
                                if let Some(origin) = views.iter().find(|o| {
                                    !fits(o)
                                        && !element(o)
                                        && !views.iter().any(|other| {
                                            other.target == o.target
                                                && (covered(&other.tie) || covered(&other.target))
                                        })
                                }) {
                                    self.result.invalid_returns.push(InvalidReturn {
                                        span: node.span,
                                        expected: expected.to_vec(),
                                        expected_anywhere: self.expected_anywhere.clone(),
                                        actual: origin.tie.clone(),
                                        anywhere: origin.anywhere(),
                                    });
                                    self.reported.insert(node.span);
                                }
                                for o in &views {
                                    if !self.result.returned.contains(&o.tie) {
                                        self.result.returned.push(o.tie.clone());
                                    }
                                    if o.broad && !self.result.returned_anywhere.contains(&o.tie) {
                                        self.result.returned_anywhere.push(o.tie.clone());
                                    }
                                    if let Some(called) = o.unsaid.map(|i| &self.unsaid[i as usize])
                                    {
                                        if !self.result.returned_unsaid.contains(called) {
                                            self.result.returned_unsaid.push(called.clone());
                                        }
                                    }
                                }
                                if value.unknown {
                                    // A pointer whose tie is unknown, returned under one,
                                    // would make it look tied to the caller: an untied one
                                    // laundered into a safe `or` (T-0114).
                                    let untied = crate::ties::or_pointer(&returned_ty)
                                        && self.unsafe_depth == 0
                                        && !self.vouched(returned_id);
                                    if untied {
                                        let at = self.body.expr(returned_id).span;
                                        self.result.untied_returns.push((node.span, at));
                                    }
                                    // `return unsafe { … }` vouches for what it returns, and an
                                    // untied one is refused already (DZ0419): one error a place.
                                    let vouched = self.vouched(returned_id) || untied;
                                    self.unsafe_depth += u32::from(vouched);
                                    self.unchecked(
                                        node.span,
                                        "the returned view's provenance is unknown",
                                    );
                                    self.unsafe_depth -= u32::from(vouched);
                                }
                            }
                            ReturnTie::Unknown if returned.iter().any(|o| !o.lender) => self.unchecked(
                                node.span,
                                if self.several_homes {
                                    SEVERAL_HOMES
                                } else {
                                    "the returned view has no unambiguous declared tie"
                                },
                            ),
                            _ => {}
                        }
                    }
                    // A result returned by value moves out before the locals drop; only
                    // its views must survive the drops and defers that follow.
                    self.held.push(value.held());
                }
                let outer = std::mem::replace(&mut self.returning, given.map(|l| (l, node.span)));
                self.unwind(0);
                self.returning = outer;
                for value in self.held.split_off(held_start) {
                    self.read(&value, node.span);
                }
                self.live = false;
                Value::default()
            }
            hir::ExprKind::Break(label) | hir::ExprKind::Continue(label) => {
                let target = label
                    .and_then(|label| self.loops.iter().rposition(|l| l.label == Some(label)))
                    .or_else(|| self.loops.len().checked_sub(1));
                if let Some(target) = target {
                    let depth = self.loops[target].scope_depth;
                    self.unwind(depth);
                    let state = self.state.clone();
                    if matches!(node.kind, hir::ExprKind::Break(_)) {
                        self.loops[target].breaks.push((state, self.held.clone()));
                    } else {
                        self.loops[target].continues.push((state, self.held.clone()));
                    }
                }
                self.live = false;
                Value::default()
            }
            hir::ExprKind::Guarded { guard, init: init_expr, value } => {
                if let Some(rc) = self.rc_guard_writes.get(&id).cloned() {
                    self.pass_writes_handle(rc, self.body.expr(id).span, false);
                }
                let boxed = self.box_receiver(init_expr);
                self.seen.extend(boxed.map(|recv| (recv, None)));
                // A guard on an `Rc` is watched for the rest of its block: if nothing there
                // kills the handle's place, the handle's own count is enough (T-0002).
                self.guards_seen.insert(id);
                match self.rc_handle(init_expr) {
                    Some(places) => self.watch_guard(id, init_expr, places),
                    None => {
                        self.guards_kept.insert(id);
                    }
                }
                let init = self.expr(init_expr);
                let boxed = boxed.and_then(|_| self.seen.pop());
                let handle = boxed.and_then(|(recv, value)| self.box_handle(recv, &value?));
                if self.drops.is_some() {
                    self.guards_open.push((guard, self.scopes.len(), self.written.len()));
                }
                self.sink(init_expr, &init, Refusal::Unfollowed("held by a guard"));
                self.bind(guard, init.without_owned());
                // A guard of the program's own with a `drop`: what it lends ends with its block.
                if self.gives_back(&self.body.local(guard).ty) {
                    self.scopes.last_mut().unwrap().push(Exit::Drop(guard));
                }
                let mut target = self.expr(value);
                let lenders = target.lenders();
                if let Some(views) = handle {
                    // A `Box`'s value is in the box (D-0094 point 3): writing, emptying or
                    // moving the box ends it, as assigning a `String` ends its text.
                    target.views = views;
                    target.unknown = false;
                    target = target.lent(&lenders);
                } else if let Some(root) = self.shared_root(guard) {
                    // Any two `Rc<T>`s may share one value, so every one's is one place: the
                    // value, `@value`, kept by its allocation, as a `Box`'s is (D-0094 point
                    // 3). Taken as the guard's `ptr()`, a call's result with no `in`, it was
                    // anywhere in the guard, so a kill of one field, `n.name.push_str(…)`,
                    // ended every view into the value (T-0395).
                    // Where the handle's birthplaces are known, each one's value is an element
                    // of its own under the root, apart from every other's (T-0543).
                    let value_steps: Vec<Step> = match self.births() {
                        Some(b) => {
                            let born = b.local(self.body, guard);
                            self.shared_births.entry(root).or_default().union(&born);
                            born.iter().map(birth_step).collect()
                        }
                        None => vec![Step::Elements],
                    };
                    // A path from the guard is a path into its value: under each birthplace's
                    // element where they are known, under the root where they are not.
                    let births_known = self.births().is_some();
                    let mut views = Vec::new();
                    for origin in std::mem::take(&mut target.views) {
                        if origin.lender {
                            views.push(origin);
                            continue;
                        }
                        if origin.target.local == guard && origin.anywhere() {
                            let at = Place::local(root);
                            for step in &value_steps {
                                let mut o = origin.clone();
                                o.tie = at.followed_by(&[Step::Storage]);
                                o.target = at.followed_by(&[Step::Storage, step.clone()]);
                                o.broad = false;
                                views.push(o);
                            }
                            continue;
                        }
                        if births_known
                            && (origin.target.local == guard || origin.tie.local == guard)
                        {
                            let under = |p: &Place, step: &Step| {
                                if p.local != guard {
                                    return p.clone();
                                }
                                let at = Place::local(root).followed_by(&[Step::Storage, step.clone()]);
                                at.followed_by(&p.steps)
                            };
                            for step in &value_steps {
                                let mut o = origin.clone();
                                o.target = under(&origin.target, step);
                                o.tie = under(&origin.tie, step);
                                views.push(o);
                            }
                            continue;
                        }
                        let mut o = origin;
                        if o.target.local == guard {
                            o.target.local = root;
                        }
                        if o.tie.local == guard {
                            o.tie.local = root;
                        }
                        views.push(o);
                    }
                    target.views = views;
                    // The guard is a strong `Rc` of its own, and the last one maybe when its
                    // block ends: so does what was got through it (spec §14.5, T-1323).
                    let lent = Origin { lender: true, ..Origin::at(Place::local(guard)) };
                    target = target.lent(&[lent]);
                    let ends = Exit::Guard(guard);
                    self.scopes.last_mut().unwrap().push(ends);
                }
                target
            }
            hir::ExprKind::Formatted { args, params, body } => {
                for (arg, param) in args.into_iter().zip(params) {
                    let value = self.expr(arg);
                    // The macro's body is a C++ lambda its arguments are passed to by value.
                    self.sink(arg, &value, Refusal::Passed(id));
                    self.bind(param, value.without_owned());
                }
                self.block(body)
            }
            hir::ExprKind::Unary { operand, .. } => {
                let value = self.expr(operand);
                self.sink(operand, &value, Refusal::Unfollowed("used by an operator"));
                Value::default()
            }
            hir::ExprKind::Cast { operand, explicit } => {
                let mut value = self.expr(operand);
                // A trait object refers to what the reference it is made of does, and to the copy
                // where it is of one (spec §7.6, T-1377).
                if dz_check::storage::is_object(self.res, &node.ty)
                    && matches!(self.body.ty(operand), Ty::Ref { .. })
                {
                    let views = value.views.clone();
                    value.views.extend(self.temporary_holding(id, &views));
                    return value;
                }
                // The checker dropping `mut`, or a `str` read as its bytes, is the same
                // memory. A pointer made by a cast is unchecked, as §6.7 says: written
                // `as`, it is `unsafe`, and it is how a body keeps the old allocation
                // while it moves the elements out of it.
                let same = pointee(&node.ty).is_some_and(|to| {
                    pointee(self.body.ty(operand)).is_some_and(|from| from == to)
                });
                let made = explicit && matches!(node.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
                // A number made from what a reference refers to is a copy of it, no view:
                // `xs[i] as usize`, where `xs[i]` is `index`'s `&T` (§11.2).
                if matches!(node.ty, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char) {
                    return Value::default();
                }
                if crate::ties::points(&node.ty) && (!same || made) {
                    Value { unknown: true, ..Value::default() }
                } else {
                    value
                }
            }
            hir::ExprKind::Binary { op, lhs, rhs } => {
                let left = self.expr(lhs);
                // What is compared is read and dropped, and goes nowhere.
                let compared = self.homes.is_some() && node.ty == Ty::Bool;
                if !compared { self.sink(lhs, &left, Refusal::Unfollowed("used by an operator")); }
                if !self.live {
                    return Value::default();
                }
                if matches!(op, hir::BinaryOp::And | hir::BinaryOp::Or) {
                    let entry = self.state.clone();
                    let held_entry = self.held.clone();
                    let scope_entry = self.scopes.clone();
                    let right = self.on_its_own(rhs);
                    if !compared { self.sink(rhs, &right, Refusal::Unfollowed("used by an operator")); }
                    if self.live {
                        merge_state(&mut self.state, &entry);
                        merge_held(&mut self.held, &held_entry);
                    } else {
                        self.state = entry;
                        self.held = held_entry;
                        self.scopes = scope_entry;
                        self.live = true;
                    }
                } else {
                    let right = self.expr(rhs);
                    if !compared { self.sink(rhs, &right, Refusal::Unfollowed("used by an operator")); }
                }
                Value::default()
            }
            hir::ExprKind::Range { start, end, .. } => {
                for e in [start, end].into_iter().flatten() {
                    let value = self.expr(e);
                    self.sink(e, &value, Refusal::Unfollowed("used by an operator"));
                }
                Value::default()
            }
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                // The struct holds what is moved into it, region and all, and the views in
                // it: `Pair{ a: &b, b: &c }` is in `b` and `c`. Each is held from when it is
                // written, not from where it is declared (spec §7.2, T-1303).
                let parts: Vec<ExprId> = fields.into_iter().flatten().collect();
                let turn = self.body.in_turn(id, parts.len());
                let parts = self.parts_in_turn(turn.into_iter().map(|k| parts[k]).collect());
                if !self.live {
                    return Value::default();
                }
                // A literal whose omitted fields' defaults allocate is a site of its own,
                // as a call is: the defaults are built in its placement (T-0398).
                let given = self.given_to_fields(id, &parts);
                let mut value = self.aggregate(&node.ty, parts, node.span);
                value.given = given;
                self.region_site(id, value)
            }
            hir::ExprKind::Tuple(parts) => {
                // Each part is held while the next is evaluated, as a call's arguments
                // are, so a kill in a later part ends a view in an earlier one.
                let held_start = self.held.len();
                let mut exact = true;
                for e in parts {
                    let value = self.expr(e);
                    let value = self.passed(e, value);
                    self.kept_way(e, &value);
                    exact &= self.followed(e, &value) && value.held_views().is_empty();
                    self.held.push(value.held());
                }
                let parts = self.held.split_off(held_start);
                if !self.live {
                    return Value::default();
                }
                Value { parts, exact, ..Value::default() }
            }
            // A closure is in every view its captures are, taken as one (spec §7.8).
            hir::ExprKind::Closure { env, index } => {
                let mut values = Vec::new();
                for e in env {
                    let value = self.expr(e);
                    values.push((e, value));
                }
                if self.asks_threads() {
                    let parent = Box::new(self.body.owner.clone());
                    let target = Target::Body(BodyOwner::Closure { parent, index });
                    for (i, (_, v)) in values.iter().enumerate() {
                        self.given(&target, At::Capture(i), &v.held_views(), node.span);
                    }
                }
                let captured = values.iter().map(|(e, v)| (*e, v.clone().without_lenders()));
                let captured = captured.collect();
                self.closure_envs.insert(id, captured);
                let captures: Vec<ExprId> = values.iter().map(|(e, _)| *e).collect();
                let mut value = self.aggregate(&node.ty, values, node.span);
                value.views.extend(self.captures_of(id, &captures));
                value
            }
            hir::ExprKind::ArrayLit(parts) => {
                // An array is in every view its elements hold, taken as one: a kill of what
                // any element views ends the whole array.
                let values = self.parts_in_turn(parts);
                if !self.live {
                    return Value::default();
                }
                self.aggregate(&node.ty, values, node.span)
            }
            // A constant array computed where it is used is a temporary there, and what a
            // slice of it views (T-0769). Any other constant is a value no view is in.
            hir::ExprKind::Const(_) | hir::ExprKind::AssocConst { .. } => match self.temporary(id) {
                Some(at) => Value { places: vec![at], ..Value::default() },
                None => Value {
                    exact: matches!(node.kind, hir::ExprKind::Const(_))
                        || matches!(node.ty, Ty::Slice { mutable: false, .. } | Ty::ConstSlice(_))
                        || self.in_object(id),
                    ..Value::default()
                },
            },
            hir::ExprKind::Int(_)
            | hir::ExprKind::Float(_)
            | hir::ExprKind::Bool(_)
            | hir::ExprKind::Char(_)
            | hir::ExprKind::Str(_)
            | hir::ExprKind::Null
            | hir::ExprKind::NoneOpt
            // `typeof<T>()`: an index into the compiler's static table (spec §13.1).
            | hir::ExprKind::Reflect { .. }
            // `#for`'s condition, its field as an index, and the field's name, which is a
            // literal (spec §13.6).
            | hir::ExprKind::Fields { .. }
            | hir::ExprKind::FieldIndex(_)
            | hir::ExprKind::FieldName(_) => Value { exact: true, ..Value::default() },
            // A function or method named as a value captures nothing, so it views nothing:
            // `xs.filter(standing)`'s result is in `xs` alone (spec §7.8, T-0448).
            hir::ExprKind::FnItem { .. } | hir::ExprKind::MethodItem { .. } => {
                self.guards_handed(&guards::handed_by_item(&node.kind, self.table), node.span);
                Value { exact: true, ..Value::default() }
            }
            hir::ExprKind::Builtin { name, args } | hir::ExprKind::Intrinsic { name, args } => {
                // `error(…)` fails with the `Error` the checker built: its value is that
                // error's, which the `return` it is in hands to the caller (T-0617).
                if let ("error", [value_expr]) = (name.as_str(), args.as_slice()) {
                    let value = self.expr(*value_expr);
                    return self.passed(*value_expr, value);
                }
                // In the homes walk, `construct(dst, value)` stores `value`'s memory under
                // `dst`, as an assignment does, and `move_out(src)`'s value is in what `src`
                // is under: how `std`'s containers keep and hand back an element (D-0097).
                if self.homes.is_some() {
                    match (name.as_str(), args.as_slice()) {
                        ("construct", [dst, value_expr]) => {
                            let value = self.expr(*value_expr);
                            let owned = self.passed(*value_expr, value).all_owned();
                            self.expr(*dst);
                            self.homes_give(&owned, *dst, &[], None, node.span);
                            return Value::default();
                        }
                        ("move_out", [src]) => {
                            let place = self.expr(*src);
                            self.kill_places(&place.places, node.span, KillKind::Drop);
                            let owned = self.homes_under(*src);
                            return Value { owned, ..Value::default() };
                        }
                        _ => {}
                    }
                }
                let mut first = Value::default();
                let dst = args.first().copied();
                for (i, arg) in args.into_iter().enumerate() {
                    let value = self.expr(arg);
                    // `construct(dst, …)`, `destroy(dst)` and `move_out(dst)` act on `dst`
                    // in place; anything else given to a builtin may be kept by it.
                    let in_place =
                        i == 0 && matches!(name.as_str(), "construct" | "destroy" | "move_out");
                    if !in_place {
                        self.sink(arg, &value, Refusal::Passed(id));
                    }
                    if i == 0 && name == "move_out" && self.move_element_out(&value.places, node.span) {
                    } else if let ("destroy", 0, Some(at)) =
                        (name.as_str(), i, crate::referred_to(self.body, arg))
                    {
                        self.emptied(at, &value.places, node.span);
                    } else if i == 0 && matches!(name.as_str(), "destroy" | "move_out") {
                        self.kill_places(&value.places, node.span, KillKind::Drop);
                        if value.places.is_empty() {
                            self.incomplete(node.span, "destruction through unknown storage");
                        }
                    }
                    if i == 0 {
                        first = value;
                    }
                }
                if let ("construct", Some(dst)) = (name.as_str(), dst) {
                    self.put_element_back(dst, &first.places);
                }
                // `str::from_utf8(bytes)` is the bytes, as text: it views what they view.
                if name == "str_from_utf8" {
                    return Value {
                        views: first.held_views(),
                        unknown: first.unknown,
                        ..Value::default()
                    };
                }
                // A type's description is static storage the compiler writes, for the whole
                // run (spec §13.1): nothing a body does ends it.
                if name == "dz_type_row" {
                    return Value { exact: true, ..Value::default() };
                }
                Value { unknown: crate::ties::points(&node.ty), ..Value::default() }
            }
            // A static is one place for the whole program, which a clause may name, so a
            // reference into it is checked like one into a parameter (§6.7, D-0094 point 7).
            // What a static holds that points elsewhere is not followed: it was stored with
            // nothing to say where.
            hir::ExprKind::Static(sym) => Value {
                places: vec![Origin::at(Place::local(crate::ties::static_local(sym)))],
                unknown: crate::ties::points(&node.ty) || crate::ties::contains_views(&node.ty, self.table),
                ..Value::default()
            },
            // `let x: T` is built in its own placement, as a literal at its defaults is (T-0566), and
            // holds no view: a `view T` is not placed.
            hir::ExprKind::Defaults => self.region_site(id, Value::default()),
            hir::ExprKind::DefaultArg(_) => {
                Value { unknown: crate::ties::points(&node.ty), ..Value::default() }
            }
            _ => Value::default(),
        };
        if matches!(node.ty, Ty::Never) {
            self.live = false;
        }
        if self.arrays_viewed.contains(&id) {
            for at in std::mem::take(&mut value.places) {
                if !value.views.contains(&at) {
                    value.views.push(at);
                }
            }
        }
        // A place expression of reference type denotes the pointee as well.
        if matches!(node.ty, Ty::Ref { .. }) && value.places.is_empty() {
            value.places = value.pointed();
        }
        // A tuple whose parts were not followed (a parameter's, a field's) holds views
        // from anywhere, which a merge with one whose parts are known must not lose. One a
        // call returned is in the call's tie as a whole, and its views say so.
        let tuple = match &node.ty {
            Ty::Optional(inner) => matches!(**inner, Ty::Tuple(_)),
            ty => matches!(ty, Ty::Tuple(_)),
        };
        if tuple
            && value.parts.is_empty()
            && value.points_nowhere()
            && !value.exact
            && self.holds_views(&node.ty)
        {
            value.unknown = true;
        }
        // Exact means nothing a view of the value reaches can die: so never a value that owns
        // memory, a `String` say, which holds no view and frees its text when dropped.
        // A view struct with a `drop` needs one and owns nothing it views.
        if value.exact
            && self.table.needs_drop(node.ty.peeled_refs())
            && !crate::ties::points(&node.ty)
            && !self.table.placed_as_view(node.ty.peeled_refs())
        {
            value.exact = false;
        }
        value
    }
}
