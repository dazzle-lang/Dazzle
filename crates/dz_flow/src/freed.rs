//! What a call of a C function in the recipe's `frees` ends (spec §15.1, T-0378, T-1145).
//!
//! The pointer given points at nothing after the call, and the place it was read from still holds
//! it. A local of this body is gone, as a moved value is. A field of `self`, or of what a `&mut`
//! parameter refers to, is somebody else's, who will read it or free it again, so another value
//! has to be put there before every way out. In a type's own `drop` nobody reads the value after,
//! so its fields, and the elements it keeps, may be freed there and left, each once and not read
//! after. Anywhere else, an element, a static, what a `&` refers to, the place cannot be followed,
//! so the pointer is taken out of it first: `replace(&mut xs[i], null)`.
//!
//! An element is a step of a [`Place`] like a field, `[n]` where the index is written as a
//! number and any of them where it is not. A loop frees another one in each pass.

use dz_diag::{codes, Diagnostic};
use dz_hir::ty::Ty;
use dz_hir::{self as hir, BlockId, BodyOwner, Callee, ExprId, ExprKind, LocalId, StmtKind};
use dz_span::Span;

use crate::{Denotes, Flow, Place};

/// An element whose index is not known, as a step of a [`Place`], and how many below it stand for
/// one that is.
const ANY: usize = usize::MAX;
const KNOWN: usize = 4096;

/// Whether the step of a [`Place`] is an element, and which.
pub(crate) fn element_step(step: usize) -> Option<Option<usize>> {
    match step {
        ANY => Some(None),
        s if s >= ANY - KNOWN => Some(Some(ANY - 1 - s)),
        _ => None,
    }
}

/// Whether two steps may be one place.
fn may_be_one(a: usize, b: usize) -> bool {
    a == b || a == ANY && element_step(b).is_some() || b == ANY && element_step(a).is_some()
}

/// The name the place `e` is read under, `p` for `p.items[2].o`.
pub(crate) fn named_by(body: &hir::Body, e: ExprId) -> Option<LocalId> {
    match &body.expr(e).kind {
        ExprKind::Local(l) => Some(*l),
        ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } => named_by(body, *base),
        ExprKind::Deref(e)
        | ExprKind::Cast { operand: e, .. }
        | ExprKind::Or { operand: e, .. } => named_by(body, *e),
        ExprKind::Ref { place, .. } => named_by(body, *place),
        _ => None,
    }
}

/// Where a pointer was read from.
struct Read {
    /// The local the place is under; `None` for a static or for what a call lent.
    root: Option<LocalId>,
    is_static: bool,
    path: Vec<usize>,
    /// Every step is a field or a part, so it is one place and not one of several.
    exact: bool,
    /// Reached through a reference or a pointer other than the root itself.
    behind: bool,
    /// Part of a value whose own type has a `drop`, which will free it too.
    dropped: bool,
    /// The locals its indexes are worked out from.
    by: Vec<LocalId>,
}

impl Read {
    fn at(root: Option<LocalId>) -> Read {
        Read {
            root,
            is_static: false,
            path: Vec::new(),
            exact: true,
            behind: root.is_none(),
            dropped: false,
            by: Vec::new(),
        }
    }
}

