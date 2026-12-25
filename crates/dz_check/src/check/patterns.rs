//! `switch`, `if let` and the patterns they bind (spec §10.2, §10.3).

use super::*;

impl Body<'_, '_> {
    /// Bind a pattern, returning the locals it introduced in source order. `None` is a
    /// `_`, which binds nothing but still occupies its position.
    pub(super) fn bind_pattern(
        &mut self,
        p: &Pat,
        ty: &Ty,
        mutable: bool,
        kind: LocalKind,
    ) -> Vec<Option<LocalId>> {
        match &p.kind {
            PatKind::Ident(i) => {
                vec![Some(self.bind(&i.name, ty.clone(), mutable || p.mutable, kind, p.span))]
            }
            PatKind::Tuple(elems) => match ty {
                Ty::Tuple(parts) if parts.len() == elems.len() => {
                    let parts = parts.clone();
                    let mut out = Vec::new();
                    for (e, t) in elems.iter().zip(&parts) {
                        out.extend(self.bind_pattern(e, t, mutable, kind));
                    }
                    out
                }
                _ => {
                    if !ty.is_wildcard() {
                        let t = self.cx.name_of(ty);
                        let n = elems.len();
                        self.cx.error(
                            codes::TYPE_MISMATCH,
                            p.span,
                            format!("cannot destructure `{t}` into {n} bindings"),
                            "not a tuple of the right size",
                        );
                    }
                    let mut out = Vec::new();
                    for e in elems {
                        out.extend(self.bind_pattern(e, &Ty::Error, mutable, kind));
                    }
                    out
                }
            },
            PatKind::Wild | PatKind::Error => vec![None],
        }
    }

