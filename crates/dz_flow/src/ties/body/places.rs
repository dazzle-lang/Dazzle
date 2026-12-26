//! What a place refers to: temporaries, fields, a tuple's parts.

use super::*;

impl Analysis<'_> {
    /// Where the temporary `e` takes a view of is ([`hir::Body::held`]), which dies as the
    /// block of the statement it is in ends.
    pub(super) fn temporary(&mut self, e: ExprId) -> Option<Origin> {
        let (_, local) = *self.body.held.iter().find(|(at, _)| *at == e)?;
        if let Some(scope) = self.scopes.get_mut(self.held_scope) {
            if !scope.contains(&Exit::Drop(local)) {
                scope.push(Exit::Drop(local));
            }
        }
        Some(Origin::at(Place::local(local)))
    }

    /// Where the closure `e` keeps its `captures`, when one is a view: the closure is in what that
    /// views, which may outlive the local captured, and never outlives the local either (spec
    /// §7.8, T-1214). So it ends with the innermost block one is declared in, and with the
    /// function when each is a parameter.
    pub(super) fn captures_of(&mut self, e: ExprId, captures: &[ExprId]) -> Option<Origin> {
        let (_, local) = *self.body.held.iter().find(|(at, _)| *at == e)?;
        let innermost = self.scopes.len().checked_sub(1)?;
        let mut scope = 0;
        for &capture in captures {
            let hir::ExprKind::Ref { place, .. } = self.body.expr(capture).kind else { continue };
            let hir::ExprKind::Local(l) = self.body.expr(place).kind else { continue };
            let ends = |s: &Vec<Exit>| s.contains(&Exit::Drop(l));
            scope = scope.max(match self.scopes.iter().rposition(ends) {
                Some(at) => at,
                None if self.body.params.contains(&l) || self.body.local(l).name == "self" => 0,
                // Bound by a loop over a temporary, and another on each pass.
                None => innermost,
            });
        }
        if !self.scopes[scope].contains(&Exit::Drop(local)) {
            self.scopes[scope].push(Exit::Drop(local));
        }
        Some(Origin::at(Place::local(local)))
    }

    /// The same of a temporary that holds `held`, `&[s.as_str()]` or a slice of it: what is read
    /// out of it points there.
    pub(super) fn temporary_holding(&mut self, e: ExprId, held: &[Origin]) -> Option<Origin> {
        let at = self.temporary(e)?;
        if !held.is_empty() {
            let value = Value { views: held.to_vec(), ..Value::default() };
            self.state.insert(at.target.local, value);
        }
        Some(at)
    }

    /// Whether `e` takes a view of a temporary that has a local of its own ([`hir::Body::held`]).
    pub(super) fn is_held(&self, e: ExprId) -> bool {
        self.body.held.iter().any(|(at, _)| *at == e)
    }

    /// `value`, of the expression `e`, given a place of its own when it is a temporary used where
    /// it is made ([`hir::Body::made`]): a view of it is in that place, and dies with it.
    pub(super) fn made_here(&mut self, e: ExprId, value: &mut Value) {
        let Some(&(_, local)) = self.body.made.iter().find(|(at, _)| *at == e) else { return };
        // A loop's condition makes another on every pass, where the last one was.
        self.kill(Place::local(local), self.body.expr(e).span, KillKind::Drop);
        if !value.unknown {
            self.state.insert(local, value.clone().held());
        }
        value.places = vec![Origin::at(Place::local(local))];
        // Taken as a slice, `str::from_utf8([65, 66])`, it is viewed.
        if self.arrays_viewed.contains(&e) {
            value.views.append(&mut value.places);
        }
        if self.own_block || self.table.needs_drop(&self.body.local(local).ty) {
            self.made.push((local, self.scopes.len()));
        } else if let Some(scope) = self.scopes.get_mut(self.held_scope) {
            // Nothing drops it, so only its storage ends, with its block.
            if !scope.contains(&Exit::Drop(local)) {
                scope.push(Exit::Drop(local));
            }
        }
    }

    /// The value of `e`, which runs only sometimes, `b` in `a or b` and `a && b`, or once a
    /// pass, or is a block's value: it is C statements of its own, and the temporaries it makes
    /// end with them, before the rest of the statement reads the value. A view of one is dead
    /// there, and said so there: what reads it next may be an operator, which names no place.
    pub(super) fn on_its_own(&mut self, e: ExprId) -> Value {
        let outer = (self.made.len(), std::mem::replace(&mut self.own_block, true));
        let mut value = self.expr(e);
        let span = self.body.expr(e).span;
        self.made_end(outer.0, span, &mut value);
        // A part copied out, `{ make().ready }`, is where the temporary was, and no view of it.
        let ty = self.body.ty(e);
        let viewing = crate::ties::points(ty) || crate::ties::contains_views(ty, self.table);
        value = self.only_views_are_lent(e, value);
        if self.live && viewing {
            self.read(&Value { views: value.views.clone(), ..Value::default() }, span);
        }
        // Copied or moved out before they end, as a block's value is of its locals: what it was
        // read from is not where it lives (T-0960). A number read out of a value in a region is
        // not in the region either.
        value.places.retain(|o| o.dead.is_none());
        if self.table.plain(ty) && !viewing {
            value.owned.clear();
        }
        self.own_block = outer.1;
        value
    }

    /// The temporaries of the statement that ends at `span`, those after the first `before`, are
    /// dropped, the last made first, with the views into them, those `value` hands on included.
    /// One with a `drop` reads what it views there, as a local does (T-1322).
    pub(super) fn made_end(&mut self, before: usize, span: Span, value: &mut Value) {
        for (local, _) in self.made.split_off(before).into_iter().rev() {
            if self.live {
                self.drop_reads(local, self.body.local(local).span);
            }
            let at = Place::local(local);
            self.kill(at.clone(), span, KillKind::Drop);
            self.state.remove(&local);
            for origin in value.origins_mut() {
                if origin.dead.is_none() && origin.ended_by(&at, Reach::All) {
                    origin.dead = Some(BodyKill { place: at.clone(), span, kind: KillKind::Drop });
                }
            }
        }
    }

    /// A jump leaves the statements that made these in a scope `depth` deep, and drops them there.
    pub(super) fn made_left(&mut self, depth: usize) {
        for (local, at) in self.made.clone().into_iter().rev() {
            if at == depth {
                self.drop_reads(local, self.body.local(local).span);
            }
        }
    }

    /// Whether `place` is a constant object or a part of one, which is there for the whole
    /// program and views nothing that is not (`storage::constant_object`), so a view of it is
    /// exactly one of nothing that dies.
    pub(super) fn in_object(&self, place: ExprId) -> bool {
        let mut at = place;
        while let hir::ExprKind::Field { base, .. }
        | hir::ExprKind::TupleIndex { base, .. }
        | hir::ExprKind::Index { base, .. } = self.body.expr(at).kind
        {
            at = base;
        }
        let array = matches!(self.body.ty(at), Ty::Array { .. });
        let object = match &self.body.expr(at).kind {
            hir::ExprKind::Const(_) => array,
            hir::ExprKind::AssocConst { name, .. } => array || dz_check::lift::is_lifted_name(name),
            _ => false,
        };
        object && !self.body.held.iter().any(|(e, _)| *e == at)
    }

    /// What `base`, indexed or cut by `then`, is once those have run, and what each of them is. It
    /// is worked out before them (spec §7.2), so one that frees the memory it is in leaves nothing
    /// to index: `v[add(&mut l)]`, `v` a slice of `l`.
    pub(super) fn held_while(
        &mut self,
        base: ExprId,
        value: Value,
        then: &[ExprId],
    ) -> (Value, Vec<Value>) {
        let start = self.held.len();
        self.held.push(value);
        let values = then.iter().map(|e| self.expr(*e)).collect();
        let value = self.held.drain(start..).next().unwrap_or_default();
        if self.live {
            let span = self.body.expr(base).span;
            self.read(&value, span);
            self.read_through(base, &value, span);
        }
        (value, values)
    }

    pub(super) fn targets(&self, expression: ExprId, value: &Value) -> Vec<Origin> {
        // An `own` pointer is not a view in a signature, but what it denotes is still
        // the memory behind it, never the field holding it.
        let ty = self.body.ty(expression);
        if crate::ties::points(ty) || matches!(ty, Ty::OwnPtr { .. }) {
            self.viewed_at(ty, value)
        } else {
            value.places.clone()
        }
    }

    pub(super) fn field(&mut self, base: ExprId, index: usize) -> Value {
        let value = self.expr(base);
        // A payload's fields are read like a struct's (`case Circle(&c)`, then `c.r`).
        let field = match self.body.ty(base).peeled() {
            Ty::Named { sym, args } => self
                .table
                .struct_sig(*sym)
                .and_then(|s| s.fields.get(index))
                .map(|f| (*sym, args, f)),
            Ty::Variant(sym, variant, args) => match self.table.get(*sym) {
                Some(ItemSig::Union { variants, .. }) => variants
                    .get(*variant)
                    .and_then(|v| v.fields.get(index))
                    .map(|f| (*sym, args, f)),
                _ => None,
            },
            _ => None,
        };
        let Some((sym, args, field)) = field else {
            // `Error` and `SourceLocation` hold numbers and static text: a location is
            // static storage, and every message is, since `e.message = …` takes nothing
            // else (spec §9.2). Nothing a body does ends a view of one.
            if matches!(self.body.ty(base).peeled_refs(), Ty::Builtin(_)) {
                return Value { owned: value.owned, ..Value::default() };
            }
            self.unchecked(self.body.expr(base).span, "field storage is not known");
            self.lost(&value.owned, "a field the check cannot follow", self.body.expr(base).span);
            return Value::default();
        };
        let sym = &sym;
        let field_ty = self.table.field_types(*sym, args, std::slice::from_ref(field)).remove(0);
        // A member the tag of a C type says is there is a payload: the tag may change (D-0237).
        let member = self.table.tag_vouches_for(*sym, &field.name);
        let lenders = self.lenders_of_field(base, &value, &field_ty);
        let places = self
            .targets(base, &value)
            .iter()
            .map(|o| {
                let o = if member { o.payload() } else { o.clone() };
                o.field(Step::Field(crate::ties::canonical_field(self.table, *sym, &field.name)))
            })
            .collect::<Vec<_>>();
        let mut views = Vec::new();
        let mut unknown = false;
        let in_view = self.table.placed_as_view(self.body.ty(base).peeled_refs());
        // `(&str)?`: a view or nothing, which a view struct holds as it holds a view.
        let maybe = matches!(&field_ty, Ty::Optional(i) if crate::ties::points(i));
        if crate::ties::points(&field_ty)
            || matches!(field_ty, Ty::OwnPtr { .. })
            || maybe && in_view
        {
            if field.tie.is_some() && matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                // A view struct's own is what its views point into, as a reference it keeps is:
                // `l.raw` after `Lent(&mut d into @list)` is `d` (T-1137).
                let of_view = in_view && matches!(field_ty, Ty::Ptr { .. });
                let targets = self.targets(base, &value);
                let held = targets.iter().map(|o| self.kept_in(o).filter(|_| of_view));
                let held: Vec<_> = held.collect();
                views = places
                    .iter()
                    .zip(held)
                    .flat_map(|(o, held)| held.unwrap_or_else(|| vec![storage_of(o)]))
                    .collect();
            } else if in_view && !matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                // A view field of a view struct points where the struct's views do (D-0093).
                // A local's are in its state; a parameter's or `self`'s are the field itself,
                // which the struct's tie names: `m_slice` is `self@items` where it declares
                // `tie @items = m_slice`, so `&m_slice[i]` is in `self@items`.
                let targets = self.targets(base, &value);
                for (o, field_place) in targets.iter().zip(&places) {
                    let bound = || {
                        let own =
                            o.target.steps.is_empty() && Some(o.target.local) == self.self_local();
                        self.bound.get(&field.name).filter(|_| own).cloned()
                    };
                    let kept = self.kept_in(o).map(|held| self.of_field(o, &field.name, held));
                    let mut held = kept.or_else(bound).unwrap_or_else(|| vec![field_place.clone()]);
                    // And what this body stored in it since.
                    held.extend(self.contents(o.target.local));
                    for h in held {
                        if !views.contains(&h) {
                            views.push(h);
                        }
                    }
                }
                unknown = views.is_empty();
            } else {
                unknown = true;
            }
        }
        // A struct made where its field is read, `V{ xs: [s.as_str()] }.xs`, is in no place, and
        // the field points where the struct's views do all the same.
        let raw = matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. });
        if places.is_empty() && views.is_empty() && !raw && self.holds_views(&field_ty) {
            views = value.held_views();
            unknown = value.unknown || value.points_nowhere();
        }
        let places = places.into_iter().map(|o| self.canonical(o)).collect();
        let views = views.into_iter().map(|o| self.canonical(o)).collect();
        // A field of a value in a region is in it too: moving one out takes region memory.
        // A field of a value that holds no view holds none either: a reference or slice
        // field of a type's description, say. Not a raw pointer field, which stays untied
        // (spec §6.7, T-0114) wherever it was read from.
        if value.exact && unknown && !matches!(field_ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            unknown = false;
        }
        let exact = value.exact && !unknown;
        Value {
            places,
            views,
            unknown,
            parts: Vec::new(),
            vouched: false,
            owned: value.owned,
            exact,
            given: Vec::new(),
        }
        .lent(&lenders)
    }

    /// The views held at `base`, whose value is `value`, where each place it may be is in a
    /// local that keeps views ([`Self::kept_in`]) or is known to hold none. `None` where one
    /// is not.
    fn kept_at(&self, base: ExprId, value: &Value) -> Option<Value> {
        let places = self.targets(base, value);
        let mut views: Vec<Origin> = Vec::new();
        for origin in &places {
            let Some(kept) = self.kept_in(origin) else {
                let held = self.state.get(&origin.target.local)?;
                if held.exact && !held.unknown {
                    continue;
                }
                return None;
            };
            for held in kept {
                if !views.contains(&held) {
                    views.push(held);
                }
            }
        }
        let exact = views.is_empty();
        (!places.is_empty()).then(|| Value { views, exact, ..Value::default() })
    }

    /// The local tuple `t.0.1` is a part of, and the indices down to it.
    pub(super) fn tuple_path(&self, id: ExprId) -> Option<(LocalId, Vec<usize>)> {
        match self.body.expr(id).kind {
            hir::ExprKind::TupleIndex { base, index } => {
                let (local, mut path) = self.tuple_path(base)?;
                path.push(index);
                Some((local, path))
            }
            hir::ExprKind::Local(local) if matches!(self.body.ty(id), Ty::Tuple(_)) => {
                Some((local, Vec::new()))
            }
            _ => None,
        }
    }

    /// `t.0`: the views that part holds, apart from the other parts', and its place in
    /// `t`. The tuple is not read as a whole, so `t.1` is fine after a kill that ended
    /// the view in `t.0`; reading the part is left to the caller, which knows the span.
    /// `local`, holding `value`, read at `span` inside every `parallel for` it is from
    /// outside of: each `Rc` type it reaches, and what it reaches, for the checks at the end
    /// of the loop ([`Self::pass_handle_reads`], [`Self::pass_alias_reads`]). Every read of a
    /// local comes here, the `Local` arm's and a tuple part's, which reads its tuple directly.
    pub(super) fn pass_read(&mut self, local: LocalId, value: &Value, span: Span) {
        if self.passes.iter().any(|frame| local.index() < frame.first_local) {
            self.thread_local_lent(&value.views, span);
        }
        for frame in &mut self.passes {
            if local.index() >= frame.first_local {
                continue;
            }
            let ty = &self.body.local(local).ty;
            for rc in self.table.handles_reached(ty) {
                frame.handles.push((rc, span));
            }
            if frame.subject_root != Some(local) && static_of(local).is_none() {
                let mut reach = vec![Origin::at(Place::local(local))];
                reach.extend(value.pointed());
                frame.reads.push((local, reach, span));
            }
        }
    }

    pub(super) fn tuple_part(&mut self, id: ExprId) -> Value {
        let hir::ExprKind::TupleIndex { base, index } = self.body.expr(id).kind else {
            return self.expr(id);
        };
        let by_value = matches!(self.body.ty(base), Ty::Tuple(_));
        let value = match self.body.expr(base).kind {
            hir::ExprKind::Local(local) if by_value => {
                let mut value = self.state.get(&local).cloned().unwrap_or_default();
                self.pass_read(local, &value, self.body.expr(base).span);
                value.places = vec![Origin::at(Place::local(local))];
                value
            }
            hir::ExprKind::TupleIndex { .. } => self.tuple_part(base),
            _ => self.expr(base),
        };
        let ty = self.body.ty(id).clone();
        // A plain `T` part is never a view (D-0093); nor is static text.
        let carries = crate::ties::points(&ty) || self.holds_views(&ty);
        let mut part = if by_value && (!value.parts.is_empty() || !carries) {
            value.part(index)
        } else if by_value && !value.unknown && !value.points_nowhere() {
            // A tuple a call returned is in the call's tie as a whole (§6.7).
            Value { views: value.views.clone(), ..Value::default() }
        } else if by_value && value.exact && !value.unknown {
            // A tuple that holds no view has parts that hold none.
            Value { exact: true, ..Value::default() }
        } else if let Some(kept) = carries.then(|| self.kept_at(base, &value)).flatten() {
            // One in a view struct, an array or a list this body holds: its views are kept
            // with that local's, whole.
            kept
        } else {
            // One that is only written, `t.0 = v`, is not read for what it held (T-1324): but a
            // `&mut` there is, to find what it refers to.
            let through =
                matches!(ty, Ty::Ref { mutable: true, .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
            if carries && (through || !self.written_only.contains(&id)) {
                self.unchecked(
                    self.body.expr(id).span,
                    "tuple field provenance is not modeled yet",
                );
            }
            Value { unknown: carries, ..Value::default() }
        };
        // A part is a place under the tuple wherever the tuple is, a field, an element or
        // behind a reference, as a field is under its struct (T-0942). No clause can write
        // `t.0`, so there a kill in one is a kill of the tuple whole ([`crate::ties::ties`]).
        part.places = self
            .targets(base, &value)
            .iter()
            .map(|o| o.field(Step::Field(index.to_string())))
            .collect();
        // A region the tuple is in as a whole may be any part's.
        for site in &value.owned {
            if !part.owned.contains(site) {
                part.owned.push(*site);
            }
        }
        // The tuple itself may be a part of something a guard lent.
        let whole: Vec<Origin> = value.views.iter().filter(|o| o.lender).cloned().collect();
        part.lent(&whole)
    }
}

/// Where what a tied pointer at `o` owns is.
fn storage_of(o: &Origin) -> Origin {
    if o.anywhere() {
        return o.clone();
    }
    // What a pointer owns is not inline in a payload: dropping the payload ends it as owned memory
    // instead.
    let place = o.target.followed_by(&[Step::Storage]);
    Origin { dead: o.dead.clone(), ..Origin::at(place) }
}
