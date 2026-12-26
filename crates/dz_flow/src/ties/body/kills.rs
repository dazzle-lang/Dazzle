//! What a kill ends, and reading what has ended (spec §6.7).

use super::*;

impl Analysis<'_> {
    /// A give-up in safe code: outside `unsafe`, and not at a call to C or C++, which §1.1
    /// leaves to the code that vouches for it. Safe code the walk cannot follow is refused,
    /// since it may read freed memory (spec §6.7, T-0275).
    fn refusable(&mut self, span: Span, reason: &'static str) {
        if self.unsafe_depth == 0 && !self.foreign {
            let item = Incomplete { span, reason };
            if !self.result.unfollowed.contains(&item) {
                self.result.unfollowed.push(item);
            }
        }
    }

    pub(super) fn unchecked(&mut self, span: Span, reason: &'static str) {
        self.guards_meet(None, KillKind::Call);
        self.refusable(span, reason);
        let item = Incomplete { span, reason };
        if !self.result.unchecked.contains(&item) {
            self.result.unchecked.push(item);
        }
    }

    pub(super) fn incomplete(&mut self, span: Span, reason: &'static str) {
        self.guards_meet(None, KillKind::Call);
        self.refusable(span, reason);
        let item = Incomplete { span, reason };
        if !self.result.incomplete.contains(&item) {
            self.result.incomplete.push(item);
        }
    }

    pub(super) fn read(&mut self, value: &Value, span: Span) {
        if self.reported.contains(&span) {
            return;
        }
        let dead = |lender: bool| {
            value.origins().into_iter().find(|o| o.dead.is_some() && o.lender == lender)
        };
        if let Some(origin) = dead(false).or_else(|| dead(true)) {
            // `observe(&c.r)` reads `c` first; the argument around it is the same mistake.
            let killed = origin.dead.as_ref().unwrap();
            // Nor is a second use of what one kill ended: `t` read twice after the push that
            // freed its text is one mistake, reported at its first use, as Rust reports a
            // borrow once; a loop's element and the loop's next pass are one too (T-0396). A
            // drop that reads it is reported apart: there the mistake does something.
            if self.result.invalid_uses.iter().any(|u| {
                &u.killed == killed
                    && (u.span.start >= span.start && u.span.end <= span.end
                        || u.tie == origin.tie && !u.by_drop && !self.dropping)
            }) {
                return;
            }
            self.result.invalid_uses.push(InvalidUse {
                span,
                tie: origin.tie.clone(),
                next_pass: false,
                by_drop: false,
                unsaid: origin.unsaid.map(|i| self.unsaid[i as usize].clone()),
                guard: origin.lender,
                killed: origin.dead.clone().unwrap(),
            });
            self.reported.insert(span);
        }
    }

    /// `local` is dropped at `span`. When its type has a `drop` and holds views, the drop
    /// may read them, so they are used here although no line shows it: Rust's drop check
    /// (spec §6.7, T-0127). A type with no `drop` of its own, such as an iterator, loses
    /// nothing.
    pub(super) fn drop_reads(&mut self, local: LocalId, span: Span) {
        let ty = &self.body.local(local).ty;
        if !self.table.needs_drop(ty) || !crate::ties::contains_views(ty, self.table) {
            return;
        }
        // A list of views frees only its array: it reads what it holds only through their
        // own drops, and a `&str` has none (T-0313, Rust's `may_dangle`).
        if !drop_reads_views(self.table, ty) {
            return;
        }
        let Some(value) = self.state.get(&local).cloned() else { return };
        let before = self.result.invalid_uses.len();
        self.dropping = true;
        self.read(&value, span);
        self.dropping = false;
        for u in &mut self.result.invalid_uses[before..] {
            u.by_drop = true;
        }
    }

    /// Whether killing `place` can free or move memory, or change a variant: an allocation
    /// behind a tie, or a value that owns one. Killing an `i32` field changes nothing a
    /// view can lose (D-0094 point 1). A place whose type cannot be followed counts as one.
    pub(super) fn owns_memory(&self, place: &Place) -> bool {
        let mut ty = crate::ties::root_ty(self.body, self.table, place.local);
        for step in &place.steps {
            match step {
                // What a tie names is what views point into, whatever type it is kept as: a
                // `String`'s `@text` is two words, which may say where the text is.
                Step::Field(name) if crate::ties::is_tied(self.table, &ty, name) => return true,
                // `field_of` looks through references and pointers to the struct.
                Step::Field(name) => match crate::ties::part_of(self.table, &ty, name) {
                    Some(t) => ty = t,
                    None => return true,
                },
                Step::Elements | Step::Element(_) | Step::Storage | Step::Part(_) => return true,
            }
        }
        match ty.peeled_refs() {
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => true,
            t => moves_memory(t, self.table),
        }
    }

    pub(super) fn kill(&mut self, place: Place, span: Span, kind: KillKind) {
        self.kill_spelt(place, 0, None, span, kind);
    }

    /// [`Self::kill`], ending as well what `also` reaches: the same place spelt as this
    /// frame's ties name it (T-0207). The kill is recorded, and reported, as `place`. What is
    /// killed is `layers` payloads into it ([`Origin::ended_within`]).
    pub(super) fn kill_spelt(
        &mut self,
        place: Place,
        layers: u32,
        also: Option<&Place>,
        span: Span,
        kind: KillKind,
    ) {
        if kind == KillKind::Call {
            for viewed in self.viewed_through(&place, false, 0) {
                self.kill_spelt(viewed, 0, None, span, kind);
            }
        }
        if let Some((local, at)) = self.returning {
            // The caller's copy holds the same memory: this would free it, or leave it with two
            // owners. Its drop is left out, being the caller's.
            let given = (local, at, span);
            // Through a reference to it as well: `defer r.push_str(…)`, `r` a `&mut` of it.
            let reached = [Some(&place), also].into_iter().flatten().any(|p| {
                p.local == local || self.canonical(Origin::at(p.clone())).target.local == local
            });
            if reached
                && kind != KillKind::Drop
                && self.owns_memory(&place)
                && !self.result.given_away.contains(&given)
            {
                self.result.given_away.push(given);
            }
        }
        self.guards_meet(Some(&place), kind);
        if let Some(also) = also {
            self.guards_meet(Some(also), kind);
        }
        let killed = BodyKill { place, span, kind };
        let reach = killed.kind.reach();
        // A method of the object leaves it where it is, and so what is in it.
        let replaced = matches!(kind, KillKind::Assign | KillKind::Call) && !self.foreign;
        let objects = replaced && !self.table.foreign_objects.is_empty();
        let (body, table) = (self.body, self.table);
        let statics = self.statics_a_parameter_may_be(&killed.place);
        // What is written through a reference is owned by what it refers to, which cannot own
        // itself: where the reference may be anywhere under a value, and the kill is of that
        // value whole, it ends every other view there and not it (spec §6.7, T-1229). Nor the loop
        // that it is the name of (T-1148).
        let owners = self.owners_of_the_killed();
        let itself = |local: Option<&LocalId>| {
            reach == Reach::Owned && local.is_some_and(|l| owners.contains(l))
        };
        let held = self.held.iter_mut().map(|v| (None, v));
        for (local, value) in self.state.iter_mut().map(|(l, v)| (Some(l), v)).chain(held) {
            if itself(local) {
                continue;
            }
            for origin in value.origins_mut() {
                let ended = origin.ended_within(&killed.place, layers, reach)
                    || also.is_some_and(|p| origin.ended_within(p, layers, reach))
                    || statics.iter().any(|s| origin.ended_by(s, reach))
                    || objects
                        && !origin.lender
                        && std::iter::once(&killed.place)
                            .chain(also)
                            .any(|p| in_an_object(body, table, p, &origin.target));
                if origin.dead.is_none() && ended {
                    origin.dead = Some(killed.clone());
                }
            }
        }
        // A static changed inside `unsafe` is vouched for there, as before statics could be
        // named (D-0046): it ends this body's references but is no kill a clause must name.
        let vouched = self.unsafe_depth > 0 && crate::ties::static_of(killed.place.local).is_some();
        if !vouched && !self.result.kills.contains(&killed) {
            self.result.kills.push(killed);
        }
    }

    /// The local `&mut` that `e`, a place written or lent, is reached through: `q` of `q`,
    /// `q.names`, `q[0]`. None where what it refers to may hold a view, which may be of the
    /// memory the write frees, and none past a pointer, which may lead back to what owns it.
    pub(super) fn written_through(&self, e: ExprId) -> Option<LocalId> {
        let mut at = e;
        loop {
            at = match &self.body.expr(at).kind {
                hir::ExprKind::Local(l) => {
                    let Ty::Ref { mutable: true, inner } = &self.body.local(*l).ty else {
                        return None;
                    };
                    let views = crate::ties::points(inner)
                        || matches!(**inner, Ty::OwnPtr { .. })
                        || crate::ties::contains_views(inner, self.table)
                        || self.holds_views(inner);
                    return (!views).then_some(*l);
                }
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Ref { place: base, .. }
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Move(base) => {
                    let ty = self.body.ty(*base).peeled_refs();
                    if matches!(ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                        return None;
                    }
                    *base
                }
                hir::ExprKind::Call { callee: Callee::Method { recv, owner, .. }, .. }
                    if self.table.prelude_trait_named("IndexMut") == Some(*owner) =>
                {
                    *recv
                }
                _ => return None,
            };
        }
    }

    /// The pointer kept at each of `places` was freed at `span`: a reference to the place, or to a
    /// value it is in, would read it (T-1145). No clause says it, since the place itself stays,
    /// and [`mod@crate::freed`] has it given another pointer.
    ///
    /// `root` is the name the pointer was read under, `p` of `p.o`: [`mod@crate::freed`] follows
    /// that one, part by part. Nor does the array of the elements go, so a loop over it goes on.
    pub(super) fn freed_at(&mut self, places: &[Origin], root: Option<LocalId>, span: Span) {
        let named = self.body.locals.len();
        for place in places {
            let place = self.canonical(place.clone()).target;
            let killed = BodyKill { place: place.clone(), span, kind: KillKind::Free };
            for (local, value) in &mut self.state {
                // The parameter the place is under stands for what it refers to, not for a
                // reference made here.
                if *local == place.local || Some(*local) == root || local.index() >= named {
                    continue;
                }
                for origin in value.origins_mut() {
                    let holds = origin.target.local == place.local
                        && place.steps.starts_with(&origin.target.steps);
                    let ended = holds || origin.ended_within(&place, 0, Reach::All);
                    if origin.dead.is_none() && ended {
                        origin.dead = Some(killed.clone());
                    }
                }
            }
        }
    }

    /// Whether a call of `callee`, which may move a container's elements, leaves each at the
    /// index it had. Said here of the methods of `std` that only add or take away at the end: no
    /// clause tells `push` from `swap`, which both kill `self@items` (T-1138).
    pub(super) fn keeps_order(&self, callee: &Signature) -> bool {
        let list = self.res.lookup(self.res.prelude, "List");
        let deque = self.res.lookup(self.res.prelude, "Deque");
        let Some(owner) = callee.owner else { return false };
        match callee.name.as_str() {
            "push" | "extend" | "append" | "resize" | "shrink_to_fit" => list == Some(owner),
            "push_back" => deque == Some(owner),
            "reserve" => list == Some(owner) || deque == Some(owner),
            _ => false,
        }
    }

    /// The elements in the storage at `moved` may have changed places: a view of one keeps
    /// pointing at the memory it did, which is at any index from here on.
    pub(super) fn forget_order(&mut self, moved: &Place) {
        for viewed in self.viewed_through(moved, false, 0) {
            if viewed != *moved {
                self.forget_order(&viewed);
            }
        }
        for value in self.state.values_mut().chain(&mut self.held) {
            for origin in value.origins_mut() {
                origin.target.forget_order(moved);
                origin.tie.forget_order(moved);
                if let Some(inside) = &mut origin.payload {
                    inside.whole.forget_order(moved);
                }
            }
        }
    }

    /// The statics this body views that a kill through a `&mut` parameter may reach. A
    /// caller keeps its arguments apart from each other (D-0094 point 1), but not from a
    /// static the body reads by name, which no signature lists: `grow_and_read(&mut
    /// SCORES.list)` hands the body `SCORES.list` as `xs`, and its push through `xs` frees
    /// what its `&SCORES.list[0]` points into (T-0469). So a kill through such a parameter
    /// ends what this body views in any static that may hold a value of the parameter's
    /// type, as a kill of the static whole with the same reach would: a superset of
    /// wherever in it the parameter may point.
    fn statics_a_parameter_may_be(&self, place: &Place) -> Vec<Place> {
        let local = place.local;
        if local.index() >= self.body.locals.len() || !self.body.params.contains(&local) {
            return Vec::new();
        }
        let ty = &self.body.local(local).ty;
        if !crate::ties::mutable_input(ty) || !self.owns_memory(place) {
            return Vec::new();
        }
        let Some(target) = pointee(ty) else { return Vec::new() };
        let mut viewed: Vec<SymbolId> = Vec::new();
        for value in self.state.values().chain(&self.held) {
            for origin in value.places.iter().chain(&value.views) {
                if let Some(sym) = static_of(origin.tie.local) {
                    if !viewed.contains(&sym) {
                        viewed.push(sym);
                    }
                }
            }
        }
        viewed
            .into_iter()
            .filter(|sym| may_hold(self.table, &crate::ties::static_ty(self.table, *sym), target))
            .map(|sym| Place::local(crate::ties::static_local(sym)))
            .collect()
    }

    pub(super) fn kill_places(&mut self, places: &[Origin], span: Span, kind: KillKind) {
        for place in places {
            self.kill(place.target.clone(), span, kind);
            if place.tie != place.target && place.tie.local == place.target.local {
                // Replacing a slot ends its inline references as well as what the
                // old element owned. Reallocating the array alone still ends only
                // the address tie; the two effects must not be conflated.
                self.kill(place.tie.clone(), span, kind);
            }
        }
    }
}