    pub(super) fn switch(&mut self, s: &SwitchExpr, e: &Expr, expected: Option<&Ty>) -> Checked {
        let wanted = self.value_wanted(expected);
        if wanted {
            self.pending_nones.push(Vec::new());
        }
        if !self.cx.table.foreign_tags.is_empty() {
            let ty = self.expr_quiet(&s.subject);
            let tagged = ty
                .peeled()
                .named()
                .and_then(|s| self.cx.table.foreign_tags.get(&s).map(|t| (s, t.clone())));
            if let Some((sym, tagged)) = tagged {
                return self.tagged_switch(s, e, expected, wanted, &ty, sym, &tagged);
            }
        }
        let subject = self.expr(&s.subject, None);
        let peeled = subject.ty.peeled().clone();
        // A combination of flags matches no arm (D-0175).
        if self.cx.table.is_flags_enum(&peeled) {
            let n = self.cx.name_of(&peeled);
            self.cx.error_help(
                codes::SWITCH_OVER_FLAGS,
                s.subject.span,
                format!("`{n}` is a set of flags, which `switch` cannot match"),
                "may be several flags at once",
                "a `#[flags]` enum's value is any combination of its flags, which no arm \
                 names: test each with `has`, `if f.has(.A) { … }`, or compare the whole value \
                 with `==` (spec §7.4)",
            );
        }
        let sym = peeled.named();

        // An enum or union is matched by variant. Anything else that `==` is exact on — an
        // integer, a `char`, a `bool`, a `str` — is matched against constants (spec §10.3).
        let mut scalar: Option<Ty> = None;
        let variants: Vec<crate::VariantSig> = match sym.and_then(|id| self.cx.table.get(id)) {
            Some(ItemSig::Enum { variants, .. }) | Some(ItemSig::Union { variants, .. }) => {
                variants.clone()
            }
            _ => {
                match peeled.defaulted() {
                    t @ (Ty::Int(_) | Ty::Char | Ty::Bool | Ty::Str) => scalar = Some(t),
                    _ if peeled.is_wildcard() => {}
                    _ => {
                        let n = self.cx.name_of(&peeled);
                        let help = if matches!(peeled, Ty::Float(_) | Ty::FloatLit) {
                            "a float is never matched exactly; compare it with `<` and `>` \
                             in an `if` instead (spec §10.3)"
                        } else {
                            "`switch` matches the variants of an enum or a tagged union, or \
                             an integer, `char`, `bool` or `str` against constants (spec §10.3)"
                        };
                        self.cx.error_help(
                            codes::TYPE_MISMATCH,
                            s.subject.span,
                            format!("cannot switch on `{n}`"),
                            "not something `switch` can match",
                            help,
                        );
                    }
                }
                Vec::new()
            }
        };
        let is_union =
            matches!(sym.and_then(|id| self.cx.table.get(id)), Some(ItemSig::Union { .. }));

        let mut covered: Vec<String> = Vec::new();
        // The variants an earlier arm matched by another name of their value, each with that
        // name (spec §7.4, T-0842).
        let mut aliased: Vec<(String, String)> = Vec::new();
        // Constant labels already seen, by value, for DZ0548.
        let mut seen: Vec<String> = Vec::new();
        let mut ends = Vec::new();
        let mut hir_arms: Vec<hir::Arm> = Vec::new();

        for arm in &s.arms {
            self.push();
            let mut indices = Vec::new();
            let mut values = Vec::new();
            let mut binding = None;
            let mut told = false;
            for pat in &arm.patterns {
                if let Some(ty) = &scalar {
                    if let Some(v) = self.case_value(pat, ty, &mut seen) {
                        values.push(v);
                    }
                    continue;
                }
                let pat = match pat {
                    CasePat::Variant(v) => v,
                    CasePat::Value(value) => {
                        // `case Idle` split over lines lands here as a one-name path.
                        if let ExprKind::Path(p) = &value.kind {
                            if p.segments.len() == 1 && !variants.is_empty() {
                                let name = &p.segments[0].name;
                                if let Some(i) = variants.iter().position(|v| v.name == name.name) {
                                    self.note_duplicate_variant(
                                        &covered,
                                        &aliased,
                                        &variants[i].name,
                                        name.span,
                                    );
                                    covered.push(variants[i].name.clone());
                                    indices.push(i);
                                    continue;
                                }
                            }
                        }
                        if !variants.is_empty() {
                            let owner = sym
                                .map(|id| self.cx.res.symbol(id).name.clone())
                                .unwrap_or_default();
                            self.cx.error_help(
                                codes::BAD_CASE_LABEL,
                                value.span,
                                format!("a `case` on `{owner}` names a variant"),
                                "not a variant name",
                                "an enum or union is matched by variant: `case Idle`, \
                                 `case Walking(w)` (spec §10.3)",
                            );
                        }
                        continue;
                    }
                };
                let known = variants.iter().find(|v| v.name == pat.name.name).cloned();
                if let Some(v) = &known {
                    self.note_duplicate_variant(&covered, &aliased, &v.name, pat.name.span);
                }
                match &known {
                    Some(v) => {
                        covered.push(v.name.clone());
                        if let Some(i) = variants.iter().position(|x| x.name == v.name) {
                            indices.push(i);
                        }
                        // Which payload the name would be depends on the variant, so it has
                        // no type, and reading one as another's is not sound (T-1165).
                        let several = arm.patterns.len() > 1;
                        if let Some(b) = pat.binding.as_ref().filter(|b| several && b.name != "_") {
                            if !std::mem::replace(&mut told, true) {
                                self.cx.error_help(
                                    codes::BAD_CASE_LABEL,
                                    pat.span,
                                    format!("`{}` is bound in an arm for several variants", b.name),
                                    "which payload it is depends on the variant",
                                    "give the variant an arm of its own, or bind nothing with `_` \
                                     (spec §10.3)",
                                );
                            }
                            self.bind(&b.name, Ty::Error, true, LocalKind::Binding, b.span);
                        } else if let Some(b) = &pat.binding {
                            // The payload's type is the variant's field list, not the
                            // union — without that, `c.radius` had nothing to resolve
                            // against. `c` copies it, `&c` and `&mut c` refer to it, as a
                            // `for` binding does (spec §10.3, §10.4).
                            let index = variants.iter().position(|x| x.name == v.name);
                            let args = match &peeled {
                                Ty::Named { args, .. } => args.clone(),
                                _ => Vec::new(),
                            };
                            // A variant carrying a struct binds that struct, methods and all
                            // (spec §7.5, 18.45).
                            let payload = match (is_union, sym, index) {
                                (true, Some(_), Some(i)) if variants[i].carries.is_some() => {
                                    variants[i].carries.map_or(Ty::Error, Ty::plain)
                                }
                                (true, Some(owner), Some(i)) => Ty::Variant(owner, i, args),
                                _ => Ty::Error,
                            };
                            if !is_union {
                                self.cx.error_help(
                                    codes::BAD_CASE_LABEL,
                                    b.span,
                                    format!("`{}` has no payload to bind", v.name),
                                    "an enum's variant holds nothing",
                                    format!("write `case {}` (spec §10.3)", v.name),
                                );
                            }
                            let ty = self.case_binding_type(pat, payload, &s.subject, &subject.ty);
                            // `_` binds nothing, so the arm reads no payload.
                            if b.name != "_" {
                                let kind = LocalKind::Binding;
                                binding = Some(self.bind(&b.name, ty, false, kind, b.span));
                            }
                        }
                    }
                    None => {
                        if !variants.is_empty() {
                            let owner = sym
                                .map(|id| self.cx.res.symbol(id).name.clone())
                                .unwrap_or_default();
                            let names: Vec<String> =
                                variants.iter().map(|v| v.name.clone()).collect();
                            let suggestion = dz_resolve::closest(
                                &pat.name.name,
                                names.iter().map(String::as_str),
                            );
                            let mut d = dz_diag::Diagnostic::error(
                                codes::NO_SUCH_FIELD,
                                format!("`{owner}` has no variant `{}`", pat.name.name),
                            )
                            .at(
                                self.cx.file,
                                pat.name.span,
                                "unknown variant",
                            );
                            if let Some(x) = suggestion {
                                d = d.did_you_mean(&x);
                            }
                            self.cx.diags.push(d);
                        }
                        if let Some(b) = &pat.binding {
                            binding = Some(self.bind(
                                &b.name,
                                Ty::Error,
                                true,
                                LocalKind::Binding,
                                b.span,
                            ));
                        }
                    }
                }
            }
            if let Some(owner) = sym.filter(|_| !is_union) {
                self.cover_aliases(owner, &variants, &indices, &covered, &mut aliased);
            }
            let body = self.block_valued(&arm.body, expected, wanted);
            ends.push((body.ty.clone(), ArmEnd::of(&arm.body, arm.body.span)));
            hir_arms.push(hir::Arm {
                span: arm.span,
                variants: indices,
                values,
                binding,
                body: body.id,
            });
            self.pop();
        }

        let mut default = None;
        if let Some(d) = &s.default {
            self.no_second_default(s, d);
            let c = self.block_valued(&d.body, expected, wanted);
            default = Some(c.id);
            ends.push((c.ty, ArmEnd::of(&d.body, d.body.span)));
        } else if !variants.is_empty() {
            let uncovered: Vec<&_> = variants
                .iter()
                .filter(|v| !covered.contains(&v.name))
                .filter(|v| !aliased.iter().any(|(name, _)| *name == v.name))
                .collect();
            if !uncovered.is_empty() {
                let owner = sym.map(|id| self.cx.res.symbol(id).name.clone()).unwrap_or_default();
                let list = uncovered
                    .iter()
                    .map(|v| format!("`{}`", v.name))
                    .collect::<Vec<_>>()
                    .join(", ");
                // The arms this wants are already known exactly, so the diagnostic carries
                // them as an edit and not only as a sentence (spec §17.4). A variant that
                // carries a payload needs a binding, and `_` is the one that says the arm
                // does not use it yet — a named binding would come with an unused-variable
                // warning the moment the fix was applied.
                let arms: Vec<String> = uncovered
                    .iter()
                    // A variant has a payload either by naming a struct (`carries`) or by
                    // declaring fields of its own; an enum's variants and a union's empty
                    // ones have neither, and take no binding (spec §7.5, 18.45).
                    .map(|v| {
                        if v.carries.is_some() || !v.fields.is_empty() {
                            format!("case {}(_) {{}}", v.name)
                        } else {
                            format!("case {} {{}}", v.name)
                        }
                    })
                    .collect();
                let fix = self.cx.insert_inside_braces(s.span, &arms);
                let mut d = Diagnostic::error(
                    codes::NON_EXHAUSTIVE_SWITCH,
                    format!("`switch` on `{owner}` is not exhaustive"),
                )
                .at(self.cx.file, s.span, format!("{list} not covered"))
                .with_help("add the missing arms, or a `default` arm (spec §10.3)");
                // An arm with nothing in it gives a value none, which would only be the next
                // error: where the value is used, the arms are the reader's to write.
                let gives_value = wanted
                    && ends.iter().any(|(t, _)| !matches!(t, Ty::Void | Ty::Never | Ty::Error));
                if let Some(edit) = fix.filter(|_| !gives_value) {
                    let what = if arms.len() == 1 { "arm" } else { "arms" };
                    d = d.with_fix(format!("add the missing {what}"), vec![edit]);
                }
                self.cx.diags.push(d);
            }
        }

        let mut ty = self.join_arms(&ends, expected, "switch", wanted);
        // With no `default`, a constant no label names runs nothing (spec §10.3), so a jump in
        // every arm does not make the `switch` one that never ends: as an `if` with no `else`
        // (T-0786). Two `bool` labels leave no other value.
        let every_bool = ["bool true", "bool false"].iter().all(|k| seen.iter().any(|s| s == k));
        if default.is_none() && scalar.is_some() && !every_bool && matches!(ty, Ty::Never) {
            ty = Ty::Void;
        }
        // Where its value is used, a constant no label names would leave it with none: it was
        // read as whatever memory held (T-0805). An `if` with no `else` has no value either.
        if wanted
            && default.is_none()
            && scalar.is_some()
            && !every_bool
            && !matches!(ty, Ty::Void | Ty::Never | Ty::Error)
        {
            self.cx.error_help(
                codes::NON_EXHAUSTIVE_SWITCH,
                s.span,
                "this `switch` has no value when no arm matches",
                "its value is used, and it has no `default`",
                "add a `default { … }` that gives the value for everything else (spec §10.3)",
            );
        }
        for body in hir_arms.iter().map(|a| a.body).chain(default) {
            self.settle_literal_block(body, &ty, "arms");
        }
        let kind = hir::ExprKind::Switch { subject: subject.id, arms: hir_arms, default };
        let c = self.mk(e, ty, kind);
        self.settle_pending_nones(wanted, c, e.span)
    }

