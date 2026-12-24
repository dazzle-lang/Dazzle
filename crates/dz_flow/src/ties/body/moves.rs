//! Elements moved out of a container and put back.

use super::*;

impl Analysis<'_> {
    /// `move_out(m_data[i])` inside `unsafe`: the slot's own bytes are gone at once, so a
    /// view into the array ends, but the element still owns what it owned, and only where it
    /// goes says whether that dies. Put back into a slot of the same container, or of a raw
    /// array the body allocated (`move_to`'s `fresh`), it is the same memory, owned by the
    /// same container: `swap`, `shift_up` and growing move elements and kill no `self[*]`,
    /// as spec §6.7 says a view into an inner list survives them. Anywhere else, dropped,
    /// returned or put into another input's slot (`append`), it is killed when the block
    /// ends (T-0456). False where the place is not an element's slot: the caller kills it.
    pub(super) fn move_element_out(&mut self, places: &[Origin], span: Span) -> bool {
        let slot = |o: &Origin| {
            o.tie != o.target
                && o.tie.local == o.target.local
                && o.target.steps.iter().any(|s| matches!(s, Step::Elements | Step::Element(_)))
        };
        if self.unsafe_depth == 0 || places.is_empty() || !places.iter().all(slot) {
            return false;
        }
        for origin in places {
            self.kill(origin.tie.clone(), span, KillKind::Drop);
            self.moved_out.push((origin.target.clone(), span, self.unsafe_depth));
        }
        true
    }

    /// `destroy(at)`, `at` a `&mut T`: what it refers to is dropped, and `construct(at, …)`
    /// stores another there, which the ownership walk holds the body to (T-1135). So every
    /// other view of it ends here, its own included, and `at` itself still names the place. To
    /// a caller the two are one assignment, `at = v`, and the kill it is told of is that one's.
    pub(super) fn emptied(&mut self, at: LocalId, places: &[Origin], span: Span) {
        let held = self.state.get(&at).cloned();
        let said = self.result.kills.len();
        self.kill_places(places, span, KillKind::Drop);
        self.result.kills.truncate(said);
        if let Some(held) = held {
            self.state.insert(at, held);
        }
        if moves_memory(self.body.local(at).ty.peeled_refs(), self.table) {
            for place in places {
                let (target, layers) = (place.target.clone(), place.layers());
                self.kill_spelt(target, layers, None, span, KillKind::Assign);
            }
        }
        if places.is_empty() {
            self.incomplete(span, "destruction through unknown storage");
        }
    }

    /// `construct(dst, …)` of an element `move_out` took: one taken from `dst`'s container,
    /// or any taken when `dst` is a slot of a raw array this body holds in a local of its
    /// own, `fresh[i]`, is no longer killed.
    pub(super) fn put_element_back(&mut self, dst: ExprId, places: &[Origin]) {
        if self.moved_out.is_empty() {
            return;
        }
        let own_array = match self.body.expr(dst).kind {
            hir::ExprKind::Index { base, .. } => match self.body.expr(base).kind {
                hir::ExprKind::Local(l) => {
                    !self.body.params.contains(&l)
                        && matches!(self.body.local(l).ty, Ty::Ptr { .. })
                }
                _ => false,
            },
            _ => false,
        };
        let at = if own_array {
            Some(0)
        } else {
            places
                .iter()
                .find_map(|o| self.moved_out.iter().position(|(p, _, _)| p.local == o.target.local))
        };
        if let Some(i) = at {
            self.moved_out.remove(i);
        }
    }

    /// The elements taken in an `unsafe` block at `depth` or deeper and never put back:
    /// what they own is killed, at the `move_out` that took each.
    pub(super) fn end_moves_out(&mut self, depth: u32) {
        let mut ended = Vec::new();
        self.moved_out.retain(|(p, span, d)| {
            if *d >= depth {
                ended.push((p.clone(), *span));
            }
            *d < depth
        });
        for (place, span) in ended {
            self.kill(place, span, KillKind::Drop);
        }
    }

    /// Whether `value`, a pointer, has a tie a caller can trust: a view of a place, or what
    /// a safe call returned with `in`. A pointer parameter, a pointer field with no tie, a
    /// cast and C's pointers are untied (spec §5.2, §6.7, T-0114).
    pub(super) fn tied_pointer(&self, value: &Value) -> bool {
        value.vouched
            || !value.unknown
                && !value.points_nowhere()
                && value.pointed().iter().all(|o| {
                    !(o.target.steps.is_empty()
                        && self.body.params.contains(&o.target.local)
                        && crate::ties::or_pointer(&self.body.local(o.target.local).ty))
                })
    }

    /// An expression written `unsafe { … }`, whose value the programmer vouches for.
    pub(super) fn vouched(&self, e: ExprId) -> bool {
        matches!(self.body.expr(e).kind, hir::ExprKind::Block(b) if self.body.unsafe_blocks.contains(&b))
    }
}
