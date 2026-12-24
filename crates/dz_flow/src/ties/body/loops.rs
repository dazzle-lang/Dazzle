//! Branches, and a loop's passes.

use super::*;

impl Analysis<'_> {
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

    pub(super) fn loop_body(
        &mut self,
        cond: Option<ExprId>,
        body: BlockId,
        label: Option<u32>,
        fresh: &[(LocalId, Value)],
        iterator: Option<(Span, Value, StmtId)>,
    ) {
        let iterator_key = iterator.as_ref().map(|(_, value, _)| {
            let key = LocalId((self.body.locals.len() + self.loops.len()) as u32);
            self.state.insert(key, value.clone());
            key
        });
        let entry = self.state.clone();
        let held_entry = self.held.clone();
        let scope_entry = self.scopes.clone();
        let mut header = entry.clone();
        let mut held_header = held_entry;
        self.loops.push(Loop { label, scope_depth: self.scopes.len(), ..Loop::default() });
        let frame = self.loops.len() - 1;
        let mut exit = entry;
        let mut held_exit = held_header.clone();
        let mut exit_live = true;
        for iteration in 0..32 {
            self.loops[frame].breaks.clear();
            self.loops[frame].continues.clear();
            self.state = header.clone();
            self.held = held_header.clone();
            self.scopes = scope_entry.clone();
            self.live = true;
            if let Some(cond) = cond {
                self.on_its_own(cond);
            }
            if let (Some(key), Some((span, _, stmt))) = (iterator_key, &iterator) {
                if let Some(value) = self.state.get(&key).cloned() {
                    let found = self.result.invalid_uses.len();
                    self.read(&value, *span);
                    for u in &mut self.result.invalid_uses[found..] {
                        u.next_pass = true;
                    }
                }
                self.stmt_writes(*stmt, &mut Value::default());
            }
            let condition_exit = self.state.clone();
            let condition_live = self.live;
            let condition_held = self.held.clone();
            for (local, value) in fresh {
                self.bind(*local, value.clone());
            }
            if self.live {
                self.block(body);
            }
            if self.live {
                for (local, _) in fresh {
                    self.local_dropped(*local, self.body.block(body).span, &mut Value::default());
                }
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
        Value { views, unknown: value.unknown, ..Value::default() }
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
                && value.views.is_empty()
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