impl Flow<'_> {
    /// The pointer `arg` was given to `callee`, which frees it.
    pub(crate) fn frees(&mut self, arg: ExprId, callee: &Callee) {
        let span = self.body.expr(arg).span;
        let Some(read) = self.read_from(arg) else {
            // A part of a value a call made, whose `drop` frees it again.
            if let Some((root, path)) = self.body.part_of_temporary(arg) {
                let root = self.body.ty(root).clone();
                self.refuse_move_out_of_drop(root, &path, span);
            }
            return;
        };
        let captured = self.body.captures;
        let what = if read.is_static {
            "a `static`"
        } else if read.root.is_some_and(|l| self.body.params[..captured].contains(&l)) {
            "a variable the closure captured, and a closure may run again"
        } else if self.is_own_in_drop(&read) {
            self.freed.insert(span);
            self.lent.insert(span);
            // `o` of `for &o in objs` is gone, and an element of `objs` with it.
            let mut read = Some(read);
            let mut by = Vec::new();
            while let Some(r) = read {
                by.extend(r.by.iter().copied());
                let root = r.root.expect("one of its own is under a local");
                self.moved.insert(Place { local: root, path: r.path.clone() }, span);
                read = self.bound_from(root).filter(|_| !self.is_self(r.root)).and_then(|from| {
                    by.push(root);
                    let mut of = self.place_of(from)?;
                    of.path.push(ANY);
                    of.path.extend(r.path);
                    Some(of)
                });
            }
            self.freed_by.insert(span, by);
            return;
        } else if !read.exact {
            "an element"
        } else if read.behind {
            "a place reached through a reference or a pointer"
        } else {
            let root = read.root.expect("a place that is not a static's has a local");
            let lent =
                self.is_self(read.root) || matches!(self.body.local(root).ty, Ty::Ref { .. });
            let place = Place { local: root, path: read.path };
            if !lent {
                let ty = self.body.local(root).ty.clone();
                self.refuse_move_out_of_drop(ty, &place.path, span);
                self.freed.insert(span);
                self.moved.insert(place, span);
                return;
            }
            let given = self.is_self(read.root) || self.body.params.contains(&root);
            if given && self.may_write(root) {
                self.freed.insert(span);
                self.lent.insert(span);
                self.owed.insert(span);
                self.moved.insert(place, span);
                return;
            }
            "a place reached through a reference"
        };
        let name = match callee {
            Callee::Fn { sym, .. } => self.res.symbol(*sym).name.clone(),
            _ => "this call".to_owned(),
        };
        self.error(
            Diagnostic::error(
                codes::MOVE_OUT_OF_BORROW,
                format!("`{name}` frees this pointer, and the place it is read from still holds it"),
            )
            .at(self.file, span, format!("read from {what}"))
            .with_help(
                "whoever reads that place next has a pointer to nothing: take the pointer out of it \
                 and free what comes out, `replace(&mut …, null)`, or `pop` for a list's last \
                 (spec §15.1)",
            ),
        );
    }

    /// Report a way out, at `span`, that leaves a place lent to this function holding a pointer it
    /// freed.
    pub(crate) fn leaves_freed(&mut self, span: Span) {
        if self.in_defer || self.owed.is_empty() {
            return;
        }
        let mut left: Vec<(Place, Span)> = self
            .moved
            .iter()
            .filter(|(_, at)| self.owed.contains(at))
            .map(|(p, at)| (p.clone(), *at))
            .collect();
        left.sort_by_key(|(_, at)| at.start);
        for (place, at) in left {
            let name = self.field_path(&place);
            self.error(
                Diagnostic::error(
                    codes::MOVE_OUT_OF_BORROW,
                    format!("this leaves `{name}` pointing at what was freed"),
                )
                .at(self.file, at, "freed here")
                .with_secondary(self.file, span, "a way out with nothing else put there")
                .with_help(format!(
                    "whoever has the value will read `{name}`, or free it again: write \
                     `{name} = null`, or give it another pointer, before every way out, or free \
                     what `replace(&mut {name}, null)` gives (spec §15.1)"
                )),
            );
            // Said once: the ways out after this one leave the same place.
            self.moved.remove(&place);
        }
    }

    /// Report a read of `e`, in a place lent to this function, after a pointer there was freed.
    pub(crate) fn check_lent(&mut self, e: ExprId) {
        if self.lent.is_empty() {
            return;
        }
        if self.not_asked == Some(e) {
            self.not_asked = None;
            return;
        }
        if let Some((place, true)) = self.lent_place(e) {
            let meets = |q: &Place| {
                q.local == place.local
                    && q.path.iter().zip(&place.path).all(|(a, b)| may_be_one(*a, *b))
            };
            let hit = self.moved.keys().find(|q| meets(q)).cloned();
            if let Some(q) = hit {
                // A part of the element asked about, or what the element is in.
                let at = if q.path.len() <= place.path.len() { q } else { place };
                self.check_live(&at, self.body.expr(e).span);
            }
        }
    }

    /// `e` is an element, or the call that gives a reference to one, about to be read, or read as
    /// part of a place already asked about (`asked`): what it is an element of is not itself
    /// read, since another of them may have been freed.
    pub(crate) fn element_read(&mut self, e: ExprId, asked: bool) -> bool {
        if self.lent.is_empty() {
            return false;
        }
        let base = match self.body.expr(e).kind {
            ExprKind::Index { base, .. } => Some(base),
            _ => self.indexed(e),
        };
        let Some(base) = base else { return false };
        if !matches!(self.lent_place(e), Some((_, true))) {
            return false;
        }
        if !asked {
            self.check_lent(e);
        }
        self.not_asked = Some(self.unreferenced(base));
        true
    }

    /// `recv.name()` of a container of `std`'s that reads none of its elements, `len` and `clear`.
    pub(crate) fn elements_not_read(&mut self, callee: &Callee) {
        let Callee::Method { recv, owner, name, .. } = callee else { return };
        let std = self.res.symbol(*owner).module == self.res.prelude;
        if self.lent.is_empty()
            || !std
            || !matches!(name.as_str(), "len" | "is_empty" | "clear" | "capacity")
        {
            return;
        }
        self.len_read(*recv);
    }

    /// The length of `base` is read, and none of its elements.
    pub(crate) fn len_read(&mut self, base: ExprId) {
        let base = self.unreferenced(base);
        let Some((place, true)) = self.lent_place(base) else { return };
        let elements =
            |q: &Place| q.path.get(place.path.len()).is_some_and(|s| element_step(*s).is_some());
        if self.moved.keys().filter(|q| q.overlaps(&place)).all(elements) {
            self.not_asked = Some(base);
        }
    }

    fn unreferenced(&self, mut e: ExprId) -> ExprId {
        while let ExprKind::Ref { place: inner, .. } | ExprKind::Deref(inner) =
            self.body.expr(e).kind
        {
            e = inner;
        }
        e
    }

    /// The elements freed so far.
    pub(crate) fn elements_freed(&self) -> Vec<Place> {
        let element = |q: &&Place| q.path.iter().any(|s| element_step(*s).is_some());
        self.moved.keys().filter(element).cloned().collect()
    }

    /// The next pass of a loop over `body`, whose names are `fresh`, is about to start: what this
    /// one freed by an index that is another there is another element. Those freed `before` the
    /// loop may be any.
    pub(crate) fn other_elements(&mut self, before: &[Place], fresh: &[LocalId], body: BlockId) {
        if self.freed_by.is_empty() {
            return;
        }
        let within = self.body.block(body).span;
        let inside = |s: Span| within.start <= s.start && s.end <= within.end;
        let assigned = |l: &LocalId| {
            self.body.stmts.iter().any(|s| {
                inside(s.span)
                    && match &s.kind {
                        StmtKind::Let { local, .. } => *local == Some(*l),
                        StmtKind::LetTuple { locals, .. } => locals.contains(&Some(*l)),
                        StmtKind::Assign { target, .. } => {
                            matches!(self.body.expr(*target).kind, ExprKind::Local(t) if t == *l)
                        }
                        _ => false,
                    }
            })
        };
        let another = |at: &Span| {
            inside(*at)
                && self
                    .freed_by
                    .get(at)
                    .is_some_and(|by| by.iter().any(|l| fresh.contains(l) || assigned(l)))
        };
        for q in self.elements_freed() {
            if !before.contains(&q) && another(&self.moved[&q]) {
                self.moved.remove(&q);
            }
        }
    }

    /// The step of a [`Place`] the element at `index` is.
    fn step_at(&self, index: ExprId) -> usize {
        match self.body.expr(index).kind {
            ExprKind::Int(n) if (0..KNOWN as i128).contains(&n) => ANY - 1 - n as usize,
            _ => ANY,
        }
    }

    /// The index `e`, an element or the call that gives one, is by.
    fn index_of(&self, e: ExprId) -> Option<ExprId> {
        match &self.body.expr(e).kind {
            ExprKind::Index { index, .. } => Some(*index),
            ExprKind::Call { args, .. } => args.first().copied(),
            _ => None,
        }
    }

    /// `target` is given a new value. Whether that was in a place lent to this function, which is
    /// dealt with here.
    pub(crate) fn fills_lent(&mut self, target: ExprId) -> bool {
        if self.lent.is_empty() {
            return false;
        }
        let Some((place, true)) = self.lent_place(target) else { return false };
        if matches!(self.denotes(target), Denotes::Owned(_)) {
            return false;
        }
        // The value there is dropped first, and its own `drop` frees what was freed in it.
        let inside = self.moved.keys().any(|q| place.is_prefix_of(q) && q != &place);
        if inside && self.table.needs_drop(self.body.ty(target).peeled_refs()) {
            self.check_live(&place, self.body.expr(target).span);
        }
        self.walk_place_bases(target);
        // Which element was given another is not known where its index is not a number.
        if !place.path.contains(&ANY) {
            self.revive(&place);
        }
        true
    }

    /// The place `e` names, or the one it is reached through, and whether nobody else will ask
    /// about it: the walk reads what a `Deref` and an index are of by itself.
    fn lent_place(&self, e: ExprId) -> Option<(Place, bool)> {
        fn walk(this: &Flow<'_>, e: ExprId, whole: &mut bool, asked: &mut bool) -> Option<Place> {
            match &this.body.expr(e).kind {
                ExprKind::Local(l) => Some(Place { local: *l, path: Vec::new() }),
                ExprKind::Field { base, index } | ExprKind::TupleIndex { base, index } => {
                    let mut p = walk(this, *base, whole, asked)?;
                    *whole &= !this.leads_away(*base) || this.indexed(*base).is_some();
                    if *whole {
                        p.path.push(*index);
                    }
                    Some(p)
                }
                ExprKind::Deref(inner) => {
                    let p = walk(this, *inner, whole, asked)?;
                    if this.leads_away(*inner) && this.indexed(*inner).is_none() {
                        *whole = false;
                        *asked = false;
                    }
                    Some(p)
                }
                ExprKind::Ref { place, .. } => walk(this, *place, whole, asked),
                _ => {
                    let base = match this.body.expr(e).kind {
                        ExprKind::Index { base, .. } => base,
                        _ => this.indexed(e)?,
                    };
                    let mut p = walk(this, base, whole, asked)?;
                    // A slice's elements are what it views, not the slice's.
                    let slice = matches!(this.body.ty(base).peeled(), Ty::Slice { .. });
                    *whole &= !this.leads_away(base) && !slice;
                    if *whole {
                        p.path.push(this.index_of(e).map_or(ANY, |i| this.step_at(i)));
                    }
                    Some(p)
                }
            }
        }
        let (mut whole, mut asked) = (true, true);
        let place = walk(self, e, &mut whole, &mut asked)?;
        Some((place, asked))
    }

    /// Whether what `base` refers to or points at is not the place `base` is in: any reference or
    /// pointer but a local that is a reference, which stands for what it refers to here.
    fn leads_away(&self, base: ExprId) -> bool {
        match self.body.ty(base) {
            Ty::Ref { .. } => {
                !matches!(self.body.expr(base).kind, ExprKind::Local(_) | ExprKind::Ref { .. })
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => true,
            _ => false,
        }
    }

    /// Where the pointer `e` was read from; `None` for one in no place, a call's result.
    fn read_from(&self, e: ExprId) -> Option<Read> {
        // The place itself may be a reference to the pointer.
        let read = match &self.body.expr(e).kind {
            // The pointer as another type, or once it is known to be there, is the same pointer.
            ExprKind::Cast { operand, .. } | ExprKind::Or { operand, .. } => {
                return self.read_from(*operand)
            }
            ExprKind::Block(b) => match self.body.block(*b).stmts.last() {
                Some(last) => match &self.body.stmt(*last).kind {
                    StmtKind::Expr(e) => return self.read_from(*e),
                    _ => None,
                },
                None => None,
            },
            _ => self.place_of(e),
        };
        match read {
            Some(mut read) => {
                read.behind |= matches!(self.body.ty(e), Ty::Ref { .. })
                    && self.leads_away(e)
                    && self.indexed(e).is_none();
                Some(read)
            }
            None if matches!(self.body.ty(e), Ty::Ref { .. }) => Some(Read::at(None)),
            None => None,
        }
    }

    fn place_of(&self, e: ExprId) -> Option<Read> {
        let through = |base: ExprId| -> Option<Read> {
            let away = self.leads_away(base) && self.indexed(base).is_none();
            match self.place_of(base) {
                Some(mut read) => {
                    read.behind |= away;
                    Some(read)
                }
                None => away.then(|| Read::at(None)),
            }
        };
        match &self.body.expr(e).kind {
            ExprKind::Local(l) => Some(Read::at(Some(*l))),
            ExprKind::Static(_) => Some(Read { is_static: true, behind: false, ..Read::at(None) }),
            ExprKind::Field { base, index } => {
                let mut read = through(*base)?;
                if let Ty::Named { sym, .. } = self.body.ty(*base).peeled() {
                    let own = self.table.struct_sig(*sym);
                    let own_drop = own.is_some_and(|s| s.drop.is_some() || s.cpp_owned);
                    let of_base = own.is_some_and(|s| *index < s.inherited);
                    let me = matches!(self.body.expr(*base).kind, ExprKind::Local(l) if self.is_self(Some(l)));
                    // In a type's own `drop`, only a base's own frees what is the base's.
                    read.dropped |=
                        (own_drop && !me) || ((of_base || !me) && self.table.base_has_drop(*sym));
                }
                read.path.push(*index);
                Some(read)
            }
            ExprKind::TupleIndex { base, index } => {
                let mut read = through(*base)?;
                read.path.push(*index);
                Some(read)
            }
            ExprKind::Deref(inner) => through(*inner),
            ExprKind::Ref { place, .. } => self.place_of(*place),
            ExprKind::Index { .. } | ExprKind::Call { .. } => {
                let base = match self.body.expr(e).kind {
                    ExprKind::Index { base, .. } => base,
                    _ => self.indexed(e)?,
                };
                let mut read = through(base)?;
                read.behind |= matches!(self.body.ty(base).peeled(), Ty::Slice { .. });
                read.exact = false;
                let index = self.index_of(e)?;
                read.path.push(self.step_at(index));
                let mut all = vec![index];
                while let Some(e) = all.pop() {
                    if let ExprKind::Local(l) = self.body.expr(e).kind {
                        read.by.push(l);
                    }
                    all.extend(hir::walk::children(self.body, e));
                }
                Some(read)
            }
            _ => None,
        }
    }

    /// The container `e` is an element of, where `e` is the `Index` call of a type of the
    /// program's or `std`'s, `xs[i]`.
    fn indexed(&self, e: ExprId) -> Option<ExprId> {
        let ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, .. } =
            &self.body.expr(e).kind
        else {
            return None;
        };
        [("Index", "index"), ("IndexMut", "index_mut")]
            .iter()
            .any(|(t, m)| name == m && self.table.prelude_trait_named(t) == Some(*owner))
            .then_some(*recv)
    }

    fn is_self(&self, local: Option<LocalId>) -> bool {
        local.is_some_and(|l| self.body.local(l).name == "self")
    }

    /// Whether `read` is of what the value being dropped owns, in its type's own `drop`.
    fn is_own_in_drop(&self, read: &Read) -> bool {
        if !matches!(self.body.owner, BodyOwner::Drop(_)) || read.behind || read.dropped {
            return false;
        }
        let Some(root) = read.root else { return false };
        // A name a loop or a pattern gives for a part of it, `for &o in objs`.
        self.is_self(read.root)
            || self.bound_from(root).is_some_and(|from| {
                matches!(self.body.local(root).ty, Ty::Ref { .. })
                    && self.place_of(from).is_some_and(|r| {
                        !matches!(self.body.ty(from).peeled(), Ty::Slice { .. })
                            && !(self.leads_away(from) && self.indexed(from).is_none())
                            && r.root != read.root
                            && self.is_own_in_drop(&r)
                    })
            })
    }

    /// What the name `local` of a `for`, an `if let` or a `switch` refers to a part of.
    fn bound_from(&self, local: LocalId) -> Option<ExprId> {
        let walked = |subject: ExprId| match &self.body.expr(subject).kind {
            ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, .. }
                if [("Iterable", "iter"), ("IterableMut", "iter_mut")].iter().any(|(t, m)| {
                    name == m && self.table.prelude_trait_named(t) == Some(*owner)
                }) =>
            {
                *recv
            }
            _ => subject,
        };
        let by_loop = self.body.stmts.iter().find_map(|s| match &s.kind {
            StmtKind::For { bindings, subject, .. } if bindings.contains(&Some(local)) => {
                Some(walked(*subject))
            }
            _ => None,
        });
        by_loop.or_else(|| {
            self.body.exprs.iter().find_map(|e| match &e.kind {
                ExprKind::IfLet { binding, operand, .. } if *binding == local => Some(*operand),
                ExprKind::Switch { subject, arms, .. }
                    if arms.iter().any(|a| a.binding == Some(local)) =>
                {
                    Some(*subject)
                }
                _ => None,
            })
        })
    }

    /// Whether this body may write what the parameter `local`, or `self`, refers to.
    fn may_write(&self, local: LocalId) -> bool {
        if let Ty::Ref { mutable, .. } = &self.body.local(local).ty {
            return *mutable;
        }
        let method = |s: Option<&hir::BodyOwner>| match s {
            Some(BodyOwner::Method { owner, name }) => {
                self.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
            }
            Some(BodyOwner::ImplMethod { imp, name }) => {
                self.table.impls()[*imp as usize].methods.get(name)
            }
            _ => None,
        };
        match &self.body.owner {
            BodyOwner::Ctor { .. } | BodyOwner::Drop(_) => true,
            owner => method(Some(owner)).is_some_and(|m| m.takes_self == Some(true)),
        }
    }
}
