//! `for`: what is iterated, and what each pass binds (spec §10.4).

use super::*;

/// What one pass of a `for` hands to its bindings (spec §10.4).
pub(super) enum ForItem {
    /// A value with no home: a range's number, what a consuming loop moves out, an
    /// iterator's `get` that returns by value. Only `e` can take it.
    Value(Ty),
    /// An element that lives somewhere — in an array, a slice, or behind the reference an
    /// iterator returns. `e` copies it, `&e` refers to it, `&mut e` also writes it.
    Place { ty: Ty, writable: bool },
}

impl Body<'_, '_> {
    pub(super) fn for_stmt(&mut self, f: &ForStmt) -> hir::StmtKind {
        // `for i, e in xs.indexed()`: the adapter is the loop's, not a method on `xs`, so
        // `xs` is what is iterated. A type with a real `indexed` method of its own keeps it.
        let at_most = self.parallel_at_most(f.at_most.as_deref());
        let mut subject_ast = &f.iter;
        let mut indexed = false;
        if let ExprKind::Call { callee, args } = &f.iter.kind {
            if let ExprKind::Field { base, name, .. } = &callee.kind {
                if name.name == "indexed"
                    && args.is_empty()
                    && !self.has_own_method(base, "indexed")
                {
                    subject_ast = base;
                    indexed = true;
                }
            }
        }
        // `for e in move(xs)` was the consuming loop; it is `for e in xs` now (D-0106).
        if let ExprKind::Move(inner) = &subject_ast.kind {
            self.move_removed(subject_ast, inner);
            subject_ast = inner;
        }

        let reached_into = std::mem::replace(&mut self.reaching_into, true);
        // `for i in 5..` counts up until the body leaves. Not through `indexed()`, which holds
        // the range as a value, nor in a `parallel for`, whose passes are counted out first.
        let endless = (!indexed && f.parallel.is_none()).then_some(subject_ast.span);
        let endless = std::mem::replace(&mut self.endless_head, endless);
        let mut subject = self.expr(subject_ast, None);
        // An element that is a reference, by a reference: `let z = &mut arrays[0]`, `for &x in z`.
        subject = self.read_to_one(subject_ast.span, subject);
        self.endless_head = endless;
        self.reaching_into = reached_into;
        // Nothing to go over ever comes, so no pass runs: `for x in panic!(…)`.
        if matches!(subject.ty, Ty::Never) {
            return hir::StmtKind::Expr(subject.id);
        }
        // Each pass reads through the pointer, whatever it points at gives (§5.2, T-1401).
        if let Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } = subject.ty.peeled_refs() {
            if inner.element().is_some() || matches!(**inner, Ty::Named { .. } | Ty::Range(_)) {
                self.require_unsafe(subject_ast.span, "going over what a `^T` points at");
            }
        }
        // A loop that binds each element of an array it owns by value, when the elements
        // are not plain, takes them out of it: the array is moved into the loop, as any
        // value is that is used by value (D-0106). Anywhere else such a binding would be a
        // copy, which `bind_for` refuses.
        let consuming = f.bindings.iter().all(|b| b.mode == BindMode::Value)
            && matches!(self.subst(&subject.ty), Ty::Array { elem, .. }
                if !elem.is_wildcard() && !self.cx.table.plain(&elem))
            && self.owned_place(subject.id);
        if consuming && indexed {
            self.cx.error_help(
                codes::CODEGEN_UNSUPPORTED,
                f.iter.span,
                "a consuming loop with `.indexed()` is not supported yet",
                "a consuming loop with a pass count",
                "count the passes yourself, or iterate by reference with `&e` — see the \
                 deferral register in docs/tasks/",
            );
        }
        if let (true, Some(all)) = (consuming, &f.into) {
            self.cx.error_help(
                codes::CODEGEN_UNSUPPORTED,
                f.iter.span,
                "a consuming loop with `into` is not supported yet",
                "its elements are moved out",
                format!(
                    "loop by reference, with `&e` or `&mut e`, and take what `{}` keeps of each with \
                     `take(&mut e.name)` or `.clone()` (spec §10.4, §22.3)",
                    self.name_of_into(all)
                ),
            );
        }
        let mut asked = match &f.into {
            Some(all) if !consuming => self.gather_asked(all),
            _ => None,
        };
        if let Some(asked) = &mut asked {
            subject = self.gather_keeps(f, asked, subject);
        }
        // What a `parallel for` iterates, before it is an iterator, as a place: what its passes
        // write if they write their elements.
        let container = self.field_path(subject.id);
        // A container is looped over through the iterator it hands out (spec §10.4, 18.51).
        if !consuming {
            let writes = f.bindings.iter().any(|b| b.mode == BindMode::RefMut);
            if let Some(iter) = self.container_iterator(subject_ast, &subject, writes) {
                subject = iter;
            }
        }
        if let Some(at) = f.parallel {
            self.parallel_subject(at, subject.id);
        }
        let at_most = at_most.map(|(n, before)| {
            self.parallel_before = Some(before);
            n
        });
        let first = self.hir.local_count();
        let before = self.parallel_before.take();
        if f.into.is_some() {
            self.push();
        }
        let into = f.into.as_deref().zip(asked).and_then(|(all, asked)| {
            let writes = f.bindings.iter().any(|b| b.mode == BindMode::RefMut);
            let at = Checked { ty: subject.ty.clone(), id: subject.id };
            self.gather_begins(f, all, asked, at, writes, at_most)
        });
        let into = into.map(|(into, ty)| {
            subject = Checked { ty, id: into.walked };
            into
        });
        if let (Some(all), None) = (&f.into, &into) {
            // Said to be wrong, and the body is not told of it again.
            self.gather_named(all, Ty::Error);
        }
        let item = self.for_item(subject_ast, &subject.ty, consuming);
        let held_twice = f.parallel.is_some_and(|at| self.parallel_held(&item, at));

