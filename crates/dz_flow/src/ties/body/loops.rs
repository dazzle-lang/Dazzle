//! Branches, and a loop's passes.

use super::*;

/// The passes after which a path that still grows is taken as anywhere under where it began, and
/// the places a value may name after which it is so from the second pass on ([`widen`]).
const WIDENED_AFTER: usize = 4;
const WIDENED_OVER: usize = 12;

/// What a `for` runs over, and what it takes each pass's names from.
pub(super) struct Walk {
    /// The subject's, where a pass that goes on over memory the body killed is reported.
    pub span: Span,
    pub stmt: StmtId,
    /// Where the elements are, which each pass reads.
    pub iterator: Value,
    /// The subject itself, where a pass reads a view kept in what it refers to: the closure of a
    /// `filter` reads the slice it captured by reference (T-1304).
    pub over: Value,
    pub names: Vec<Option<LocalId>>,
    pub element: Vec<Origin>,
    /// Whether the elements are those of an array or slice of views, a reference among them.
    pub of_refs: bool,
    /// What each name is taken from, where the loop walks an array or a slice.
    pub parts: Vec<Option<Ty>>,
    /// The array was made for the loop, so `element` is what its elements refer to.
    pub in_no_place: bool,
    /// The loop drops what it runs over, which no place holds.
    pub temporary: bool,
    pub static_subject: bool,
    pub lenders: Vec<Origin>,
    /// The regions, or the homes, of what an element is taken out of.
    pub taken: Vec<usize>,
    /// [`Analysis::walks_one_thing`], of what it runs over.
    pub one_thing: bool,
    /// [`Analysis::walked_within`].
    pub within: Option<LocalId>,
}

/// A name of a loop as a pass begins.
struct Named {
    local: LocalId,
    value: Value,
    /// The views its element holds that the pass reads to take it: the one it copies, or the one
    /// it copies through, `for a, n in [(&x, 1)]`, whose `a` is a copy of `x`.
    read: Option<Value>,
}