    pub(super) fn no_second_default(&mut self, s: &SwitchExpr, first: &SwitchDefault) {
        for again in &s.again {
            self.cx.diags.push(
                Diagnostic::error(codes::DUPLICATE_CASE, "this `switch` has a `default` already")
                    .at(self.cx.file, again.at, "a second `default`")
                    .with_secondary(self.cx.file, first.at, "the first is here")
                    .with_help(
                        "a `default` runs for whatever no `case` matched, so there is one: put \
                         what both do in it, or give one of them the `case` it is for (spec §10.3)",
                    ),
            );
        }
    }

    /// `else { none }`: the block's value waits for its type with the `none` that ends it.
    pub(super) fn wait_with_arm(&mut self, block: &Checked, span: Span) {
        if ty::is_pending_none(&block.ty) {
            if let Some(scope) = self.pending_nones.last_mut() {
                scope.push((block.id, span));
            }
        }
    }

    /// Give the `none` arms of the `if` or `switch` just built the type its arms joined to
    /// (spec §9.1, 18.53). When they are all `none`, the enclosing arm may still decide, so
    /// they wait there; with nothing enclosing, the function's `T?` return type decides, as
    /// it always has for `none`, and otherwise there is nothing to go by.
    pub(super) fn settle_pending_nones(&mut self, wanted: bool, c: Checked, span: Span) -> Checked {
        if !wanted {
            return c;
        }
        let Some(scope) = self.pending_nones.pop() else { return c };
        if scope.is_empty() {
            return c;
        }
        if !ty::is_pending_none(&c.ty) && (matches!(c.ty, Ty::Optional(_)) || c.ty.is_error()) {
            for (id, _) in scope {
                self.hir.set_expr_type(id, c.ty.clone());
            }
            return c;
        }
        if ty::is_pending_none(&c.ty) {
            if let Some(outer) = self.pending_nones.last_mut() {
                outer.extend(scope);
                outer.push((c.id, span));
                return c;
            }
        }
        let fallback = match &self.ret {
            Ty::Optional(inner) => Ty::Optional(inner.clone()),
            _ => Ty::Error,
        };
        for (id, at) in scope {
            // A block waiting only because its value is a `none` is not a second mistake.
            if fallback.is_error() && matches!(self.hir.kind(id), hir::ExprKind::NoneOpt) {
                self.cx.error_help(
                    codes::NO_CONTEXT_FOR_LITERAL,
                    at,
                    "`none` needs an optional type here",
                    "nothing here expects a `T?`",
                    "`none` is the empty case of `T?`; give the binding a type, `let x: i32? = …`, \
                     or make another arm a value (spec §9.1)",
                );
            }
            self.hir.set_expr_type(id, fallback.clone());
        }
        if ty::is_pending_none(&c.ty) {
            self.hir.set_expr_type(c.id, fallback.clone());
            return Checked { ty: fallback, id: c.id };
        }
        c
    }

