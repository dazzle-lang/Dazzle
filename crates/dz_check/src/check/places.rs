//! Whether a place may be written, and how to say why it may not (spec §6.2).

use super::*;

/// The help for writing `self` or a field of it in a method that takes `&self` (spec §7.3).
const SELF_FIELD_HELP: &str = "this method takes `&self`, so it reads `self` and its fields: make \
     it take `&mut self` to change them (spec §7.3)";

impl Body<'_, '_> {
    /// What cannot be written, at `span`, reached through `place`. Every such write in a body is
    /// mended in one place, where the variable, the parameter or the method's `self` that
    /// `place` begins with is declared, so where the help names it, it is said for the first
    /// alone (T-1244).
    fn not_writable(&mut self, place: &Expr, span: Span, msg: String, label: &str, help: String) {
        let mut root = place;
        while let ExprKind::Field { base, .. } | ExprKind::Index { base, .. } = &root.kind {
            root = base;
        }
        let root = match &root.kind {
            _ if help == SELF_FIELD_HELP => Some("self"),
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = p.segments[0].name.name.as_str();
                help.contains(&format!("{name}`")).then_some(name)
            }
            _ => None,
        };
        if let Some((at, Slot::Local(id))) = root.and_then(|name| self.slot_of(name)) {
            let id = (at, id);
            // What a quiet check said was taken back, so it is looked for, not remembered alone.
            let said = [format!("help: {help}")];
            let again = self.read_only_said.iter().any(|(l, at)| {
                *l == id
                    && self.cx.diags.iter().skip(self.diags_from).any(|d| {
                        d.code == Some(codes::NOT_MUTABLE)
                            && d.notes == said
                            && d.primary_span().is_some_and(|(_, s)| s == *at)
                    })
            });
            if again {
                return;
            }
            self.read_only_said.push((id, span));
        }
        self.cx.error_help(codes::NOT_MUTABLE, span, msg, label, help);
    }

    /// How `local`, a `&` made by `init`, would be a `&mut`: `&level` and `level or return` are,
    /// where `level` is declared `let mut` (T-1245). Of any other `init`, nothing.
    pub(super) fn lent_by(&self, local: LocalId, init: &Expr) -> Option<String> {
        if !matches!(self.hir.local_ty(local), Ty::Ref { mutable: false, .. }) {
            return None;
        }
        let name = |e: &Expr| match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = p.segments[0].name.name.clone();
                let (at, slot) = self.slot_of(&name)?;
                matches!(slot, Slot::Local(id) if self.body_at(at).local_kind(id) == LocalKind::Let)
                    .then_some(name)
            }
            _ => None,
        };
        match &init.kind {
            ExprKind::Ref { mutable: false, expr } => {
                let of = name(expr)?;
                Some(format!("write `&mut {of}` there, of a `let mut {of}` (spec §5.2)"))
            }
            ExprKind::Or { expr, .. } => {
                let of = name(expr)?;
                let ty = self.local(&of).map(|l| l.ty.clone())?;
                (!matches!(ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. })).then(|| {
                    format!("an `or` gives a `&mut` where `{of}` is declared `let mut {of}` (spec §14.5)")
                })
            }
            _ => None,
        }
    }

    /// `at = next`, both a `&Node`: a reference is not pointed elsewhere, so what the assignment
    /// would do is write through it, and that is not what was meant (spec §5.2, T-1245). Through a
    /// `&mut` that is a copy of what is plain, and of anything else a move out of a reference, which
    /// is refused whatever is done: `at = &mut b.left` says that it was meant to point (T-1398).
    pub(super) fn points_elsewhere(&mut self, target: &Expr, value: &Expr) -> bool {
        let ExprKind::Path(p) = &target.kind else { return false };
        let [seg] = p.segments.as_slice() else { return false };
        let name = seg.name.name.clone();
        let Some(Local { slot: Slot::Local(_), ty, .. }) = self.local(&name) else { return false };
        let Ty::Ref { mutable, inner } = ty.clone() else { return false };
        let written = matches!(value.kind, ExprKind::Ref { mutable: true, .. });
        if mutable && (!written || inner.is_wildcard() || self.cx.table.plain(&inner)) {
            return false;
        }
        if !matches!(self.expr_quiet(value), Ty::Ref { .. }) {
            return false;
        }
        self.expr(value, None);
        let t = self.cx.name_of(&inner);
        let r = if mutable { "&mut " } else { "&" };
        let new = r.trim_end();
        self.cx.error_help(
            codes::NOT_MUTABLE,
            target.span,
            format!("cannot point `{name}` at another `{t}`"),
            "a reference refers to one thing for as long as it lives",
            format!(
                "for a name that moves from one to the next, declare an optional, `let mut {name}: \
                 ({r}{t})? = …`, which is assigned a new `{new}`, and take the `{new}` out of it with `or` \
                 (spec §5.2, §9.4)"
            ),
        );
        true
    }

    /// `at = next`, a `&Node`, where `at` was made by `let mut at = self`: `self` is the value
    /// (spec §7.3), so `at` is no reference to walk with, and what is wrong is that `let` (T-1389).
    /// `at` has no type from here on, so that no use of it is a second error for the one mistake.
    pub(super) fn walks_from_self(&mut self, target: &Expr, value: &Expr) -> bool {
        let ExprKind::Path(p) = &target.kind else { return false };
        let [seg] = p.segments.as_slice() else { return false };
        let name = seg.name.name.clone();
        let Some(Local { slot: Slot::Local(id), ty, .. }) = self.local(&name) else { return false };
        let (id, ty) = (*id, ty.clone());
        if !self.made_of_self.contains(&(self.at, id)) || self.cx.table.plain(&ty) {
            return false;
        }
        let Ty::Ref { mutable, inner } = self.expr_quiet(value) else { return false };
        if *inner != ty {
            return false;
        }
        self.expr(value, None);
        let t = self.cx.name_of(&ty);
        let r = if mutable { "&mut " } else { "&" };
        let new = r.trim_end();
        let made = self.hir.local_span(id);
        let d = Diagnostic::error(
            codes::TYPE_MISMATCH,
            format!("`{name}` is a `{t}`, and this is a `{r}{t}`"),
        )
        .at(self.cx.file, value.span, format!("this is `{r}{t}`"))
        .with_secondary(self.cx.file, made, "made of `self`, which is the value, not a reference")
        .with_help(format!(
            "to walk from `self`, declare an optional, `let mut {name}: ({r}{t})? = {r}self`, which \
             is assigned a new `{new}`, and take the `{new}` out of it with `or` (spec §5.2, §7.3, §9.4)"
        ));
        self.cx.diags.push(d);
        if let Some(l) = self.scopes.iter_mut().rev().find_map(|s| s.get_mut(&name)) {
            l.ty = Ty::Error;
            self.new_env();
        }
        true
    }

    /// Where `name` is, a name around a closure being where it is out there, with the number of
    /// the body it is in: a local's id means nothing in another ([`OwnLocal`]).
    fn slot_of(&self, name: &str) -> Option<(u32, Slot)> {
        let mut slot = self.local(name)?.slot;
        let mut at = self.at;
        let mut frames = self.closure_frames.iter().rev();
        while let Slot::Capture(k) = slot {
            let frame = frames.next()?;
            slot = frame.sources[k].slot;
            at = frame.at;
        }
        Some((at, slot))
    }

    /// The body numbered `at`: the one being checked, or one it is in.
    fn body_at(&self, at: u32) -> &BodyBuilder {
        self.closure_frames.iter().find(|f| f.at == at).map_or(&self.hir, |f| &f.parent)
    }

    /// `e` as every rule about a member reads it: a field of a C type that its method names
    /// bare, `kind`, is the `self.kind` it stands for, inside a closure too (spec §7.3, §15.2).
    ///
    /// A C type's member may be in a union, be vouched for by a tag, be `const`, be a few bits,
    /// or sit where no reference may point, and each of those rules asks about an
    /// [`ExprKind::Field`]. A bare name was none, and escaped them all (T-1180). So whatever
    /// takes a place apart begins here, and so does [`Self::expr_inner`], which reads one.
    pub(super) fn spelled<'e>(&self, e: &'e Expr) -> Cow<'e, Expr> {
        match self.bare_member(e) {
            Some(member) => Cow::Owned(member),
            None => Cow::Borrowed(e),
        }
    }

    fn bare_member(&self, e: &Expr) -> Option<Expr> {
        let ExprKind::Path(p) = &e.kind else { return None };
        let [seg] = p.segments.as_slice() else { return None };
        if !seg.generics.is_empty() {
            return None;
        }
        let Some((_, Slot::SelfField { .. })) = self.slot_of(&seg.name.name) else { return None };
        let sym = self.local("self")?.ty.peeled().named()?;
        self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.as_ref()?;
        let me = PathSegment {
            span: e.span,
            name: Ident { span: e.span, name: "self".to_owned() },
            generics: Vec::new(),
        };
        let me = ExprKind::Path(Path { span: e.span, segments: vec![me] });
        let base = Box::new(Expr { span: e.span, kind: me });
        let kind = ExprKind::Field { base, name: seg.name.clone(), generics: Vec::new() };
        Some(Expr { span: e.span, kind })
    }

    /// Report if `e` is not something that can be assigned to.
    pub(super) fn require_mutable(&mut self, e: &Expr) {
        self.parallel_write(e);
        if self.refuse_const_member(e) || self.refuse_tagged_write(e) {
            return;
        }
        if let ExprKind::Field { base, .. } = &e.kind {
            if is_source_location(&self.expr_quiet(base)) {
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to a field of a `SourceLocation`",
                    "a location's fields are read-only",
                    "a `SourceLocation` names where code is, a constant of the program: take \
                     another with `#location` (spec §12.7)",
                );
                return;
            }
        }
        match self.place_mutability(e) {
            Some(true) => {}
            Some(false) => {
                let (desc, help) = self.describe_place(e);
                let msg = format!("cannot assign to {desc}");
                self.not_writable(e, e.span, msg, "not mutable", help);
            }
            // `(from, to) = pair()`: where a name was not found, that is the error.
            None if matches!(&e.kind, ExprKind::Tuple(_)) => {
                let ExprKind::Tuple(parts) = &e.kind else { return };
                if parts.iter().any(|p| matches!(self.expr_quiet(p), Ty::Error)) {
                    return;
                }
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to a tuple of variables",
                    "not a place",
                    "take the parts by new names, `let (a, b) = …`, and assign each on a line of \
                     its own (spec §11.1)",
                );
            }
            // `m.get_or_insert(k, 0) += 1`: what the call gives is written by a name (T-1244).
            None if matches!(self.expr_quiet(e), Ty::Ref { mutable: true, .. }) => {
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to this expression",
                    "a `&mut`, and not a variable",
                    "give the `&mut` a name first, `let v = …`, and assign to that, `v = …` or \
                     `v += …` (spec §5.2, §11.1)",
                );
            }
            None => {
                self.cx.error(
                    codes::NOT_MUTABLE,
                    e.span,
                    "cannot assign to this expression",
                    "not a place",
                );
            }
        }
    }

    /// `Some(mutable)` when `e` denotes a place, `None` when it is a value.
    pub(super) fn place_mutability(&mut self, e: &Expr) -> Option<bool> {
        let e = &*self.spelled(e);
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].name.name;
                match self.local(name) {
                    // A `&mut T` cannot be pointed elsewhere, so assigning to one writes
                    // through it — `for &mut e in xs { e += 1 }` (spec §5.2, §10.4).
                    // A view struct's reference field, unqualified, is the same (6.7).
                    Some(Local { ty: Ty::Ref { mutable, .. }, .. }) => Some(*mutable),
                    // A closure writing a name around it captures it as `&mut`, which the
                    // name must allow (spec §7.8).
                    Some(&Local { slot: Slot::Capture(k), mutable, .. }) => {
                        if !self.asking_mutability {
                            self.capture_written(k, e.span);
                        }
                        Some(mutable)
                    }
                    Some(l) => Some(l.mutable),
                    // A `static` is a variable, written inside `unsafe` (§7.7); a
                    // module-level `const` is never assignable.
                    None => Some(self.static_root(e).is_some()),
                }
            }
            ExprKind::Path(_) if self.static_root(e).is_some() => Some(true),
            // Through a pointer, mutability comes from the pointer, not the binding.
            ExprKind::Deref(inner) => match self.expr_quiet(inner) {
                Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => Some(mutable),
                _ => Some(false),
            },
            ExprKind::Field { base, name, .. } => {
                // A view struct's reference field is written through, as the reference
                // allows, whatever holds it (spec 5.2, 6.7).
                let base_ty = self.expr_quiet(base);
                // What a C type's tag vouches for is written in `unsafe` alone (D-0237).
                if self.unsafe_depth == 0
                    && base_ty
                        .peeled()
                        .named()
                        .is_some_and(|s| self.cx.table.tag_vouches_for(s, &name.name))
                {
                    return Some(false);
                }
                if let Ty::Ref { mutable, .. } = self.expr_quiet(e) {
                    // A tuple's `&T` part is replaced when it is assigned (§5.2, T-0916).
                    let replaced = self.writing_part
                        && !mutable
                        && matches!(base_ty.peeled_refs(), Ty::Tuple(_));
                    if !replaced {
                        return Some(mutable);
                    }
                }
                // A location is a constant of the program (spec §12.7).
                if is_source_location(&base_ty) {
                    return Some(false);
                }
                match &base_ty {
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => {
                        Some(writes_through(&base_ty))
                    }
                    _ => self.place_mutability(base),
                }
            }
            ExprKind::Index { base, .. } => {
                // An array's `&T` element is replaced when it is assigned; `&mut h[0]` would be
                // a `&mut T` to what is only lent to be read (§5.2, T-0916).
                if !self.writing_part
                    && matches!(self.expr_quiet(e), Ty::Ref { mutable: false, .. })
                {
                    return Some(false);
                }
                let base_ty = self.expr_quiet(base);
                match &base_ty {
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::Ref { .. } => {
                        Some(writes_through(&base_ty))
                    }
                    // A slice is a view, so its own binding says nothing about its
                    // elements: writability is in the type (spec §5.3, §18.22).
                    Ty::Slice { mutable, .. } => Some(*mutable),
                    // A fixed array *is* the value, so it follows the binding.
                    _ => self.place_mutability(base),
                }
            }
            _ => None,
        }
    }

    /// The help for writing a parameter that is not `mut`: the fix is in the signature, not
    /// in a `let mut` (spec §7.2).
    fn param_write_help(&self, name: &str) -> Option<String> {
        let local = self.local(name)?;
        let Slot::Local(id) = local.slot else { return None };
        // A reference or pointer is made writable by its type, and `self` by `&mut self`;
        // only a parameter taken by value is made writable by `mut`.
        let by_value = name != "self"
            && !matches!(local.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        (by_value && self.hir.local_kind(id) == LocalKind::Param && !local.mutable).then(|| {
            format!(
                "a parameter is written only when it is `mut`: declare it as `mut {name}` in \
                 the signature (spec §7.2)"
            )
        })
    }

    /// The help for writing through a `for` or `case` binding that was not bound to write:
    /// the fix is in the binding, not in a `let mut` (spec §10.3, §10.4).
    fn binding_write_help(&self, name: &str) -> Option<String> {
        if let Some(help) = self.param_write_help(name) {
            return Some(help);
        }
        let local = self.local(name)?;
        let Slot::Local(id) = local.slot else { return None };
        if self.hir.local_kind(id) != LocalKind::Binding {
            return None;
        }
        if self.if_let_bindings.contains(&(self.at, id)) {
            return Some(format!(
                "`{name}` is a copy of the value, or a read-only reference to it; bind it as \
                 `if let &mut {name}` to change the value where it lives (spec §9.4)"
            ));
        }
        Some(match local.ty.peeled() {
            Ty::Variant(..) => format!(
                "`{name}` is a copy of the payload, or a read-only reference to it; bind it as \
                 `&mut {name}` to change the payload itself (spec §10.3)"
            ),
            _ => format!(
                "`{name}` is a copy of the element, or a read-only reference to it; bind it as \
                 `&mut {name}` to change the element itself (spec §10.4)"
            ),
        })
    }

    /// The help for writing through a view's `&mut` field that was reached through a `&`,
    /// when `e` is, or reaches through, such a field (spec §5.2, D-0096).
    fn read_only_view_help(&self, e: &Expr) -> Option<String> {
        let field = match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = &p.segments[0].name.name;
                let is_field = matches!(
                    self.local(name),
                    Some(Local { slot: Slot::SelfField { .. }, mutable: false, .. })
                );
                (is_field && self.read_only_fields.contains(name)).then(|| name.clone())
            }
            ExprKind::Field { name, .. } if self.read_only_views.contains(&e.span) => {
                Some(name.name.clone())
            }
            _ => None,
        };
        if let Some(field) = field {
            return Some(format!(
                "`{field}` is a `&mut` reached through a `&`, so it reads as `&`: nothing \
                 reachable through a `&` is written. Take `&mut self`, or a `&mut`, to write \
                 through it (spec §5.2)"
            ));
        }
        match &e.kind {
            ExprKind::Field { base, .. } | ExprKind::Index { base, .. } => {
                self.read_only_view_help(base)
            }
            _ => None,
        }
    }

    pub(super) fn describe_place(&mut self, e: &Expr) -> (String, String) {
        let e = &*self.spelled(e);
        if let Some(help) = self.read_only_view_help(e) {
            return ("memory behind a read-only reference".to_owned(), help);
        }
        if let Some((name, help)) = self.tagged_member(e).filter(|_| self.unsafe_depth == 0) {
            return (format!("`{name}` outside `unsafe`"), help);
        }
        match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => {
                let name = p.segments[0].name.name.clone();
                let local = self.local(&name).map(|l| (l.slot, l.ty.clone()));
                if let Some(help) = self.binding_write_help(&name) {
                    (format!("`{name}`"), help)
                } else if let Some((Slot::SelfField { .. }, _)) = local {
                    (format!("field `{name}`"), SELF_FIELD_HELP.to_owned())
                } else if name == "self" && local.is_some() {
                    ("`self`".to_owned(), SELF_FIELD_HELP.to_owned())
                } else if let Some((_, Ty::Ref { mutable: false, .. })) = local {
                    (format!("`{name}`"), self.read_only_ref_help(e))
                } else if local.is_some() {
                    (
                        format!("`{name}`"),
                        format!(
                            "declare it as `let mut {name}` to change it, or `mut {name}` where a \
                             tuple is taken apart (spec §7.1)"
                        ),
                    )
                } else {
                    (
                        format!("`{name}`"),
                        "constants and functions cannot be assigned to".to_owned(),
                    )
                }
            }
            ExprKind::Deref(ptr) => self.through_read_only_pointer(ptr),
            ExprKind::Field { base, name, .. } => match self.expr_quiet(base).peeled_refs() {
                Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. } => {
                    self.through_read_only_pointer(base)
                }
                Ty::Ref { mutable: false, .. } => {
                    (format!("field `{}`", name.name), self.read_only_ref_help(base))
                }
                // A value: the fault is with whatever holds it, a local that is not `mut`,
                // `self` in a `&self` method, or a reference further back (T-0459).
                _ => {
                    let (_, help) = self.describe_place(base);
                    (format!("field `{}`", name.name), help)
                }
            },
            // A `&T` element: only what it refers to is read-only, whatever holds it.
            ExprKind::Index { .. }
                if !self.writing_part
                    && matches!(self.expr_quiet(e), Ty::Ref { mutable: false, .. }) =>
            {
                ("what this element refers to".to_owned(), self.read_only_ref_help(e))
            }
            ExprKind::Index { base, .. } => match self.expr_quiet(base) {
                Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. } => {
                    self.through_read_only_pointer(base)
                }
                Ty::Slice { mutable: false, elem } => {
                    let elem = self.cx.name_of(&elem);
                    (
                        "an element of a read-only slice".to_owned(),
                        format!(
                            "`[]{elem}` is a read-only view; write `[]mut {elem}` to allow \
                             assignment through it (spec §5.3)"
                        ),
                    )
                }
                // A fixed array is a value, so the fault is with whatever holds it.
                _ => self.describe_place(base),
            },
            _ => ("this".to_owned(), "not a mutable place".to_owned()),
        }
    }

    /// Whether the member `name` of `base`, of type `base_ty`, is part of one of an imported C
    /// union's members: `u.b`, or `u.key.down` (spec §15.2, T-0380), an anonymous union's in a
    /// struct included. A pointer or a reference leads to another object, whose own members
    /// decide.
    pub(super) fn in_c_union(&mut self, base: &Expr, base_ty: &Ty, name: &str) -> bool {
        let base = &*self.spelled(base);
        let union = base_ty
            .peeled_refs()
            .named()
            .and_then(|sym| self.cx.table.struct_sig(sym))
            .is_some_and(|s| s.is_union || s.fields.iter().any(|f| f.in_union && f.name == name));
        if union {
            return true;
        }
        match (&base.kind, base_ty) {
            (_, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) => false,
            (ExprKind::Field { base: inner, name, .. }, _) => {
                let inner_ty = self.expr_quiet(inner);
                self.in_c_union(inner, &inner_ty, &name.name)
            }
            _ => false,
        }
    }

    /// Whether `base`'s member, of type `field_ty`, is an array imported from C or C++ that cannot
    /// be taken whole (spec §15.2, D-0230): its elements are not plain data, or it is in a packed
    /// struct, by itself or inside a member of one, and may start at any byte.
    pub(super) fn c_array_not_a_value(&mut self, base: &Expr, field_ty: &Ty) -> bool {
        if !matches!(field_ty, Ty::Array { .. }) {
            return false;
        }
        let mut place = base;
        let mut owner = true;
        let mut bare;
        loop {
            let ty = self.expr_quiet(place);
            let Some(sym) = ty.peeled().named() else { return false };
            let foreign = self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_some();
            // The array is read through a pointer to Dazzle's own array only from C's structs.
            if owner && !foreign {
                return false;
            }
            if owner && !self.cx.table.plain(field_ty)
                || self.cx.table.struct_sig(sym).is_some_and(|s| s.packed)
            {
                return true;
            }
            owner = false;
            // What a reference or a pointer refers to is where its type may be.
            if matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                return false;
            }
            // Out of the arrays between, `outer.inners[1].items`.
            loop {
                match &place.kind {
                    ExprKind::Field { base, .. } => place = base,
                    ExprKind::Index { base, .. } => {
                        place = base;
                        continue;
                    }
                    _ => match self.bare_member(place) {
                        Some(member) => {
                            bare = member;
                            place = &bare;
                            continue;
                        }
                        None => return false,
                    },
                }
                break;
            }
        }
    }

    /// The tag, or a member the tag says is there, that the place `e` is in, `ev.key` for
    /// `ev.key.down`, and how it is written (spec §15.2, D-0237).
    fn tagged_member(&mut self, e: &Expr) -> Option<(String, String)> {
        let e = &*self.spelled(e);
        match &e.kind {
            ExprKind::Field { base, name, .. } => {
                let base_ty = self.expr_quiet(base);
                if let Some(sym) = base_ty.peeled().named() {
                    if self.cx.table.tag_vouches_for(sym, &name.name) {
                        let t = self.cx.name_of(base_ty.peeled());
                        return Some((name.name.clone(), tagged_write_help(&t)));
                    }
                }
                match base_ty {
                    Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => None,
                    _ => self.tagged_member(base),
                }
            }
            ExprKind::Index { base, .. } => match self.expr_quiet(base) {
                Ty::Array { .. } => self.tagged_member(base),
                _ => None,
            },
            _ => None,
        }
    }

    /// Asks `unsafe` of a write to a C type's tag, or to a member the tag vouches for: after it
    /// a `switch`, which needs none, could read a member that is not there (spec §15.2, D-0237).
    /// `true` where it was refused.
    fn refuse_tagged_write(&mut self, e: &Expr) -> bool {
        if self.unsafe_depth > 0 || self.cx.table.foreign_tags.is_empty() {
            return false;
        }
        let Some((name, help)) = self.tagged_member(e) else { return false };
        self.require_unsafe_because(e.span, &format!("writing `{name}`"), help);
        true
    }

    /// The imported `const` member place `e` is, or is a part of, by its name: `k.k`, or
    /// `k.inner.x` where `inner` is one. A place reached through a reference or a pointer
    /// is another object, whose own members decide.
    fn const_member(&mut self, e: &Expr) -> Option<String> {
        let e = &*self.spelled(e);
        match &e.kind {
            ExprKind::Field { base, name, .. } => {
                let base_ty = self.expr_quiet(base);
                let own = base_ty.peeled().named().and_then(|sym| {
                    let sig = self.cx.table.struct_sig(sym)?;
                    sig.fields.iter().find(|f| f.name == name.name && f.read_only).map(|_| ())
                });
                if own.is_some() {
                    return Some(name.name.clone());
                }
                match base_ty {
                    Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. } => None,
                    _ => self.const_member(base),
                }
            }
            ExprKind::Index { base, .. } => match self.expr_quiet(base) {
                Ty::Array { .. } => self.const_member(base),
                _ => None,
            },
            _ => None,
        }
    }

    /// Refuses a write to an imported `const` member, which C++ makes undefined (spec
    /// §15.2, T-0384): `true` where it did.
    pub(super) fn refuse_const_member(&mut self, e: &Expr) -> bool {
        let Some(name) = self.const_member(e) else { return false };
        self.cx.error_help(
            codes::CONST_MEMBER_WRITE,
            e.span,
            format!("`{name}` is `const` in the header, so it cannot be written"),
            "a `const` member",
            "a literal sets it, as C++'s aggregate initialisation does; writing it afterwards \
             is undefined in C++, so build a new value instead (spec §15.2)",
        );
        true
    }

    /// A constant written to an imported bit-field must fit its width, as one written to
    /// an integer must fit the integer (spec §15.2, T-0382): C would truncate it, and warn.
    /// A value known only as the program runs is truncated, as C does.
    pub(super) fn check_bitfield_constant(&mut self, field: &crate::FieldSig, value: &Expr) {
        let w = field.bit_width;
        let Ty::Int(it) = &field.ty else { return };
        if w == 0 || w >= 64 {
            return;
        }
        let Some(n) = self.const_int(value, Some(&field.ty)) else { return };
        let (lo, hi) = if it.is_signed() {
            (-(1i128 << (w - 1)), (1i128 << (w - 1)) - 1)
        } else {
            (0, (1i128 << w) - 1)
        };
        if n < lo || n > hi {
            let name = &field.name;
            self.cx.error_help(
                codes::LITERAL_OUT_OF_RANGE,
                value.span,
                format!("`{n}` does not fit in `{name}`, a {w}-bit field"),
                format!("outside the range of a {w}-bit {}", it.name()),
                format!("valid values are {lo} to {hi} (spec §15.2)"),
            );
        }
    }

    /// The imported bit-field place `e` is, with its declaration, where it is one.
    pub(super) fn bitfield_of(&mut self, e: &Expr) -> Option<crate::FieldSig> {
        let e = &*self.spelled(e);
        let ExprKind::Field { base, name, .. } = &e.kind else { return None };
        let base_ty = self.expr_quiet(base);
        let sym = base_ty.peeled().named()?;
        let sig = self.cx.table.struct_sig(sym)?;
        sig.fields.iter().find(|f| f.name == name.name && f.bit_width > 0).cloned()
    }

    /// The name of the imported member with no address `e` reads, when it reads one: a C
    /// bit-field, or any member of a packed struct (spec §15.2, T-0383).
    ///
    /// A place inside such a member by value has no address either, and is named by it: an
    /// element of a packed array member, `o.xs[1]`, or a member of a packed class member,
    /// `o.inner.v`, at the same byte (T-0399). Not through a reference or pointer, whose
    /// pointee is aligned.
    pub(super) fn bitfield_name(&mut self, e: &Expr) -> Option<String> {
        let e = &*self.spelled(e);
        let (base, name) = match &e.kind {
            ExprKind::Field { base, name, .. } => (base, Some(name)),
            ExprKind::Index { base, .. } => (base, None),
            _ => return None,
        };
        let base_ty = self.expr_quiet(base);
        if let Some(name) = name {
            let own = base_ty.peeled().named().and_then(|sym| self.cx.table.struct_sig(sym));
            if let Some(sig) = own {
                let hit = sig
                    .fields
                    .iter()
                    .find(|f| f.name == name.name && (f.bitfield || sig.packed))
                    .map(|f| f.name.clone());
                if hit.is_some() {
                    return hit;
                }
            }
        }
        if matches!(base_ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
            return None;
        }
        self.bitfield_name(base)
    }

    /// `DZ0706` where `recv`, a method call's receiver, is a member with no address: a
    /// bit-field, or a member of a packed struct, or a place inside one. A method is handed
    /// its receiver's address, `self` being a reference (T-0399). Reading the member by
    /// value stays allowed, so the help says to copy it out.
    pub(super) fn refuse_unaddressable_receiver(&mut self, place: &Expr) {
        let Some(name) = self.bitfield_name(place) else { return };
        let (what, why) = if self.bitfield_of(place).is_some() {
            ("is a C bit-field", "what it names is a few bits inside another member")
        } else {
            (
                "is a member of a packed struct",
                "it may sit at a byte its type's alignment does not allow, which no reference \
                 may point at",
            )
        };
        self.cx.error_help(
            codes::BITFIELD_ADDRESS,
            place.span,
            format!("`{name}` {what}, so it has no address"),
            "a method call takes its address",
            format!(
                "copy it into a local first and call the method on the local; {why} (spec §15.2)"
            ),
        );
    }

    /// A write through a `^T`, which promises its pointee is only read (spec §5.2, §18.37).
    /// The help for writing through `e`, a `&T`: nothing is written through one, so the
    /// fix is where the reference came from, the signature for a parameter and the call
    /// that handed it out for anything else (spec §5.2, T-0459).
    fn read_only_ref_help(&mut self, e: &Expr) -> String {
        let pointee = match self.expr_quiet(e) {
            Ty::Ref { inner, .. } => self.cx.name_of(&inner),
            other => self.cx.name_of(&other),
        };
        let named = match &e.kind {
            ExprKind::Path(p) if p.segments.len() == 1 => Some(p.segments[0].name.name.clone()),
            _ => None,
        };
        let slot = named.as_deref().and_then(|n| self.local(n)).map(|l| l.slot);
        let param =
            matches!(slot, Some(Slot::Local(id)) if self.hir.local_kind(id) == LocalKind::Param);
        let lent = match slot {
            Some(Slot::Local(id)) => self.lent.get(&(self.at, id)).cloned(),
            _ => None,
        };
        match named {
            Some(name) if lent.is_some() => format!(
                "`{name}` is a `&{pointee}`, and nothing is written through a `&`: {}",
                lent.unwrap_or_default()
            ),
            Some(name) if matches!(slot, Some(Slot::SelfField { .. })) => format!(
                "the field `{name}` is a `&{pointee}`, and nothing is written through a `&`: \
                 declare it `&mut {pointee}` (spec §5.2)"
            ),
            Some(name) if param => format!(
                "`{name}` is a `&{pointee}`, and nothing is written through a `&`: take it as \
                 `&mut {pointee}` (spec §5.2)"
            ),
            Some(name) => format!(
                "`{name}` is a `&{pointee}`, and nothing is written through a `&`: get a \
                 `&mut {pointee}` instead, as `get_mut` hands out through a `&mut` where \
                 `get` hands out a `&` (spec §5.2)"
            ),
            None => format!(
                "this is a `&{pointee}`, and nothing is written through a `&`: get a `&mut \
                 {pointee}` instead, as `get_mut` hands out through a `&mut` where `get` \
                 hands out a `&` (spec §5.2)"
            ),
        }
    }

    fn through_read_only_pointer(&mut self, ptr: &Expr) -> (String, String) {
        let t = self.expr_quiet(ptr);
        let n = self.cx.name_of(&t);
        (
            "memory behind a read-only pointer".to_owned(),
            format!("`{n}` is only read through; a `^mut` pointer allows writing (spec §5.2)"),
        )
    }

    /// `construct` and `destroy` write the place they are given (spec §14.3), so it has to
    /// be one that may be written — `m_data[i]` through an `own ^mut T`, not through a `^T`.
    pub(super) fn require_writable(&mut self, e: &Expr, what: &str) {
        self.parallel_write(e);
        if self.place_mutability(e) == Some(false) {
            let (desc, help) = self.describe_place(e);
            self.cx.error_help(
                codes::NOT_MUTABLE,
                e.span,
                format!("`{what}` cannot write to {desc}"),
                "not writable",
                help,
            );
        }
    }

    /// Whether a method called on `base` may take `&mut self`, as
    /// [`Self::require_mutable_receiver`] decides, saying nothing.
    pub(super) fn receiver_mutable(&mut self, base: &Expr, base_ty: &Ty) -> bool {
        match base_ty {
            Ty::Ref { mutable, .. } | Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => {
                *mutable
            }
            _ => {
                let asking = std::mem::replace(&mut self.asking_mutability, true);
                let m = self.place_mutability(base).unwrap_or(true);
                self.asking_mutability = asking;
                m
            }
        }
    }

    pub(super) fn require_mutable_receiver(&mut self, base: &Expr, base_ty: &Ty, method: &str) {
        self.parallel_write(base);
        if !matches!(base_ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
            && (self.refuse_const_member(base) || self.refuse_tagged_write(base))
        {
            return;
        }
        let (ok, help) = match base_ty {
            Ty::Ref { .. } => (writes_through(base_ty), None),
            Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => (
                *mutable,
                Some(
                    "the method takes `&mut self`, and a `^T` is only read through — \
                     take a `^mut T` (spec §5.2)",
                ),
            ),
            _ => {
                let ok = self.place_mutability(base).unwrap_or(true);
                (ok, None)
            }
        };
        if !ok {
            // What it is called on is what an assignment to it would be of: a variable, a field
            // of `self`, or what a `&` refers to.
            let is_self = matches!(&base.kind, ExprKind::Path(p)
                if p.segments.len() == 1 && p.segments[0].name.name == "self");
            let help = match (help, self.read_only_view_help(base)) {
                (_, Some(h)) => h,
                (Some(h), None) => h.to_owned(),
                (None, None) if matches!(base_ty, Ty::Ref { .. }) && !is_self => {
                    self.read_only_ref_help(base)
                }
                (None, None) => self.describe_place(base).1,
            };
            let msg = format!("`{method}` needs a mutable receiver");
            self.not_writable(base, base.span, msg, "this is not mutable", help);
        }
    }
}

