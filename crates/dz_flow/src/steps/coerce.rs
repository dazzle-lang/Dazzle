//! A value where another type is wanted (spec §5.3, §7.8, §7.3), as `dz_c`'s `lower/coerce.rs`
//! has it: what it makes of one where the two are not the same to C. Everything else, a `&mut T`
//! given for a `&T` say, is the same value, and has no instruction.

use dz_check::storage;
use dz_hir::ty::Ty;
use dz_hir::ExprId;

use super::lower::{Dest, Lower, Place};
use super::types::{is_trait_object, is_view, lends_view};
use super::{Given, Made, NameId, Op, Path, Step};

/// What makes a value of one type another's.
enum How {
    /// It is one already.
    Same,
    /// `T` for a `T?`.
    Wrap,
    /// The same address or the same words, known as something else.
    Convert,
    /// An array viewed.
    Slice,
    /// What a reference refers to, one deep.
    Read,
    /// A value lent.
    Lend,
    /// Part by part.
    Parts,
}

impl Lower<'_> {
    fn how(&self, from: &Ty, to: &Ty) -> How {
        if from == to || matches!(to, Ty::Error | Ty::Void) {
            return How::Same;
        }
        if matches!(from, Ty::Never | Ty::Error | Ty::Void) {
            return How::Same;
        }
        let (have, want) = (self.depth(from), self.depth(to));
        match to {
            Ty::Fn { view: true, .. } if matches!(from, Ty::Fn { view: false, .. }) => How::Convert,
            Ty::Tuple(parts) => match from {
                Ty::Tuple(given) if given.len() == parts.len() => {
                    let same = given.iter().zip(parts);
                    let same = same.map(|(f, t)| self.how(f, t)).all(|h| matches!(h, How::Same));
                    if same {
                        How::Same
                    } else {
                        How::Parts
                    }
                }
                Ty::Ref { .. } if have > 0 => How::Read,
                _ => How::Same,
            },
            Ty::Array { elem, .. } => match from {
                Ty::Array { elem: given, .. } => match self.how(given, elem) {
                    How::Same => How::Same,
                    _ => How::Convert,
                },
                Ty::Ref { .. } if have > 0 => How::Read,
                _ => How::Same,
            },
            // The optional a reference refers to, not that reference wrapped (T-0729).
            Ty::Optional(_) if have > 0 && matches!(from.peeled_refs(), Ty::Optional(_)) => {
                How::Read
            }
            Ty::Optional(inner) if !matches!(from, Ty::Optional(_)) || **inner == *from => {
                How::Wrap
            }
            Ty::Optional(_) => How::Same,
            _ if matches!(to.peeled_refs(), Ty::Slice { .. } | Ty::ConstSlice(_))
                && matches!(from.peeled(), Ty::Array { .. }) =>
            {
                How::Slice
            }
            _ if is_trait_object(self.table, to)
                && !is_trait_object(self.table, from)
                && matches!(from, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) =>
            {
                How::Convert
            }
            // A `&` of a text or a slice is the view itself, read where the pointer says it is.
            Ty::Ref { .. }
                if lends_view(to)
                    && matches!(from, Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                        if is_view(inner)) =>
            {
                How::Read
            }
            Ty::Ref { .. } if matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. }) => How::Convert,
            // A `&str` is the view itself, but a raw pointer to one points at it.
            Ty::Ptr { inner, .. } if lends_view(from) && is_view(inner) => How::Lend,
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                if *from.peeled() != *to.peeled() {
                    How::Convert
                } else {
                    How::Same
                }
            }
            Ty::Ref { .. } if have > want => How::Read,
            Ty::Ref { .. } if have < want => How::Lend,
            Ty::Ref { .. } => match (from.peeled(), to.peeled()) {
                (Ty::Named { sym: a, .. }, Ty::Named { sym: b, .. }) if a != b => How::Convert,
                _ => How::Same,
            },
            // `Rc<Button>` for an `Rc<Widget>`: the same words, its count with them.
            Ty::Named { sym, args } => match from {
                Ty::Named { sym: f, args: given } if f == sym && args != given => How::Convert,
                Ty::Ref { .. } if have > 0 => How::Read,
                _ => How::Same,
            },
            // What may be any type is what it is given as.
            Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_) | Ty::SelfTy => {
                if have > 0 && from.peeled_refs() == to {
                    How::Read
                } else {
                    How::Same
                }
            }
            _ if have > 0 => How::Read,
            _ => How::Same,
        }
    }

    /// Whether a `to` made of a `from` refers to it.
    pub fn is_lent(&self, from: &Ty, to: &Ty) -> bool {
        matches!(self.how(from, to), How::Lend)
    }

    /// `v`, of type `from`, as a `to`.
    pub fn coerce(&mut self, v: NameId, from: &Ty, to: &Ty, want: Option<NameId>) -> NameId {
        if self.block.is_none() {
            return v;
        }
        match self.how(from, to) {
            How::Same => v,
            How::Convert => {
                if self.is_literal(v) {
                    return self.literal(to, None);
                }
                let n = self.want(want, to);
                self.make(n, Made::Convert, &[v]);
                n
            }
            How::Wrap => {
                let Ty::Optional(inner) = to else { return v };
                let v = self.coerce(v, from, inner, None);
                let n = self.want(want, to);
                let parts = vec![(Some(Step::Some), Given::Value(v))];
                self.op(Op::Make { to: n, what: Made::Some, parts });
                n
            }
            How::Slice => {
                let (p, _) = self.through(Place::of(v), from);
                self.sliced(p, to, want)
            }
            How::Read => {
                let (p, t) = self.through_one(Place::of(v), from);
                match self.how(&t, to) {
                    How::Same => self.read_place(p, to, want, false),
                    // Only what is at the end of it, not each reference on the way.
                    How::Read => {
                        let (p, _) = self.through(p, &t);
                        self.read_place(p, to, want, false)
                    }
                    _ => {
                        let v = self.read_place(p, &t, None, false);
                        self.coerce(v, &t, to, want)
                    }
                }
            }
            How::Lend => {
                let mutable = matches!(to, Ty::Ref { mutable: true, .. });
                let r = Ty::reference(mutable, from.clone());
                let lent = self.borrow(None, r.clone(), Path::of(v), mutable);
                match self.how(&r, to) {
                    How::Lend | How::Read | How::Wrap => lent,
                    _ => self.coerce(lent, &r, to, want),
                }
            }
            How::Parts => {
                let (Ty::Tuple(given), Ty::Tuple(parts)) = (from, to) else { return v };
                let mut made = Vec::with_capacity(parts.len());
                for (i, (f, t)) in given.iter().zip(parts).enumerate() {
                    let at = Place::of(v).then(Step::Part(i));
                    let part = self.read_place(at, f, None, true);
                    let part = self.coerce(part, f, t, None);
                    made.push((Some(Step::Part(i)), Given::Value(part)));
                }
                let n = self.want(want, to);
                self.op(Op::Make { to: n, what: Made::Tuple, parts: made });
                n
            }
        }
    }

    /// All of the array at `p` viewed, as a `to`.
    fn sliced(&mut self, p: Place, to: &Ty, want: Option<NameId>) -> NameId {
        let mutable = super::types::views_to_write(to.peeled_refs());
        self.borrow(want, to.clone(), p.path.then(Step::Range), mutable)
    }

    /// The value of `e` as a `to`, in `want` where it is made here.
    pub fn value_as(&mut self, e: ExprId, to: &Ty, want: Option<NameId>) -> NameId {
        let from = self.ty(e).clone();
        if matches!(from, Ty::Void | Ty::Never) {
            return self.value(e);
        }
        let how = self.how(&from, to);
        if matches!(how, How::Same) {
            return self.value_to(e, want);
        }
        // What is lent for a `(&T)?` is as what is lent for a `&T`.
        if let (How::Wrap, Ty::Optional(inner), false) = (&how, to, self.is_control(e)) {
            if matches!(self.how(&from, inner), How::Lend | How::Slice) {
                let v = self.value_as(e, inner, None);
                let n = self.want(want, to);
                let parts = vec![(Some(Step::Some), Given::Value(v))];
                self.op(Op::Make { to: n, what: Made::Some, parts });
                return n;
            }
        }
        if self.is_control(e) && !self.body.is_clone(e) && !matches!(how, How::Lend) {
            // Each way through it gives its value as a `to`.
            let n = want.unwrap_or_else(|| self.bare(to.clone()));
            self.value_into(e, &Dest::Into(n, to.clone()));
            if want.is_none() {
                self.ends_with_statement(n);
            }
            return n;
        }
        // A place is lent where it is.
        if matches!(how, How::Lend | How::Slice) && self.is_place(e) && !self.body.is_clone(e) {
            let p = self.place(e);
            if matches!(how, How::Slice) {
                let (p, _) = self.through(p, &from);
                return self.sliced(p, to, want);
            }
            let mutable = matches!(to, Ty::Ref { mutable: true, .. });
            let r = Ty::reference(mutable, from.clone());
            if p.memory {
                let v = self.read_place(p, &from, None, false);
                return self.coerce(v, &from, to, want);
            }
            if matches!(self.how(&r, to), How::Same) {
                return self.borrow(want, to.clone(), p.path, mutable);
            }
            let lent = self.borrow(None, r.clone(), p.path, mutable);
            return self.coerce(lent, &r, to, want);
        }
        // An array made here and viewed is there to the end of the statement's block (spec §5.3),
        // unless it owns something and nobody keeps the view.
        let is_kept =
            |l: &Self| !l.owns(&from) || storage::arrays_viewed(l.body, l.table).contains(&e);
        let v = match how {
            How::Slice if matches!(from, Ty::Array { .. }) && is_kept(self) => self.held(e),
            _ => self.value(e),
        };
        self.coerce(v, &from, to, want)
    }
}