    /// A handle reached by `or` or `if let`: its guard, held in a hidden local until the
    /// enclosing block ends, and the target read out of that guard as a pointer — as
    /// writable as `writable` says (spec §14.5, 18.62). What the `or` or `if let` then does
    /// with the pointer is exactly what it does with a `^T`.
    ///
    /// `subject` is the handle, or a reference to one. `None` when it is not a handle.
    pub(super) fn guarded_handle(
        &mut self,
        subject: &Checked,
        ast: &Expr,
    ) -> Option<(Checked, Ty, bool)> {
        let (handle_ty, via_ref) = match &subject.ty {
            Ty::Ref { mutable, inner } => ((**inner).clone(), Some(*mutable)),
            t => (t.clone(), None),
        };
        let r = self.nullable(&handle_ty, ast.span)?;
        let span = ast.span;
        let guard = self.nullable_call(&r, subject.id, &handle_ty, "guard", span);
        let guard_ty = guard.ty.clone();
        let target = match self.nullable(&guard_ty, span) {
            Some(gr) => {
                let local = self.hir.local("_guard", guard_ty.clone(), false, span, LocalKind::Let);
                let read = self.hir.expr(span, guard_ty.clone(), hir::ExprKind::Local(local));
                let ptr = self.nullable_call(&gr, read.id, &guard_ty, "ptr", span);
                Some((local, ptr))
            }
            None => None,
        };
        let Some((local, ptr)) = target else {
            let (h, g) = (self.cx.name_of(&handle_ty), self.cx.name_of(&guard_ty));
            self.cx.error_help(
                codes::NOT_FALLIBLE,
                span,
                format!("`{h}`'s guard `{g}` is not `Nullable`"),
                "its target cannot be read through the guard",
                "a `Nullable` implementation's `Guard` must itself be `Nullable` (spec §14.5)",
            );
            return Some((Checked { ty: Ty::Error, id: subject.id }, Ty::Error, true));
        };
        let target_ty = match &ptr.ty {
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
            _ => Ty::Error,
        };
        // Writable when the handle is: through a `&mut`, or a place that may be written.
        // What the handle points at is not the handle, but a read-only handle handing out
        // a writable target would make `&self` methods able to change what they share.
        let writable = match via_ref {
            Some(m) => m,
            None => self.place_mutability(ast).unwrap_or(true),
        };
        let ty = Ty::ptr(writable, target_ty.clone());
        let c = self.hir.expr(
            span,
            ty,
            hir::ExprKind::Guarded { guard: local, init: guard.id, value: ptr.id },
        );
        Some((c, target_ty, writable))
    }