/// Whether what `ty`, a reference or a pointer, refers to in the end may be written: every
/// reference on the way has to be a `&mut`. Indexing a `mut` list of `&T` gives a
/// `&mut &T`, which replaces the element and only reads what it refers to (T-0916).
fn writes_through(ty: &Ty) -> bool {
    match ty {
        Ty::Ref { mutable, inner } => {
            *mutable && (!matches!(**inner, Ty::Ref { .. }) || writes_through(inner))
        }
        Ty::Ptr { mutable, .. } | Ty::OwnPtr { mutable, .. } => *mutable,
        _ => true,
    }
}

/// A view's writable reference, as it reads when reached through a `&`: `&mut T` as `&T`,
/// `[]mut T` as `[]T` (spec §5.2, D-0096). `None` for any other type, which is unchanged.
pub(super) fn read_only_view(ty: &Ty) -> Option<Ty> {
    match ty {
        Ty::Ref { mutable: true, inner } => Some(Ty::Ref { mutable: false, inner: inner.clone() }),
        Ty::Slice { mutable: true, elem } => Some(Ty::Slice { mutable: false, elem: elem.clone() }),
        _ => None,
    }
}

/// Whether `sig`'s parameter `k` is one its C header gives no name, which the import calls
/// `arg0`, `arg1`, …: an argument is never passed to it by that name (spec §7.2). A header
/// that names its third parameter `arg2` is taken to have named none.
pub(super) fn unnamed_in_c(sig: &FnSig, k: usize) -> bool {
    sig.kills_unknown && sig.params[k].name == format!("arg{k}")
}