        self.push();
        // What the body makes from here on is a pass's own; anything before is shared by
        // every pass (spec §22.3).
        let pass = parallel_for::ParallelLoop {
            first_local: match (&into, &f.into) {
                (Some(into), _) => into.first_local,
                (None, Some(_)) => first,
                (None, None) => self.hir.local_count(),
            },
            first_expr: self.hir.expr_count(),
            closures: self.closure_frames.len(),
        };
        let (shape, bindings) = if indexed {
            (hir::ForShape::Indexed, self.bind_indexed(f, item))
        } else if f.bindings.len() > 1 {
            // Taking a tuple apart moves its parts out of the array as one name moves the whole.
            let shape = if consuming { hir::ForShape::Consuming } else { hir::ForShape::Tuple };
            (shape, self.bind_tuple(f, item))
        } else {
            let b = &f.bindings[0];
            let shape = if consuming { hir::ForShape::Consuming } else { hir::ForShape::Single };
            let local = self.bind_for(b, &item);
            // `for t in 1..20`: `t` is `i32` because nothing typed the range (§2.5, T-0475).
            if let (Some(local), PatKind::Ident(name), ExprKind::Range { start, end, .. }) =
                (local, &b.pat.kind, &subject_ast.kind)
            {
                let (s, e) = (
                    start.as_deref().map(|x| self.untyped_int(x)),
                    end.as_deref().map(|x| self.untyped_int(x)),
                );
                let first = match (s, e) {
                    (Some(Some(s)), Some(Some(_)) | None) => Some(s),
                    (None, Some(Some(e))) => Some(e),
                    _ => None,
                };
                if let Some(lit) = first.filter(|_| b.mode == BindMode::Value) {
                    let at = Span { start: lit.end, end: lit.end };
                    let t = self.hir.local_ty(local).clone();
                    self.note_literal_typed(local, &name.name, subject_ast.span, at, true, &t);
                }
            }
            (shape, vec![local])
        };
        let parallel = f.parallel.is_some();
        if parallel {
            if !held_twice {
                self.parallel_elements(&bindings, f.parallel.unwrap_or(f.span));
            }
            self.parallel_loops.push(pass);
        }
        let (body, label, _) = self.loop_body(f.label.as_ref(), |b| {
            if let Some(frame) = b.loops.last_mut() {
                frame.parallel = parallel;
            }
            b.block(&f.body, None).id
        });
        if parallel {
            self.parallel_loops.pop();
            let writes = bindings
                .iter()
                .flatten()
                .any(|l| matches!(self.hir.local_ty(*l), Ty::Ref { mutable: true, .. }));
            self.parallel_body(pass, container.filter(|_| writes));
        }
        self.pop();
        if f.into.is_some() {
            self.pop();
        }
        self.parallel_before = before;
        let one_of = into.as_ref().map(|i| i.one_of);
        let at_most = at_most.filter(|_| into.is_none());
        let (shape, subject) = (shape, subject.id);
        let inner =
            hir::StmtKind::For { bindings, subject, body, shape, label, parallel, at_most, one_of };
        match into {
            Some(into) => self.gather_ends(f, into, inner),
            None => inner,
        }
    }

    /// Is the node a place this function owns — a local, a by-value parameter, or a field of
    /// either reached without a pointer — so that a value may be moved out of it (spec §6.4)?
    /// `self` is a receiver, not owned.
    fn owned_place(&self, id: hir::ExprId) -> bool {
        match self.hir.kind(id) {
            hir::ExprKind::Local(l) => self.hir.local_name(*l) != "self",
            hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                !matches!(self.hir.ty(*base), Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. })
                    && self.owned_place(*base)
            }
            _ => false,
        }
    }

    /// Is the node a `Self` in a trait's default body, `self` or any other? There `Self` is
    /// spelled as the trait, so its type names the trait without being a trait object.
    pub(super) fn is_own_self(&self, id: hir::ExprId) -> bool {
        self.hir.ty(id).peeled().is_own_self()
    }

    /// `list.iter()`, or `list.iter_mut()` when a binding writes: the iterator a `for` walks
    /// when its subject is a container rather than an iterator (spec §10.4, 18.51). `None`
    /// for what `for` already walks itself — a range, an array or slice, an `Iterate` — and
    /// for what is not a container at all, which `for_item` then reports.
    pub(super) fn container_iterator(
        &mut self,
        ast: &Expr,
        subject: &Checked,
        writes: bool,
    ) -> Option<Checked> {
        let ty = self.subst(&subject.ty);
        let peeled = ty.peeled().clone();
        // A `C: Iterable` is looped over like a concrete container: its `iter()` hands out a
        // `C::Iter`, whose `Item` is the loop's element (spec §8.5, §10.4).
        if ty.is_wildcard() || matches!(peeled, Ty::Range(_)) || ty.element().is_some() {
            return None;
        }
        let iterate = self.cx.prelude_trait("Iterate")?;
        let as_iterate = TraitRef { trait_sym: iterate, args: Vec::new(), span: ast.span };
        if self.satisfies(&peeled, &as_iterate) {
            return None;
        }
        let (trait_name, method) =
            if writes { ("IterableMut", "iter_mut") } else { ("Iterable", "iter") };
        let trait_sym = self.cx.prelude_trait(trait_name)?;
        let r = TraitRef { trait_sym, args: Vec::new(), span: ast.span };
        if !self.satisfies(&peeled, &r) {
            // Readable but not writable: say that, rather than "cannot be iterated".
            let readable = self.cx.prelude_trait("Iterable").is_some_and(|t| {
                self.satisfies(
                    &peeled,
                    &TraitRef { trait_sym: t, args: Vec::new(), span: ast.span },
                )
            });
            if writes && readable {
                let n = self.cx.name_of(&peeled);
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    ast.span,
                    format!("`{n}` can be looped over, but not written through"),
                    "implements `Iterable`, not `IterableMut`",
                    "bind each element with `&e` to read it, or implement `IterableMut` \
                     (spec §10.4)",
                );
                return Some(Checked { ty: Ty::Error, id: subject.id });
            }
            return None;
        }
        let sig = self.cx.table.trait_method(&r, &peeled, method)?;
        if writes {
            let writable = match &subject.ty {
                Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => {
                    *mutable
                }
                _ => self.place_mutability(ast).unwrap_or(true),
            };
            if !writable {
                // Said as the loop, not as the `iter_mut` call the loop stands for.
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    ast.span,
                    "cannot refer to these elements with `&mut`",
                    "the container is read-only here",
                    "declare it `let mut`, or pass it as `&mut` (spec §10.4)",
                );
            }
        }
        let ret = self.subst(&sig.ret);
        let callee = hir::Callee::Method {
            recv: subject.id,
            owner: trait_sym,
            name: method.to_owned(),
            method_args: Vec::new(),
        };
        Some(self.hir.expr(ast.span, ret, hir::ExprKind::Call { callee, args: Vec::new() }))
    }

    /// Does `base`'s type declare a method called `name` itself?
    pub(super) fn has_own_method(&mut self, base: &Expr, name: &str) -> bool {
        let ty = self.expr_quiet(base);
        match ty.peeled() {
            Ty::Named { sym, .. } => {
                self.cx.table.methods_sig(*sym).is_some_and(|s| s.methods.contains_key(name))
            }
            _ => false,
        }
    }

    /// What one pass of `for` over `ty` yields.
    fn for_item(&mut self, subject: &Expr, ty: &Ty, consuming: bool) -> ForItem {
        if let Ty::Range(elem) = ty.peeled() {
            return ForItem::Value((**elem).clone());
        }
        if let Some(elem) = ty.element() {
            let elem = elem.clone();
            if consuming {
                return ForItem::Value(elem);
            }
            let writable = self.sequence_writable(subject, ty);
            return ForItem::Place { ty: elem, writable };
        }
        match self.iterate_item(ty, subject.span) {
            // An iterator that hands out references yields places; one that hands out
            // values yields values (spec §8.5).
            Some(Ty::Ref { mutable, inner }) => {
                ForItem::Place { ty: (*inner).clone(), writable: mutable }
            }
            Some(item) => ForItem::Value(item),
            None => {
                if !ty.mentions_error() && !ty.is_wildcard() {
                    let t = self.cx.name_of(ty);
                    self.cx.error_help(
                        codes::TYPE_MISMATCH,
                        subject.span,
                        format!("`{t}` cannot be iterated"),
                        "not iterable",
                        "`for` works over ranges, arrays, slices, and any type that implements \
                         `Iterate` (spec §8.5, §10.4)",
                    );
                }
                ForItem::Value(Ty::Error)
            }
        }
    }

    /// May the elements of this array or slice be written? A slice says so in its type; an
    /// array is written as its binding allows, or as the reference or pointer it is behind.
    fn sequence_writable(&mut self, subject: &Expr, ty: &Ty) -> bool {
        match ty {
            Ty::Slice { mutable, .. } => *mutable,
            Ty::Ref { mutable, inner }
            | Ty::Ptr { mutable, inner }
            | Ty::OwnPtr { mutable, inner } => {
                *mutable
                    && match &**inner {
                        Ty::Slice { mutable, .. } => *mutable,
                        _ => true,
                    }
            }
            Ty::Array { .. } => self.place_mutability(subject) == Some(true),
            _ => false,
        }
    }

    /// "refer to it with `&name`" as an edit on the diagnostic just reported (T-0073): a
    /// suggestion, since `name.clone()` is the other answer the help gives. Only where the
    /// name is written in this file, which a binding a macro wrote is not (§12).
    /// The type a `let` with no type of its own takes from `init`, checked as `c`. An
    /// element read by indexing a type with `Index`, `let x = xs[i]`, is the element's value,
    /// as an array's is: plain data is copied, as `let x: T = xs[i]` copies it, and anything
    /// else is refused, as a `for` binding is (DZ0403), with `&xs[i]` offered (spec §6.3,
    /// §11.2, D-0140). Everything else takes its own type.
    pub(super) fn element_read(&mut self, init: &Expr, pat: &Pat, c: &Checked) -> Ty {
        let n = match &pat.kind {
            PatKind::Ident(i) => i.name.clone(),
            _ => "x".to_owned(),
        };
        match self.read_element(init, c, &format!("`{n}`")) {
            Some(t) if !matches!(t, Ty::Error) => t,
            _ => c.ty.defaulted(),
        }
    }

    /// The element's value when `init`, checked as `c`, reads one by indexing a type with
    /// `Index`: the element's type for plain data, and for anything else DZ0402, said of
    /// `who`, and `Ty::Error`: an element is not the function's to reset, as an array's or a
    /// slice's is not (spec §6.4, T-0589). `None` for anything that is not such a read. A `let` with no
    /// type takes it (D-0140), and so does an `if` or `switch` arm whose value nothing gives
    /// a type, so `if k { xs[0] } else { 4 }` is the element, as over an array (T-0493).
    pub(super) fn read_element(&mut self, init: &Expr, c: &Checked, who: &str) -> Option<Ty> {
        let element = self.indexed_element(init, c)?;
        if element.is_wildcard() || self.cx.table.plain(&element) {
            return Some(element);
        }
        let t = self.cx.name_of(&element);
        let mut d = Diagnostic::error(
            codes::MOVE_OUT_OF_BORROW,
            format!(
                "{who} would move a `{t}` out of an element, which is not the function's to reset"
            ),
        )
        .at(self.cx.file, init.span, "the element belongs to the container")
        .with_help(
            "a value is moved only out of something the function owns, since the source is \
             reset to its defaults (spec §6.4): refer to the element with `&`, or `&mut` to \
             change it, write `.clone()` where a copy is wanted, or `take(&mut …)` to move it \
             out and leave its defaults",
        );
        if let Some(file) = self.cx.map.try_get(self.cx.file) {
            let s = init.span;
            if file.text().get(s.start as usize..s.end as usize).is_some() {
                let edit = dz_diag::Edit {
                    file: self.cx.file,
                    span: Span::new(s.start as usize, s.start as usize),
                    text: "&".to_owned(),
                };
                d = d.with_suggestion("refer to it with `&`", vec![edit]);
            }
        }
        self.cx.diags.push(d);
        Some(Ty::Error)
    }

    /// The type of the element `init`, checked as `c`, reads by indexing a type with `Index`,
    /// which hands back a reference to it.
    fn indexed_element(&self, init: &Expr, c: &Checked) -> Option<Ty> {
        let indexed = matches!(&init.kind, ExprKind::Index { index, .. }
            if !matches!(index.kind, ExprKind::Range { .. }));
        let through_index = matches!(self.hir.kind(c.id),
            hir::ExprKind::Call { callee: hir::Callee::Method { name, .. }, .. }
                if name == "index" || name == "index_mut");
        match &c.ty {
            Ty::Ref { inner, .. } if indexed && through_index => Some((**inner).clone()),
            _ => None,
        }
    }

    /// `words[1]` of a `List<&str>` with no type wanted of it, as what it is: the `&str` that is
    /// in the list, which points where it did, not a reference into the list (spec §6.7,
    /// T-0915). Written into the tree, as a wanted type writes it, for the ties check to read.
    pub(super) fn view_read_out(&mut self, init: &Expr, c: Checked) -> Checked {
        match self.indexed_element(init, &c) {
            Some(t) if self.cx.table.stored_as_view(&t) && self.cx.table.plain(&t) => {
                self.hir.expr(init.span, t, hir::ExprKind::Deref(c.id))
            }
            _ => c,
        }
    }

    /// A part of a tuple or an array literal that nothing gives a type, checked as `c`: an
    /// element read by indexing is its value, as `let x = xs[i]` is, so `(xs[0], xs[1])` holds
    /// two numbers and not two references a later write shows through (spec §11.2, D-0178).
    pub(super) fn part_value(&mut self, part: &Expr, c: Checked) -> Checked {
        match self.read_element(part, &c, "this value") {
            Some(Ty::Error) => self.mk(part, Ty::Error, hir::ExprKind::Error),
            Some(t) => self.hir.expr(part.span, t, hir::ExprKind::Deref(c.id)),
            None => c,
        }
    }

    pub(super) fn suggest_reference(&mut self, name: &Ident) {
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let s = name.span;
        if file.text().get(s.start as usize..s.end as usize) != Some(name.name.as_str()) {
            return;
        }
        let edit = dz_diag::Edit {
            file: self.cx.file,
            span: Span::new(s.start as usize, s.start as usize),
            text: "&".to_owned(),
        };
        if let Some(d) = self.cx.diags.iter_mut().last() {
            d.fix = Some(dz_diag::Fix {
                title: format!("refer to it with `&{}`", name.name),
                edits: vec![edit],
                certain: false,
                revises_fix: false,
            });
        }
    }

    /// One binding of a `for`: `e` copies what it names, `&e` refers to it, `&mut e` refers
    /// to it and may write (spec §10.4).
    fn bind_for(&mut self, b: &ForBinding, item: &ForItem) -> Option<LocalId> {
        let name = match &b.pat.kind {
            PatKind::Ident(i) => Some(i),
            PatKind::Wild => None,
            PatKind::Tuple(_) => {
                self.cx.error_help(
                    codes::BAD_BINDING,
                    b.pat.span,
                    "a `for` names the parts of a tuple element without parentheses",
                    "parenthesised",
                    "write `for a, b in xs` (spec §10.4)",
                );
                return None;
            }
            PatKind::Error => return None,
        };
        let ty = match (b.mode, item) {
            (BindMode::Value, ForItem::Value(t)) => t.clone(),
            (BindMode::Value, ForItem::Place { ty, .. }) => {
                // A value that is not plain is copied only by `.clone()`, never by a
                // binding; an array the function owns is consumed instead (D-0106).
                // `_` binds nothing, so it copies nothing.
                if name.is_some() && !ty.is_wildcard() && !self.cx.table.plain(ty) {
                    let t = self.cx.name_of(ty);
                    let n = name.map_or("e".to_owned(), |i| i.name.clone());
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        b.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of each element",
                        format!(
                            "refer to each element with `&{n}`, and write `{n}.clone()` where a \
                             copy is wanted (spec §6.3, §10.4, D-0106)"
                        ),
                    );
                    if let Some(i) = name {
                        self.suggest_reference(i);
                    }
                    Ty::Error
                } else {
                    ty.clone()
                }
            }
            (BindMode::Ref | BindMode::RefMut, ForItem::Value(t)) => {
                if !t.is_wildcard() {
                    let shown = self.cx.name_of(t);
                    let n = name.map_or("e".to_owned(), |i| i.name.clone());
                    self.cx.error_help(
                        codes::BAD_BINDING,
                        b.span,
                        format!(
                            "each pass yields a value of type `{shown}`, with nothing to refer to"
                        ),
                        format!("`{}` needs a place", b.mode.prefix().trim_end()),
                        format!(
                            "write `{n}`: a range, a consuming loop and an iterator whose `get` \
                             returns a value all hand out values (spec §10.4)"
                        ),
                    );
                    Ty::Error
                } else {
                    // The element was already reported; bind as asked, so writes in the body
                    // are not reported a second time (invariant 6).
                    Ty::reference(b.mode == BindMode::RefMut, Ty::Error)
                }
            }
            (BindMode::Ref, ForItem::Place { ty, .. }) => Ty::reference(false, ty.clone()),
            (BindMode::RefMut, ForItem::Place { ty, writable: true }) => {
                Ty::reference(true, ty.clone())
            }
            (BindMode::RefMut, ForItem::Place { ty, writable: false }) => {
                if !ty.is_wildcard() {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        b.span,
                        "cannot refer to these elements with `&mut`",
                        "the sequence is read-only here",
                        "declare it `let mut`, pass it as `&mut` or `[]mut T`, or use an \
                         iterator whose `get` returns `&mut` (spec §10.4)",
                    );
                }
                // Bound as asked, so the writes in the body are not each reported again:
                // the mistake is here, once (invariant 6).
                Ty::reference(true, ty.clone())
            }
        };
        name.map(|i| self.bind(&i.name, ty, false, LocalKind::Binding, b.pat.span))
    }

    /// `for a, b, c in xs`: one binding per part of a tuple element (spec §10.4). A part
    /// that is itself a reference — an ECS query's `(Entity, &Button, &mut State)` — is a
    /// place of its own; the rest are places only if the tuple is.
    fn bind_tuple(&mut self, f: &ForStmt, item: ForItem) -> Vec<Option<LocalId>> {
        let (tuple, writable) = match &item {
            ForItem::Value(t) => (t.clone(), None),
            ForItem::Place { ty, writable } => (ty.clone(), Some(*writable)),
        };
        let parts = match &tuple {
            Ty::Tuple(parts) if parts.len() == f.bindings.len() => parts.clone(),
            other => {
                if !other.is_wildcard() {
                    let shown = self.cx.name_of(other);
                    let n = f.bindings.len();
                    let (label, help) = match other {
                        Ty::Tuple(parts) => (
                            format!("{n} names for {} parts", parts.len()),
                            format!("name each part once: the element is `{shown}` (spec §10.4)"),
                        ),
                        _ => (
                            "not a tuple".to_owned(),
                            "several names take apart a tuple element; for a pass count write \
                             `for i, e in xs.indexed()` (spec §10.4)"
                                .to_owned(),
                        ),
                    };
                    let span = f.bindings[0].span.to(f.bindings[n - 1].span);
                    self.cx.error_help(
                        codes::BAD_BINDING,
                        span,
                        format!("cannot take a `{shown}` apart into {n} names"),
                        label,
                        help,
                    );
                }
                return f
                    .bindings
                    .iter()
                    .map(|b| self.bind_for(b, &ForItem::Value(Ty::Error)))
                    .collect();
            }
        };
        f.bindings
            .iter()
            .zip(parts)
            .map(|(b, part)| {
                let part_item = match (part, writable) {
                    (Ty::Ref { mutable, inner }, _) => {
                        ForItem::Place { ty: (*inner).clone(), writable: mutable }
                    }
                    (t, Some(w)) => ForItem::Place { ty: t, writable: w },
                    (t, None) => ForItem::Value(t),
                };
                self.bind_for(b, &part_item)
            })
            .collect()
    }

    /// `for i, e in xs.indexed()`: a pass count, then the element (spec §10.4).
    fn bind_indexed(&mut self, f: &ForStmt, item: ForItem) -> Vec<Option<LocalId>> {
        if f.bindings.len() != 2 {
            let n = f.bindings.len();
            let span = f.bindings[0].span.to(f.bindings[n - 1].span);
            self.cx.error_help(
                codes::BAD_BINDING,
                span,
                format!("`indexed()` yields a pass count and an element, but {n} names are given"),
                "expected two names",
                "write `for i, e in xs.indexed()` (spec §10.4)",
            );
            return f
                .bindings
                .iter()
                .map(|b| self.bind_for(b, &ForItem::Value(Ty::Error)))
                .collect();
        }
        let counter = &f.bindings[0];
        if counter.mode != BindMode::Value {
            self.cx.error_help(
                codes::BAD_BINDING,
                counter.span,
                "the pass count is a value",
                "nothing to refer to",
                "write the counter without `&` (spec §10.4)",
            );
        }
        let count = self.bind_for(
            &ForBinding { mode: BindMode::Value, ..counter.clone() },
            &ForItem::Value(Ty::Int(IntTy::Usize)),
        );
        vec![count, self.bind_for(&f.bindings[1], &item)]
    }

    /// What `for x in it` binds `x` to when `it` implements the prelude's `Iterate`: the
    /// implementer's chosen `Item`, read off `get` (spec §8.5, §10.4). `None` when the type
    /// does not implement it at all.
    fn iterate_item(&mut self, t: &Ty, span: Span) -> Option<Ty> {
        let t = self.subst(t);
        let iterate = self.cx.prelude_trait("Iterate")?;
        let r = TraitRef { trait_sym: iterate, args: Vec::new(), span };
        if !self.satisfies(&t, &r) {
            return None;
        }
        // Through a bound, `T: Iterate`, this is the projection `T::Item`, which
        // monomorphization replaces with the implementer's choice (spec §8.5).
        let sig = self.cx.table.trait_method(&r, &t, "get")?;
        Some(sig.ret)
    }
}