/// Whether `viewed` is a part of a C++ object that a write of `written` replaces. An object is kept
/// where C++ made it, so the new one is somewhere else and its plain fields with it, while a
/// reference to the object whole finds the new one (T-1147).
fn in_an_object(body: &Body, table: &TypeTable, written: &Place, viewed: &Place) -> bool {
    if !written.covers(viewed) {
        return false;
    }
    let mut ty = crate::ties::root_ty(body, table, viewed.local);
    for (i, step) in viewed.steps.iter().enumerate() {
        let object = match ty.peeled() {
            Ty::Named { sym, .. } => table.struct_sig(*sym).is_some_and(|s| s.cpp_owned),
            _ => false,
        };
        if object && i >= written.steps.len() {
            return true;
        }
        let next = match (step, ty.peeled()) {
            (Step::Field(name), _) => crate::ties::part_of(table, &ty, name),
            // Where a container keeps its elements, whose type the step into one says.
            (Step::Storage, _) => continue,
            (_, Ty::Array { elem, .. } | Ty::Slice { elem, .. }) => Some((**elem).clone()),
            (_, Ty::Optional(inner)) => Some((**inner).clone()),
            (_, Ty::Named { args, .. }) => args.last().cloned(),
            _ => None,
        };
        match next {
            Some(t) => ty = t,
            None => return false,
        }
    }
    false
}