/// Why a part of the C type `t`, whose tag a `switch` trusts, is written in `unsafe`.
pub(super) fn tagged_write_help(t: &str) -> String {
    format!(
        "a `switch` on a `{t}` reads the member its tag says is there, so a write that leaves the \
         two apart would have it read one that is not. Wrap it in `unsafe {{ … }}`, having set \
         both; assigning a whole `{t}` needs none (spec §15.2)"
    )
}

/// `DZ0706` wherever `body` takes the address of a C member with none, a bit-field or a member of
/// a packed struct, and spells no `&` (spec §15.2, T-1184): a loop over an array in one, an `if
/// let &x`, a slice, a method's `self`. What is written `&` is refused where it is checked, so
/// this says nothing where something was said.
pub(super) fn refuse_addresses(cx: &mut crate::Ctx<'_>, body: &hir::Body) {
    let mut taken: Vec<(hir::ExprId, &str)> = Vec::new();
    let mut into: std::collections::HashSet<hir::ExprId> = std::collections::HashSet::new();
    // A value of one of these is not where the member is.
    let place = |e: hir::ExprId| !matches!(body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. });
    for e in &body.exprs {
        match &e.kind {
            hir::ExprKind::Ref { place, .. } => taken.push((*place, "is referred to here")),
            hir::ExprKind::DataPtr(base) if place(*base) => {
                taken.push((*base, "`.ptr` is its address"));
            }
            hir::ExprKind::SliceRange { base, .. } if place(*base) => {
                taken.push((*base, "a slice refers to it"));
            }
            hir::ExprKind::Call {
                callee: hir::Callee::Method { recv, .. } | hir::Callee::BaseMethod { recv, .. },
                ..
            } if place(*recv) => taken.push((*recv, "a method call takes its address")),
            hir::ExprKind::IfLet { binding, operand, .. }
                if matches!(body.local(*binding).ty, Ty::Ref { .. })
                    && !matches!(body.ty(*operand), Ty::Optional(i) if matches!(**i, Ty::Ref { .. })) =>
            {
                taken.push((*operand, "`&` binds where it is"));
            }
            hir::ExprKind::Index { base, .. } | hir::ExprKind::Len(base) => {
                into.insert(*base);
            }
            _ => {}
        }
    }
    for s in &body.stmts {
        if let hir::StmtKind::For { subject, bindings, parallel, .. } = &s.kind {
            let Ty::Array { elem, .. } = body.ty(*subject) else { continue };
            let refers = |l: &hir::LocalId| matches!(body.local(*l).ty, Ty::Ref { .. });
            if *parallel {
                taken.push((*subject, "each pass is handed its element where it is"));
            } else if bindings.iter().flatten().any(refers) {
                taken.push((*subject, "`&` binds each element where it is"));
            } else if matches!(**elem, Ty::Array { .. }) {
                taken.push((*subject, ""));
            } else {
                // Each element is copied out.
                into.insert(*subject);
            }
        }
    }
    into.extend(taken.iter().map(|(e, _)| *e));
    // An array in one is C's own, which is no value: only its elements are read and assigned.
    for (i, e) in body.exprs.iter().enumerate() {
        let id = hir::ExprId(i as u32);
        if matches!(e.ty, Ty::Array { .. }) && !into.contains(&id) {
            taken.push((id, ""));
        }
    }
    for (e, label) in taken {
        let Some((sym, index)) = crate::storage::without_address(&cx.table, body, e) else {
            continue;
        };
        let at = body.expr(e).span;
        let said = cx.diags.iter().any(|d| {
            matches!(d.code, Some(codes::BITFIELD_ADDRESS | codes::C_ARRAY_BY_VALUE))
                && d.primary_span()
                    .is_some_and(|(f, s)| f == body.file && s.start <= at.end && at.start <= s.end)
        });
        if said {
            continue;
        }
        let Some(field) = cx.table.struct_sig(sym).and_then(|s| s.fields.get(index)) else {
            continue;
        };
        let (name, bits) = (field.name.clone(), field.bitfield);
        if label.is_empty() {
            let n = cx.name_of(body.ty(e));
            cx.error_help(
                codes::C_ARRAY_BY_VALUE,
                at,
                format!("this array in `{name}` is a C array that is not a value here"),
                format!("this `{n}` cannot be copied whole"),
                "read or assign its elements: it is in a packed struct, where it may start at any \
                 byte (spec §15.2)",
            );
            continue;
        }
        let what = if bits { "a C bit-field" } else { "a member of a packed struct" };
        let why = if bits {
            "what it names is a few bits inside another member"
        } else {
            "it may sit at a byte its type's alignment does not allow, which no reference may \
             point at"
        };
        cx.diags.push(
            Diagnostic::error(
                codes::BITFIELD_ADDRESS,
                format!("`{name}` is {what}, so it has no address"),
            )
            .at(body.file, at, label)
            .with_help(format!("copy it into a local first; {why} (spec §15.2)")),
        );
    }
}
