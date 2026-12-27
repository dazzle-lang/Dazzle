//! A pack's parts, in the body that is written for any number of them (spec §8.7).

use dz_hir::ty::Ty;
use dz_hir::{ExprId, ExprKind, LocalId};

use super::lower::{Lower, Place};
use super::types::all_parts;
use super::{End, Ending, Made, NameId, Old, Op, Step, Terminator};

/// How many passes over a pack are written out: what one part's pass does to what another's
/// made shows in two.
const PASSES: usize = 2;

impl Lower<'_> {
    /// Whether `e` is an entry of a list that stands for several.
    pub fn is_pack_entry(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            ExprKind::Spread { .. }
                | ExprKind::SpreadRest { .. }
                | ExprKind::Expand { .. }
                | ExprKind::Expanded(_)
        )
    }

    pub fn pack_entry(&mut self, e: ExprId, want: Option<NameId>) -> NameId {
        let body = self.body;
        let ty = self.ty(e);
        match &body.expr(e).kind {
            ExprKind::Spread { base, from, to } => {
                let (at, moved) = self.taken(*base);
                self.hold_root(at, true);
                self.parts_of(at, moved, (*from).into(), (*to).into(), ty, want)
            }
            ExprKind::SpreadRest { of, from, to } => {
                let ExprKind::Spread { base, .. } = body.expr(*of).kind else {
                    self.unknown("the rest of what is no spread");
                    return self.literal(ty, None);
                };
                let (at, moved) = self.taken(base);
                self.parts_of(at, moved, (*from).into(), (*to).into(), ty, want)
            }
            ExprKind::Expand { over, elem, pattern, .. } => {
                self.expand(over, elem, *pattern, ty, want)
            }
            ExprKind::Expanded(copies) => {
                let vals: Vec<NameId> = copies.iter().map(|c| self.value(*c)).collect();
                let to = self.want(want, ty);
                self.make(to, Made::Pack, &vals);
                to
            }
            _ => self.value_to(e, want),
        }
    }

    /// The tuple a spread is of, and whether it takes its parts.
    fn taken(&self, base: ExprId) -> (ExprId, bool) {
        match self.body.expr(base).kind {
            ExprKind::Move(inner) => (inner, true),
            _ => (base, false),
        }
    }

    fn parts_of(
        &mut self,
        base: ExprId,
        moved: bool,
        from: End,
        to: End,
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        let p = self.place(base);
        let (p, t) = self.through(p, self.ty(base));
        let (p, of) = match (from, to) {
            _ if all_parts(from, to) => (p, &t),
            (End::Front(a), End::Front(b)) if b == a + 1 => (p.then(Step::Part(a)), ty),
            _ => (p.then(Step::Parts(from, to)), ty),
        };
        let owns = moved || !self.plain(of) || !self.plain(ty);
        self.read(want, ty, p.path, owns)
    }

    /// `..pattern`: once for each part. How many there are is not known, so each pass may be
    /// the last; what one makes lives as long as the statement, as the copies' does.
    fn expand(
        &mut self,
        over: &[ExprId],
        elem: &[LocalId],
        pattern: ExprId,
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        let mut walked = Vec::with_capacity(over.len());
        for o in over {
            let (at, moved) = self.taken(*o);
            self.hold_root(at, true);
            let p = self.place(at);
            let (p, _) = self.through(p, self.ty(at));
            walked.push((p, moved));
        }
        for (l, (p, _)) in elem.iter().zip(&walked) {
            self.parts.insert(*l, p.clone().then(Step::AnyPart));
        }
        let to = self.want(want, ty);
        self.make(to, Made::Pack, &[]);
        let done = self.new_block();
        for _ in 0..PASSES {
            let pass = self.new_block();
            self.end(Terminator::Branch { on: None, yes: pass, no: done });
            self.start(pass);
            let v = self.value(pattern);
            let place = super::Path::of(to).then(Step::AnyPart);
            self.op(Op::Write { place, value: v, old: Old::None });
        }
        self.go(done);
        self.start(done);
        for (p, moved) in walked {
            // Each part went to its pass, and there are as many passes as parts.
            if moved && self.owns_place(&p) {
                self.op(Op::End { place: p.path, how: Ending::DropRest, maybe: false });
            }
        }
        to
    }

    fn owns_place(&self, p: &Place) -> bool {
        p.path.is_own() && self.out.names[p.path.root.index()].owns
    }
}