    /// The type of an `if let` binding, which holds what is inside the subject as a `for`
    /// binding holds an element (spec §9.4, 18.61): `v` a copy that cannot be changed (`mut v`
    /// one that can), `&v` a read-only reference, `&mut v` a writable one.
    ///
    /// `writable` is what the subject's own type says — a `^mut T` or a `&mut T?` — and
    /// `None` when it is a value, whose place decides. `borrowed` is set when the payload
    /// lives somewhere the `if let` does not own, so `v` can only copy it: an optional held
    /// in a local is taken out of a temporary and may be moved.
    pub(super) fn if_let_binding(
        &mut self,
        b: &dz_ast::IfBinding,
        subject: &Expr,
        payload: &Ty,
        writable: Option<bool>,
        borrowed: bool,
    ) -> Ty {
        let n = &b.name.name;
        // `if let &v = xs.get(i)`: a reference or nothing holds the reference already, and
        // `&v` or `&mut v` binds it, as it did when a lookup gave `^T` (T-0323).
        if let (Ty::Ref { mutable, inner }, BindMode::Ref | BindMode::RefMut) = (payload, b.mode) {
            if b.mode == BindMode::Ref {
                return Ty::Ref { mutable: false, inner: inner.clone() };
            }
            if !*mutable {
                self.cx.error_help(
                    codes::NOT_MUTABLE,
                    b.name.span,
                    format!("cannot refer to this value with `&mut {n}`"),
                    "it is a read-only reference",
                    "a lookup that may change what it finds is the `_mut` one, `get_mut(…)`, \
                     whose result is a `(&mut T)?`; or read it with `&` (spec §9.4)",
                );
            }
            return Ty::Ref { mutable: true, inner: inner.clone() };
        }
        match b.mode {
            BindMode::Value => {
                if borrowed && !payload.is_wildcard() && !self.cx.table.plain(payload) {
                    let t = self.cx.name_of(payload);
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        b.name.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of the value",
                        format!("refer to it with `if let &{n}` or `&mut {n}` (spec §6.3, §9.4)"),
                    );
                    self.suggest_reference(&b.name);
                    return Ty::Error;
                }
                payload.clone()
            }
            BindMode::Ref => Ty::reference(false, payload.clone()),
            BindMode::RefMut => {
                let ok = match writable {
                    Some(w) => w,
                    None if payload.is_wildcard() => true,
                    // A temporary optional is the `if let`'s own, so it may be written.
                    None => self.place_mutability(subject).unwrap_or(true),
                };
                if !ok && !payload.is_wildcard() {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        b.name.span,
                        format!("cannot refer to this value with `&mut {n}`"),
                        "it is read-only here",
                        "take it out of a `let mut`, a `&mut` or a `^mut`, or read it with \
                         `&` (spec §9.4)",
                    );
                }
                // Writable as asked either way, so the writes in the block are not each
                // reported again: the mistake is the binding, once (invariant 6).
                Ty::reference(true, payload.clone())
            }
        }
    }

    /// The type of a `case` payload binding, which follows the `for` rules exactly (spec
    /// §10.3, 18.43): `case Circle(c)` is a copy that cannot be changed, `&c` a read-only
    /// reference, and `&mut c` a writable one — which needs the union itself to be writable.
    pub(super) fn case_binding_type(
        &mut self,
        pat: &VariantPat,
        payload: Ty,
        subject: &Expr,
        subject_ty: &Ty,
    ) -> Ty {
        match pat.mode {
            // `case Has(_)` binds nothing, so it copies nothing (T-0562).
            BindMode::Value if pat.binding.as_ref().is_some_and(|b| b.name == "_") => payload,
            BindMode::Value => {
                if let Ty::Variant(owner, index, args) = &payload {
                    let fields = match self.cx.table.get(*owner) {
                        Some(ItemSig::Union { variants, .. }) => {
                            variants.get(*index).map(|v| v.fields.clone()).unwrap_or_default()
                        }
                        _ => Vec::new(),
                    };
                    let types = self.cx.table.field_types(*owner, args, &fields);
                    if let Some(t) =
                        types.iter().find(|t| !t.is_wildcard() && !self.cx.table.plain(t))
                    {
                        let t = self.cx.name_of(t);
                        let n = pat.binding.as_ref().map_or("c".to_owned(), |b| b.name.clone());
                        self.cx.error_help(
                            codes::IMPLICIT_COPY,
                            pat.span,
                            format!("`{n}` would be a copy of a payload holding a `{t}`, which is not plain data"),
                            "a copy of the payload",
                            format!(
                                "refer to the payload with `{}(&{n})` (spec §6.3, §10.3)",
                                pat.name.name
                            ),
                        );
                        if let Some(b) = &pat.binding {
                            self.suggest_reference(b);
                        }
                    }
                } else if payload.named().is_some() && !self.cx.table.plain(&payload) {
                    // A carried struct that is not plain data (spec §7.5, 18.45, D-0106).
                    let t = self.cx.name_of(&payload);
                    let n = pat.binding.as_ref().map_or("c".to_owned(), |b| b.name.clone());
                    self.cx.error_help(
                        codes::IMPLICIT_COPY,
                        pat.span,
                        format!("`{n}` would be a copy of a `{t}`, which is not plain data"),
                        "a copy of the payload",
                        format!(
                            "refer to the payload with `{}(&{n})` (spec §6.3, §10.3)",
                            pat.name.name
                        ),
                    );
                    if let Some(b) = &pat.binding {
                        self.suggest_reference(b);
                    }
                }
                payload
            }
            BindMode::Ref => Ty::reference(false, payload),
            BindMode::RefMut => {
                let ty = subject_ty;
                let writable = match ty {
                    Ty::Ref { mutable, .. }
                    | Ty::Ptr { mutable, .. }
                    | Ty::OwnPtr { mutable, .. } => *mutable,
                    _ if ty.is_wildcard() => true,
                    _ => self.place_mutability(subject) == Some(true),
                };
                if !writable {
                    self.cx.error_help(
                        codes::NOT_MUTABLE,
                        pat.span,
                        "cannot change the payload of a read-only value",
                        "`&mut` on something that cannot be written",
                        "switch on a `let mut` binding, a `&mut` or a `^mut`, or read the payload \
                         with a plain binding (spec §10.3)",
                    );
                }
                // Writable as asked either way, so the writes in the arm are not each
                // reported again: the mistake is the binding, once (invariant 6).
                Ty::reference(true, payload)
            }
        }
    }

    /// Adds to `aliased` the variants of the enum `owner` with the value of one of `indices`, an
    /// arm's, that it does not name: `enum E { A = 1  B = 1 }` is one value with two names, so
    /// `case A` matches `B` too.
    fn cover_aliases(
        &self,
        owner: SymbolId,
        variants: &[crate::VariantSig],
        indices: &[usize],
        covered: &[String],
        aliased: &mut Vec<(String, String)>,
    ) {
        for &i in indices {
            let value = self.cx.table.enum_value(owner, i);
            for (j, v) in variants.iter().enumerate() {
                if self.cx.table.enum_value(owner, j) == value
                    && !covered.contains(&v.name)
                    && !aliased.iter().any(|(name, _)| *name == v.name)
                {
                    aliased.push((v.name.clone(), variants[i].name.clone()));
                }
            }
        }
    }

    /// `case A` twice in one `switch`, or by another name of its value. The second arm could
    /// never run.
    pub(super) fn note_duplicate_variant(
        &mut self,
        covered: &[String],
        aliased: &[(String, String)],
        name: &str,
        span: Span,
    ) {
        if let Some((_, first)) = aliased.iter().find(|(n, _)| n == name) {
            self.cx.error_help(
                codes::DUPLICATE_CASE,
                span,
                format!("`{name}` is another name of `{first}`, which an earlier `case` matches"),
                "the same value",
                format!(
                    "the two have one value, so a `switch` cannot tell them apart: write \
                     `case {first}` alone, or both in one arm, `case {first}, {name}` (spec §7.4)"
                ),
            );
            return;
        }
        if covered.iter().any(|c| c == name) {
            self.cx.error_help(
                codes::DUPLICATE_CASE,
                span,
                format!("`{name}` is already matched by an earlier `case`"),
                "matched twice",
                "an arm runs only for what no earlier arm matched, so this one never would; \
                 remove it (spec §10.3)",
            );
        }
    }

    /// Whether a bare `case` label names anything, having said so where it does not: resolution
    /// leaves such a name to whoever knows what the subject is, and an arm of a number with a
    /// name nothing has was built, and never ran (T-1282).
    fn names_a_value(&mut self, name: &Ident) -> bool {
        let n = name.name.as_str();
        if self.local(n).is_some()
            || self.cx.res.path_item(self.cx.module, self.cx.file, &[n]).is_some()
        {
            return true;
        }
        let near = {
            let items = self.cx.res.module_items(self.cx.module);
            let names: Vec<&str> = items.iter().map(|(n, _)| *n).collect();
            dz_diag::closest(n, names.into_iter())
        };
        let help = match near {
            Some(near) => format!("did you mean `{near}`?"),
            None => "a label is a literal, a `const`, or arithmetic on those; a type's own \
                     constant is named through it, `Vec3::ZERO` (spec §7.3, §10.3)"
                .to_owned(),
        };
        self.cx.error_help(
            codes::UNRESOLVED_NAME,
            name.span,
            format!("cannot find value `{n}` in this scope"),
            "not found",
            help,
        );
        false
    }

    /// One label of a `switch` on an integer, `char`, `bool` or `str` (spec §10.3): a
    /// constant of the subject's type. Returns the checked label, or `None` where it was
    /// not one (already reported).
    fn case_value(
        &mut self,
        pat: &CasePat,
        ty: &Ty,
        seen: &mut Vec<String>,
    ) -> Option<hir::ExprId> {
        let synthetic;
        if let CasePat::Variant(v) = pat {
            if v.binding.is_none() && !self.names_a_value(&v.name) {
                return None;
            }
        }
        let value: &Expr = match pat {
            CasePat::Value(v) => v,
            CasePat::Variant(v) => {
                if let Some(b) = &v.binding {
                    let n = self.cx.name_of(ty);
                    self.cx.error_help(
                        codes::BAD_CASE_LABEL,
                        v.span,
                        format!("a `case` on `{n}` has no payload to bind"),
                        format!("`{}` binds nothing here", b.name),
                        "only a union variant carries a payload; write the constant alone \
                         (spec §10.3)",
                    );
                    return None;
                }
                // A bare name is a constant here, not a variant.
                synthetic = Expr {
                    span: v.span,
                    kind: ExprKind::Path(Path {
                        span: v.span,
                        segments: vec![PathSegment {
                            span: v.name.span,
                            name: v.name.clone(),
                            generics: Vec::new(),
                        }],
                    }),
                };
                &synthetic
            }
        };
        let checked = self.expr(value, Some(ty));
        // A label of the wrong type is one mistake: reported as a mismatch, and not also
        // as "not a constant" (invariant 6).
        if checked.ty.is_error() || !assignable(&self.subst(ty), &self.subst(&checked.ty)) {
            self.expect(ty, &checked.ty, value.span);
            return None;
        }
        let known = self.constant(value, Some(ty));
        if known.is_none() && !self.is_constant(checked.id) {
            self.cx.error_help(
                codes::BAD_CASE_LABEL,
                value.span,
                "a `case` label must be a constant",
                "computed at run time",
                "a label is a literal, a `const`, or arithmetic on those — something known \
                 while compiling. To compare against a value only known at run time, use `if` \
                 (spec §10.3)",
            );
            return None;
        }
        // Labels compare by value, so `case 4, 2 + 2` is caught, and a constant beside what it
        // is; text by what was written, which misses only two differently named constants that
        // happen to be equal.
        let key = match known {
            Some(Const::Int(n, _)) => Some(format!("int {n}")),
            Some(Const::Char(c)) => Some(format!("char {c}")),
            Some(Const::Bool(b)) => Some(format!("bool {b}")),
            _ => match self.hir.kind(checked.id) {
                hir::ExprKind::Str(s) => Some(format!("str {s}")),
                hir::ExprKind::Const(sym) => Some(format!("const {sym:?}")),
                hir::ExprKind::AssocConst { owner, name } => {
                    Some(format!("const {owner:?} {name}"))
                }
                _ => None,
            },
        };
        if let Some(key) = key {
            if seen.contains(&key) {
                self.cx.error_help(
                    codes::DUPLICATE_CASE,
                    value.span,
                    "this value is already matched by an earlier `case`",
                    "matched twice",
                    "an arm runs only for what no earlier arm matched, so this label never \
                     would; remove it (spec §10.3)",
                );
            } else {
                seen.push(key);
            }
        }
        Some(checked.id)
    }
}
