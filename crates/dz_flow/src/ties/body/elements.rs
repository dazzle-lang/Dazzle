//! Elements by index, and what a loop goes over.

use super::stored::Reached;
use super::*;

impl Analysis<'_> {
    /// `origin` with its places spelt as the ties that name them ([`crate::ties::canonicalize`]):
    /// `m_data[i]` inside a `List` is `self[*]`, and a `SlotMap`'s second list its
    /// `@items`, as the first is.
    pub(super) fn canonical(&self, mut origin: Origin) -> Origin {
        let canon = |p: &Place| {
            let root = crate::ties::root_ty(self.body, self.table, p.local);
            // The value of an `Rc`, whose place is two steps under its guard: one may be another's
            // (spec §14.5). What the ties name is under those (T-1368).
            if let [Step::Storage, of @ (Step::Elements | Step::Element(_)), path @ ..] =
                &p.steps[..]
            {
                if crate::ties::is_guard(self.body, p.local) {
                    let mut steps = vec![Step::Storage, of.clone()];
                    steps.extend(crate::ties::canonicalize(self.table, self.res, &root, path));
                    return Place { local: p.local, steps };
                }
            }
            crate::ties::canonical_place(self.table, self.res, &root, p)
        };
        origin.target = canon(&origin.target);
        origin.tie = canon(&origin.tie);
        // Compared with the signature's places by the return check, so spelt as they are.
        origin.payload = origin.payload.map(|p| Inside { whole: canon(&p.whole), ..p });
        origin
    }

    /// Whether what is given a view `o` may reach `killed` through it. A slice is of its list's
    /// memory, `xs@items`, which is no place that `xs[*]` is under, and each element of it is one
    /// (T-1368).
    pub(super) fn leads_to(&self, o: &Origin, killed: &Place) -> bool {
        let over = |p: &Place| {
            p.covers(killed)
                || p.steps.last() == Some(&Step::Storage) && {
                    let elements = Origin::at(p.followed_by(&[Step::Elements]));
                    self.canonical(elements).target.covers(killed)
                }
        };
        over(&o.target) || o.broad && over(&o.tie)
    }

    pub(super) fn index_origins(&mut self, base: ExprId, value: &Value, span: Span) -> Vec<Origin> {
        self.index_origins_at(base, value, None, span)
    }

    /// Which element an index expression names, when that can be told without running it:
    /// a literal, or a local that is not `mut`, plus or minus a literal (spec §6.7).
    pub(super) fn index_key(&self, index: ExprId) -> Option<Index> {
        let constant = |e: ExprId| match self.body.expr(e).kind {
            hir::ExprKind::Int(v) => Some(v),
            _ => None,
        };
        let fixed = |e: ExprId| match self.body.expr(e).kind {
            hir::ExprKind::Local(l) if !self.body.local(l).mutable && static_of(l).is_none() => {
                Some(l)
            }
            _ => None,
        };
        // Index arithmetic wraps at the index type's width (§5.1), so `i + c` and `i + d` are
        // apart only where `c - d` is no multiple of 2^width: `i + 18446744073709551615` is
        // `i - 1` on a `usize`. An offset under half that span keeps any two apart, and is
        // every offset a program writes; a larger one is no key at all (T-0390).
        // The narrowest target's width, so two keys apart here are apart on every target,
        // and this analysis need not know which it is building for (T-0660).
        let span = match self.body.ty(index) {
            Ty::Int(t) => {
                let (lo, hi) = t.range(32);
                hi - lo + 1
            }
            _ => 0,
        };
        let small = |c: i128| c == 0 || c.unsigned_abs() * 2 < span.unsigned_abs();
        let offset = |l: LocalId, c: i128| small(c).then_some(Index::Offset(l, c));
        match &self.body.expr(index).kind {
            hir::ExprKind::Int(v) => Some(Index::Literal(*v)),
            hir::ExprKind::Local(_) => fixed(index).map(|l| Index::Offset(l, 0)),
            hir::ExprKind::Binary { op: hir::BinaryOp::Add, lhs, rhs } => {
                match (fixed(*lhs), constant(*rhs), constant(*lhs), fixed(*rhs)) {
                    (Some(l), Some(c), _, _) | (_, _, Some(c), Some(l)) => offset(l, c),
                    _ => None,
                }
            }
            hir::ExprKind::Binary { op: hir::BinaryOp::Sub, lhs, rhs } => {
                offset(fixed(*lhs)?, constant(*rhs)?.checked_neg()?)
            }
            _ => None,
        }
    }

    /// Where `base[index]` is: [`Self::index_origins`], with the element named by `key`
    /// where it is known.
    pub(super) fn index_origins_at(
        &mut self,
        base: ExprId,
        value: &Value,
        key: Option<Index>,
        span: Span,
    ) -> Vec<Origin> {
        let element = key.map_or(Step::Elements, Step::Element);
        let targets = self.targets(base, value);
        match self.body.ty(base).peeled_refs() {
            Ty::Named { .. } => {
                let Some(signature) = index_signature(self.body.ty(base), self.table, self.res)
                else {
                    self.unchecked(span, "the indexed element's storage is unknown");
                    return Vec::new();
                };
                let result = self.invoke(
                    &signature,
                    Some(value),
                    &[],
                    &[],
                    &Handles::default(),
                    span,
                    Reached::default(),
                );
                let mut elements = Vec::new();
                // Each possible receiver has its own result provenance. Keep its
                // logical element path even when the returned address is @items.
                for parent in &targets {
                    if parent.anywhere() {
                        elements.push(parent.clone());
                        continue;
                    }
                    for origin in &result.pointed() {
                        if parent.target.covers(&origin.target) {
                            let mut origin = origin.clone();
                            origin.target =
                                parent.target.followed_by(std::slice::from_ref(&element));
                            elements.push(origin);
                        }
                    }
                }
                elements
            }
            Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                // An element behind a tied pointer is the type's `[*]` where it declares
                // `tie [*] = m_data[*]`; its address stays valid as long as the storage.
                let elements: Vec<Origin> = targets
                    .iter()
                    .map(|o| {
                        let storage = o.target.steps.last() == Some(&Step::Storage);
                        let mut e = o.field(Step::Elements);
                        if storage {
                            e.tie = o.tie.clone();
                        }
                        self.canonical(e)
                    })
                    .collect();
                if elements.iter().any(|o| o.target.steps.contains(&Step::Storage)) {
                    self.incomplete(span, "the type declares no `tie [*]` for this pointer");
                } else if targets.iter().any(|o| o.target.steps.last() == Some(&Step::Storage)) {
                    // Uses are followed through `[*]` all the same; only the summary is not
                    // held to the clause. std's clauses over raw storage are written by hand
                    // and trusted (§6.7): a move from one slot of `[*]` to another, or into a
                    // fresh buffer that becomes `m_data`, would read as killing `self[*]`.
                    // deferred: T-0116 checks these clauses in debug builds instead.
                    self.incomplete(span, "a body over a tied pointer's elements is trusted");
                }
                elements
            }
            ty => {
                // `s[0]` is the first of a slice, which is any element of what it is a slice of,
                // unless it is known to start where that does.
                let slice = matches!(ty, Ty::Slice { .. } | Ty::ConstSlice(_));
                let at = |o: &Origin| {
                    let known = !(slice && (o.shifted || o.broad));
                    let mut e = o.field(if known { element.clone() } else { Step::Elements });
                    // A slice of a list is of its storage, and the element in it is the list's
                    // own, `xs[0]`: replacing one ends the views got by either (T-1138).
                    if slice && o.target.steps.last() == Some(&Step::Storage) {
                        // It lives as long as the storage, which is said as it is through the
                        // list's own `[]`: `xs@items[*]` is spelt `xs[*]` where a field that keeps
                        // it is read, which a push does not end (T-1351).
                        e.tie = o.tie.clone();
                        let mut whole = self.canonical(o.field(Step::Elements)).target;
                        if whole.steps.last() == Some(&Step::Elements)
                            && whole != e.target.unkeyed()
                        {
                            if known {
                                whole.steps.pop();
                                whole.steps.push(element.clone());
                            }
                            e.target = whole;
                        }
                    }
                    e
                };
                targets.iter().map(at).collect()
            }
        }
    }

    /// The container a `for` walks through `Iterable::iter` or `IterableMut::iter_mut`, the
    /// call the checker writes for `for e in xs` (spec §10.4); `None` for anything else.
    pub(super) fn iterated_container(&self, subject: ExprId) -> Option<ExprId> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, owner, name, .. }, args } =
            &self.body.expr(subject).kind
        else {
            return None;
        };
        let walks = [("Iterable", "iter"), ("IterableMut", "iter_mut")]
            .iter()
            .any(|(t, m)| name == m && self.table.prelude_trait_named(t) == Some(*owner));
        (walks && args.is_empty()).then_some(*recv)
    }

    /// What a `for` over a view struct walks (spec §6.7, D-0093, T-0206): the memory the
    /// struct views, read from the local holding it or, for a temporary such as `one(xs)`,
    /// from what the expression carries. `None` for anything else, or a view not known. With
    /// `refers`, a name of the loop refers to a view kept in what is walked, `&mut x` in
    /// `m.values_mut()` for a map of slices, so `m` itself is among them: what is written
    /// through the name is kept there (T-1143).
    pub(super) fn iterated_view(
        &self,
        subject: ExprId,
        value: &Value,
        refers: bool,
    ) -> Option<Vec<Origin>> {
        if !self.table.placed_as_view(self.body.ty(subject).peeled()) || value.unknown {
            return None;
        }
        let mut viewed: Vec<Origin> = Vec::new();
        // Whether some input was a local view of nothing that dies, a `&str` given a literal:
        // the words of `t.split_whitespace()` are in the literal, which no place names
        // (spec §6.7, T-0580).
        let mut of_static = false;
        for origin in value.places.iter().chain(&value.pointed()) {
            let held = match self.what_it_views(origin, self.body.ty(subject)) {
                Some(mut held) => {
                    if refers {
                        held.insert(0, origin.clone());
                    }
                    held
                }
                None if origin.target.steps.is_empty() && self.views_only_statics(origin) => {
                    // Nothing kept there yet, but what is written through the name will be.
                    if !refers {
                        of_static = true;
                        continue;
                    }
                    vec![origin.clone()]
                }
                // A view parameter stands for what it views, the caller's (D-0093): its
                // elements are named under it, as a reference parameter's are.
                None if origin.target.steps.is_empty()
                    && self.body.params.contains(&origin.target.local) =>
                {
                    vec![origin.clone()]
                }
                // A local view struct whose views are not known: nothing to follow.
                None if origin.target.steps.is_empty()
                    && self.table.placed_as_view(
                        crate::ties::local_ty(self.body, self.table, origin.target.local).peeled(),
                    ) =>
                {
                    return None
                }
                None => vec![origin.clone()],
            };
            // Read through a reference, `xs: &mut &[]T`, it may be one this body put there (T-1395).
            let mut held = held;
            if self.follows_views()
                && self.is_param(origin.target.local)
                && matches!(self.body.ty(subject), Ty::Ref { .. })
            {
                held.extend(self.contents(origin.target.local));
            }
            for mut o in held {
                // What it gives may be a slice of any part, `for row in xs.chunks(2)`.
                o.shifted = true;
                if !viewed.contains(&o) {
                    viewed.push(o);
                }
            }
        }
        (!viewed.is_empty() || of_static).then_some(viewed)
    }

    /// Whether `origin` is a local view that holds exactly nothing that dies: a `&str` local
    /// given a literal, whose value is known and views no place.
    fn views_only_statics(&self, origin: &Origin) -> bool {
        let local = origin.target.local;
        self.table.placed_as_view(crate::ties::local_ty(self.body, self.table, local).peeled())
            && self
                .state
                .get(&local)
                .is_some_and(|v| v.exact && !v.unknown && v.points_nowhere() && v.places.is_empty())
    }

    /// Where each element of the container `base` denotes is, as a loop over it sees them.
    /// Through `Index` they are what `&xs[i]` points into, slot and owned memory apart;
    /// a type that can only be iterated has its elements named whole at `[*]` (§6.7), so
    /// any kill under the container ends them.
    pub(super) fn iterated_origins(
        &mut self,
        base: ExprId,
        value: &Value,
        span: Span,
    ) -> Vec<Origin> {
        if index_signature(self.body.ty(base), self.table, self.res).is_some() {
            return self.index_origins(base, value, span);
        }
        self.targets(base, value)
            .iter()
            .map(|o| {
                if o.anywhere() {
                    return o.clone();
                }
                Origin {
                    target: o.target.followed_by(&[Step::Elements]),
                    tie: o.target.clone(),
                    broad: true,
                    payload: None,
                    dead: o.dead.clone(),
                    unsaid: None,
                    lender: false,
                    shifted: false,
                    twice: o.twice,
                }
            })
            .collect()
    }
}