impl Analysis<'_> {
    /// Whether what a loop over a value of type `ty` walks is one thing, whose items are its own: a slice or a
    /// reference, or an iterator with one field that refers to anything, `HashMapValuesMut`'s `&mut` to its
    /// map. What an item owns is then neither that thing nor anything it is in, so what is freed through
    /// the item leaves the walk as it was (spec §6.7, T-1148). Two such fields may refer to a list and to
    /// a list in it, and one that holds a `&mut` may give what that refers to.
    pub(super) fn walks_one_thing(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Ref { inner: of, .. } | Ty::Slice { elem: of, .. } | Ty::Array { elem: of, .. } => {
                self.lends_nothing(of)
            }
            Ty::Named { sym, args } if self.table.is_view_struct(*sym) => {
                let Some(s) = self.table.struct_sig(*sym) else { return false };
                let mut fields = self.table.field_types(*sym, args, &s.fields);
                fields.retain(|f| self.refers(f));
                matches!(fields.as_slice(), [one] if one != ty && self.walks_one_thing(one))
            }
            _ => false,
        }
    }

    /// Whether a value of type `t` is a reference or a pointer, or holds one that is no business of its own.
    fn refers(&self, t: &Ty) -> bool {
        crate::ties::points(t)
            || matches!(t, Ty::OwnPtr { .. })
            || crate::ties::contains_views(t, self.table)
            || self.holds_views(t)
    }

    /// Whether nothing can be freed through what a value of type `t` holds and does not own. A container
    /// of `&str`s and `String`s is asked for each: a `String` owns what it points to.
    fn lends_nothing(&self, t: &Ty) -> bool {
        match t {
            _ if !self.refers(t) => true,
            Ty::Named { sym, args } if self.table.view_by_args(*sym, args) => {
                args.iter().all(|a| self.lends_nothing(a))
            }
            _ => !views::lends_mutably(self.table, t, &mut Vec::new()),
        }
    }

    /// The local `&mut` that what the loop over `subject` walks is in: `g` of `g`, `g.cells` and
    /// `g.values_mut()`. Of a method, only of the library's own, which gives what is in its receiver.
    pub(super) fn walked_within(&self, subject: ExprId) -> Option<LocalId> {
        match &self.body.expr(subject).kind {
            hir::ExprKind::Call { callee: Callee::Method { recv, owner, .. }, args } => {
                let known = args.is_empty() && self.res.symbol(*owner).module == self.res.prelude;
                self.written_through(*recv).filter(|_| known)
            }
            _ => self.written_through(subject),
        }
    }

    /// What a kill of what `self.through` own cannot end, wherever under a value each may be: the references
    /// themselves, and the walks they are items of, with the name each such walk is within in its turn.
    pub(super) fn owners_of_the_killed(&self) -> Vec<LocalId> {
        let mut out: Vec<LocalId> = self.through.iter().map(|(_, l)| *l).collect();
        let mut i = 0;
        while let Some(&name) = out.get(i) {
            i += 1;
            for (frame, l) in self.loops.iter().enumerate().filter(|(_, l)| l.owned.contains(&name))
            {
                let walk = LocalId((self.body.locals.len() + frame) as u32);
                for more in std::iter::once(walk).chain(l.within) {
                    if !out.contains(&more) {
                        out.push(more);
                    }
                }
            }
        }
        out
    }

    /// Each name of `walk` as a pass begins. Asked again at each pass: the body may have killed
    /// what an element refers to, or put another view in its place.
    fn names_of_pass(&self, walk: &Walk, kept: &Value) -> Vec<Named> {
        let element = match kept.parts.get(2) {
            Some(here) if walk.in_no_place && walk.of_refs => &here.views,
            _ => &walk.element,
        };
        let names = walk.names.iter().copied().enumerate().filter_map(|(i, l)| Some((i, l?)));
        let through = |part: &Ty, ty: &Ty| matches!(part, Ty::Ref { inner, .. } if **inner == *ty);
        names
            .map(|(i, local)| {
                // A view struct or a `view T` element is in the same memory as a
                // reference to one would be (D-0093).
                let ty = &self.body.local(local).ty;
                let views = crate::ties::points(ty) || self.holds_views(ty);
                // The views the element holds that the name copies, or copies through, where the
                // container or the array keeps a view.
                let kept_by = |is_copy: &dyn Fn(&Ty) -> bool| {
                    let holders = self.copied_from_holders(element, i, walk.names.len(), is_copy);
                    if !holders.is_empty() {
                        return Some(self.held_views(&holders));
                    }
                    let part = walk.parts.get(i)?.as_ref()?;
                    if !walk.of_refs || !is_copy(part) {
                        return None;
                    }
                    let mut views = match walk.in_no_place {
                        true => element.clone(),
                        false => self.load(element),
                    };
                    views.retain(|o| !o.lender);
                    Some(views)
                };
                let (mut copied, mut copied_through) = (None, None);
                if self.follows_views() && !walk.temporary {
                    copied = kept_by(&|part| part == ty);
                    if copied.is_none() {
                        copied_through = kept_by(&|part| through(part, ty));
                    }
                }
                let mut value = if !views {
                    Value::default()
                } else if walk.temporary {
                    // Into the temporary, which nothing else names: the binding stands
                    // for it, so a view of it kept past the pass, returned say, is one
                    // of a local that dies (spec §6.5).
                    Value { views: vec![Origin::at(Place::local(local))], ..Value::default() }
                } else if let Some(copied) = &copied {
                    // An element copied out of a container of views, `for w in words`
                    // binding a `&str`: it points where the container's views do, not
                    // into its array (T-0313).
                    Value { views: copied.clone(), ..Value::default() }
                } else if let Some(from) = &copied_through {
                    Value { views: self.load(from), ..Value::default() }
                } else {
                    // An element of a static table, a literal array or static
                    // text's words: nothing that dies. Not a temporary container's,
                    // which dies with the loop.
                    let exact = walk.static_subject && element.is_empty();
                    Value { views: element.clone(), exact, ..Value::default() }
                };
                if views {
                    value = value.lent(&walk.lenders);
                }
                if crate::storing::owns(self.table, ty) {
                    value.owned = walk.taken.clone();
                }
                let read = copied.or(copied_through);
                let read = read.map(|views| Value { views, ..Value::default() });
                Named { local, value, read }
            })
            .collect()
    }

    /// Whether an iterator of type `ty` may read, to find the next element, a view kept in what
    /// it refers to. One of `std`'s does by a closure it was given: `values_mut` over a map of
    /// slices moves on without reading one, so a body may put another in place of each.
    pub(super) fn steps_over_views(&self, ty: &Ty) -> bool {
        match ty.peeled_refs() {
            Ty::Fn { view, .. } => *view,
            Ty::Named { sym, args } if self.res.symbol(*sym).module == self.res.prelude => {
                args.iter().any(|a| self.steps_over_views(a))
                    || self.table.struct_sig(*sym).is_some_and(|s| {
                        s.fields.iter().any(|f| matches!(f.ty, Ty::Fn { view: true, .. }))
                    })
            }
            ty @ Ty::Named { .. } => self.leads_to_views(ty, false),
            _ => false,
        }
    }

    /// What a `for` reads as a pass begins: where its elements are, the views they hold where a
    /// name copies one, and what its iterator reads to find the next.
    /// A dead one is said here, at the loop, and not again where the body uses the name.
    fn pass_reads(&mut self, walk: &Walk, kept: &Value, names: &mut [Named]) {
        let found = self.result.invalid_uses.len();
        self.read(kept.parts.first().unwrap_or(kept), walk.span);
        if self.follows_views() {
            for name in names {
                let Some(read) = &name.read else { continue };
                self.read(read, walk.span);
                name.value.origins_mut().into_iter().for_each(|o| o.dead = None);
            }
            if let Some(over) = kept.parts.get(1) {
                let mut from = over.held_views();
                from.extend(over.places.iter().cloned());
                let led = self.led_to(&from);
                self.read(&Value { views: led, ..Value::default() }, walk.span);
            }
        }
        for u in &mut self.result.invalid_uses[found..] {
            u.next_pass = true;
        }
    }

    pub(super) fn branches(&mut self, blocks: &[Option<BlockId>]) -> Value {
        let entry = self.state.clone();
        let held_entry = self.held.clone();
        let scope_entry = self.scopes.clone();
        let mut scopes = scope_entry.clone();
        let mut joined = None;
        let mut held_joined: Option<Vec<Value>> = None;
        let mut value = Value::default();
        for block in blocks {
            self.state = entry.clone();
            self.held = held_entry.clone();
            self.scopes = scope_entry.clone();
            self.live = true;
            let branch = block.map(|b| self.block(b)).unwrap_or_default();
            if self.live {
                self.hoisted(&scope_entry, &mut scopes);
                merge_value(&mut value, &branch);
                if let Some(joined) = &mut joined {
                    merge_state(joined, &self.state);
                } else {
                    joined = Some(self.state.clone());
                }
                if let Some(held) = &mut held_joined {
                    merge_held(held, &self.held);
                } else {
                    held_joined = Some(self.held.clone());
                }
            }
        }
        self.live = joined.is_some();
        if self.live {
            self.scopes = scopes;
        }
        self.state = joined.unwrap_or(entry);
        self.held = held_joined.unwrap_or(held_entry);
        value
    }

    /// What the condition of a `while` lent on its last pass, and the guards its `or`s took, end
    /// before it runs again (spec §6.5, T-1396).
    fn last_pass_ends(&mut self, held: &[Exit], span: Span) {
        for exit in held.iter().rev() {
            match *exit {
                Exit::Drop(local) => {
                    self.drop_reads(local, span);
                    self.local_dropped(local, span, &mut Value::default());
                    self.kill(Place::local(local), span, KillKind::Drop);
                }
                Exit::Guard(guard) => self.guard_ends(guard, span, &mut Value::default()),
                Exit::Defer(_) => {}
            }
        }
    }

    pub(super) fn loop_body(
        &mut self,
        cond: Option<ExprId>,
        body: BlockId,
        label: Option<u32>,
        walk: Option<Walk>,
    ) {
        // Kept in the state, so that what the body kills is dead at the next pass.
        let iterator_key = walk.as_ref().map(|w| {
            let key = LocalId((self.body.locals.len() + self.loops.len()) as u32);
            let mut elements = Value::default();
            if w.in_no_place && w.of_refs {
                elements.views = w.element.clone();
            }
            let parts = vec![w.iterator.clone(), w.over.clone(), elements];
            self.state.insert(key, Value { parts, ..Value::default() });
            key
        });
        let entry = self.state.clone();
        let held_entry = self.held.clone();
        let scope_entry = self.scopes.clone();
        let mut header = entry.clone();
        let mut held_header = held_entry;
        let one_thing = walk.as_ref().filter(|w| w.one_thing);
        self.loops.push(Loop {
            label,
            scope_depth: self.scopes.len(),
            owned: one_thing
                .map(|w| w.names.iter().flatten().copied().collect())
                .unwrap_or_default(),
            within: one_thing.and_then(|w| w.within),
            ..Loop::default()
        });
        let frame = self.loops.len() - 1;
        let mut exit = entry;
        let mut held_exit = held_header.clone();
        let mut exit_live = true;
        let mut held_by_cond = Vec::new();
        for iteration in 0..32 {
            self.loops[frame].breaks.clear();
            self.loops[frame].continues.clear();
            self.state = header.clone();
            self.held = held_header.clone();
            self.scopes = scope_entry.clone();
            self.live = true;
            if let Some(cond) = cond {
                self.last_pass_ends(&held_by_cond, self.body.expr(cond).span);
                let around = self.scopes.last().map_or(0, Vec::len);
                self.on_its_own(cond);
                held_by_cond =
                    self.scopes.last().and_then(|s| s.get(around..)).unwrap_or_default().to_vec();
            }
            let mut names = Vec::new();
            if let (Some(key), Some(walk)) = (iterator_key, &walk) {
                let kept = self.state.get(&key).cloned().unwrap_or_default();
                names = self.names_of_pass(walk, &kept);
                self.pass_reads(walk, &kept, &mut names);
                self.stmt_writes(walk.stmt, &mut Value::default());
            }
            let condition_exit = self.state.clone();
            let condition_live = self.live;
            let condition_held = self.held.clone();
            for name in names {
                self.bind(name.local, name.value);
            }
            if self.live {
                self.block(body);
            }
            let mut next = header.clone();
            let mut held_next = held_header.clone();
            if self.live {
                merge_state(&mut next, &self.state);
                merge_held(&mut held_next, &self.held);
            }
            for (state, held) in &self.loops[frame].continues {
                merge_state(&mut next, state);
                merge_held(&mut held_next, held);
            }
            exit = condition_exit;
            held_exit = condition_held;
            exit_live = condition_live || !self.loops[frame].breaks.is_empty();
            for (state, held) in &self.loops[frame].breaks {
                merge_state(&mut exit, state);
                merge_held(&mut held_exit, held);
            }
            // A walk that few passes settle keeps the places it met apart, unless it met many: a
            // tree with four branches makes four times as many at each.
            if iteration > 0 {
                let grown = |value: &Value| {
                    iteration >= WIDENED_AFTER || value.origins().len() > WIDENED_OVER
                };
                for (local, value) in next.iter_mut().filter(|(_, v)| grown(v)) {
                    if let Some(before) = header.get(local) {
                        widen(value, before);
                    }
                }
                for (value, before) in held_next.iter_mut().zip(&held_header) {
                    if grown(value) {
                        widen(value, before);
                    }
                }
            }
            let mut bounded = false;
            for value in next.values_mut().chain(&mut held_next) {
                bounded |= bound(value);
            }
            if bounded {
                self.incomplete(
                    self.body.block(body).span,
                    "loop provenance exceeded the analysis bound",
                );
            }
            if next == header && held_next == held_header {
                break;
            }
            header = next;
            held_header = held_next;
            if iteration == 31 {
                self.incomplete(self.body.block(body).span, "loop provenance did not converge");
            }
        }
        self.loops.pop();
        self.state = exit;
        if let Some(key) = iterator_key {
            self.state.remove(&key);
        }
        self.held = held_exit;
        if exit_live {
            // What the condition held, `while next(&make())`, lives past the loop.
            let mut scopes = scope_entry.clone();
            self.hoisted(&scope_entry, &mut scopes);
            self.scopes = scopes;
        }
        self.live = exit_live;
    }

    /// A reference to the payload of the union or optional `subject` denotes.
    pub(super) fn payload_ref(&self, subject: ExprId, value: &Value) -> Value {
        let views = self.targets(subject, value).iter().map(Origin::payload).collect();
        Value { views, unknown: value.unknown, ..Value::default() }.lent(&value.lenders())
    }

    /// `value`, of the optional `operand`, which `if let` or `or` takes what it holds out of. A
    /// `(&T)?` reached through a reference, `refs[0]` of a list or the name of a loop, is a place
    /// that keeps a reference, and what is taken out is that one: it refers to what the one kept
    /// there does, and not to the place (T-1360).
    pub(super) fn kept_reference(&self, operand: ExprId, value: Value) -> Value {
        let Ty::Ref { inner, .. } = self.body.ty(operand) else { return value };
        let holds = matches!(&**inner, Ty::Optional(held) if matches!(**held, Ty::Ref { .. }));
        if !holds || !self.follows_views() {
            return value;
        }
        let from: Vec<Origin> = value.places.iter().chain(&value.pointed()).cloned().collect();
        let views = self.led_to(&from);
        if views.is_empty() {
            return value;
        }
        let lenders = value.lenders();
        Value { views, unknown: value.unknown, owned: value.owned, ..Value::default() }
            .lent(&lenders)
    }

    /// The payload of an optional, taken out by value. An optional carries the views of
    /// what it holds where they were followed into it; otherwise a view taken out of one
    /// has unknown provenance.
    pub(super) fn unwrapped(&mut self, operand: ExprId, value: Value, span: Span) -> Value {
        if let Ty::Optional(inner) = self.body.ty(operand).peeled_refs() {
            // A plain `T?` holds no view (D-0093), and an exact one, `none`, holds none. A
            // reference or nothing, `(&T)?`, carries its views as the reference does, as the
            // `^T` it replaced did (T-0323).
            if self.holds_views(inner)
                && !matches!(**inner, Ty::Ref { .. })
                && !value.exact
                && value.points_nowhere()
                && value.parts.is_empty()
            {
                self.unchecked(span, "optional view provenance is not modeled yet");
                // Where its memory is does not depend on its views: a region or a home stays.
                return Value { unknown: true, owned: value.owned, ..Value::default() };
            }
        }
        value
    }
}
