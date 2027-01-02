//! Operators on the machine's own types, and casts (spec §11).

use super::*;

impl Body<'_, '_> {
    pub(super) fn binary(
        &mut self,
        op: BinaryOp,
        lhs: &Expr,
        rhs: &Expr,
        e: &Expr,
        expected: Option<&Ty>,
    ) -> Checked {
        use BinaryOp::*;
        let span = e.span;
        let (ty, a, b) = match op {
            And | Or => {
                let a = self.expr(lhs, Some(&Ty::Bool));
                let b = self.expr(rhs, Some(&Ty::Bool));
                self.require_bool(&a.ty, lhs.span, op.as_str());
                self.require_bool(&b.ty, rhs.span, op.as_str());
                (Ty::Bool, a, b)
            }
            Eq | Ne | Lt | Gt | Le | Ge => {
                // Whichever side can stand alone is checked first, so it can supply the
                // expected type for the other. That is what makes `.Left == s` work as
                // well as `s == .Left` (spec §7.4) — a comparison has no reason to prefer
                // one side, and without this the left operand of every comparison would be
                // the one place a variant could not be written with a leading dot.
                // `kept[i] != none`: an element read from a list of optionals is a reference to
                // one, and `none` takes the optional's type, so asking whether it is empty reads
                // through the reference as a comparison with a value does (spec §9.4, D-0141).
                let for_none = |other: &Expr, t: &Ty| match t {
                    Ty::Ref { inner, .. }
                        if matches!(other.kind, ExprKind::None)
                            && matches!(**inner, Ty::Optional(_)) =>
                    {
                        (**inner).clone()
                    }
                    t => t.clone(),
                };
                // `children[i] == null`: the same question of a handle, asked of the one the
                // reference refers to (§14.5, D-0181).
                let null = |x: &Expr| matches!(x.kind, ExprKind::Null);
                let (a, b) = if let Some(pair) = self.literal_on_left(lhs, rhs, None) {
                    pair
                } else if (needs_context(lhs) || null(lhs)) && !needs_context(rhs) {
                    let b = self.expr(rhs, None);
                    let b = self.read_operand(b, rhs);
                    if null(lhs) {
                        if let Some(test) = self.handle_is_null(op, &b, rhs, e) {
                            return test;
                        }
                    }
                    let a = self.expr(lhs, Some(&for_none(lhs, &b.ty)));
                    (self.read_operand(a, lhs), b)
                } else {
                    let a = self.expr(lhs, None);
                    let a = self.read_operand(a, lhs);
                    if null(rhs) {
                        if let Some(test) = self.handle_is_null(op, &a, lhs, e) {
                            return test;
                        }
                    }
                    let b = self.expr(rhs, Some(&for_none(rhs, &a.ty)));
                    (a, self.read_operand(b, rhs))
                };
                let behind_ref = |t: &Ty| matches!(t, Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)));
                if matches!(op, Eq | Ne)
                    && ((matches!(rhs.kind, ExprKind::None) && behind_ref(&a.ty))
                        || (matches!(lhs.kind, ExprKind::None) && behind_ref(&b.ty)))
                {
                    return self.mk(
                        e,
                        Ty::Bool,
                        hir::ExprKind::Binary { op, lhs: a.id, rhs: b.id },
                    );
                }
                // A comparison only reads, so a writable reference or pointer is compared as
                // its read-only form: `xs[i] == name`, where `xs[i]` is `index_mut`'s
                // `&mut String` and `name` a `&String` (spec §5.2, §11.2).
                let read_only = |t: &Ty| match t {
                    Ty::Ref { inner, .. } => Ty::Ref { mutable: false, inner: inner.clone() },
                    Ty::Ptr { inner, .. } => Ty::Ptr { mutable: false, inner: inner.clone() },
                    other => other.clone(),
                };
                // `xs.get(i) == null`: a lookup gives `(&T)?` now, which is empty when it is
                // `none`, as every optional is (T-0323). Said with a fix, since every program that
                // compared the old `^T` with `null` meets it.
                let opt_ref = |t: &Ty| matches!(t, Ty::Optional(p) if matches!(**p, Ty::Ref { .. } | Ty::Str | Ty::Slice { .. }));
                let null_side = [rhs, lhs].into_iter().find(|x| matches!(x.kind, ExprKind::Null));
                if let (Some(n), true) =
                    (null_side, matches!(op, Eq | Ne) && (opt_ref(&a.ty) || opt_ref(&b.ty)))
                {
                    // On the right, `null` was checked against the left's type and has said
                    // this already, with the same fix: one mistake, one error (T-0590).
                    let file = self.cx.file;
                    let said =
                        self.cx.diags.iter().any(|d| {
                            d.primary_span().is_some_and(|(f, s)| f == file && s == n.span)
                        });
                    if said {
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                    let x = self.cx.name_of(if opt_ref(&a.ty) { &a.ty } else { &b.ty });
                    let edit =
                        dz_diag::Edit { file: self.cx.file, span: n.span, text: "none".to_owned() };
                    let d = Diagnostic::error(
                        codes::INVALID_OPERANDS,
                        format!("`{x}` is empty when it is `none`, not `null`"),
                    )
                    .at(self.cx.file, n.span, "`none` for an optional")
                    .with_help(
                        "a reference or nothing is an optional like any other, `none` when there \
                         is nothing; `null` is a C pointer's, `^T` (spec §9.4, T-0323)",
                    )
                    .with_fix("write `none`", vec![edit]);
                    self.cx.diags.push(d);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // `cells[i] == Cell{ x: 1 }`: an element read by index is the element, as `let`
                // reads it (§11.2), whatever its type, where `index` gives a reference to it;
                // `==` takes both sides by reference all the same, so nothing is copied. A
                // reference written as one, `&c == value`, is still a mismatch (T-0690).
                let element = |x: &Expr, r: &Ty, v: &Ty| {
                    matches!(x.kind, ExprKind::Index { .. })
                        && matches!(r, Ty::Ref { inner, .. } if assignable(inner, v))
                        && !matches!(v, Ty::Ref { .. } | Ty::Ptr { .. })
                };
                let (a, b) = if element(lhs, &a.ty, &b.ty) {
                    let Ty::Ref { inner, .. } = a.ty.clone() else { unreachable!() };
                    (self.hir.expr(lhs.span, (*inner).clone(), hir::ExprKind::Deref(a.id)), b)
                } else if element(rhs, &b.ty, &a.ty) {
                    let Ty::Ref { inner, .. } = b.ty.clone() else { unreachable!() };
                    (a, self.hir.expr(rhs.span, (*inner).clone(), hir::ExprKind::Deref(b.id)))
                } else {
                    (a, b)
                };
                // `k < limit`: `k`'s first use may be this one (§2.5, T-0475).
                self.want_from_operand(lhs, rhs, &b.ty);
                self.want_from_operand(rhs, lhs, &a.ty);
                if join(&a.ty, &b.ty).is_none()
                    && join(&read_only(&a.ty), &read_only(&b.ty)).is_none()
                {
                    let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                    // `key == player` with `key` bound `for &key in keys`: a reference to a
                    // value against a value of its type, where no cast helps (T-0327).
                    let referent = |r: &Ty, v: &Ty| matches!(r, Ty::Ref { inner, .. } if assignable(inner, v) && !matches!(v, Ty::Ref { .. }));
                    let viewed;
                    let help = if referent(&a.ty, &b.ty) || referent(&b.ty, &a.ty) {
                        "one side refers to a value and the other is one: compare like with like, \
                         by binding the value itself where it is plain data (`for key in keys`, \
                         not `for &key`), or by referring to the other, `&player` (spec §5.2, \
                         §10.4)"
                    } else if arrays_apart(&a.ty, &b.ty) {
                        "two arrays are compared where they have one length and one element type \
                         (spec §11.2)"
                    } else if [&a.ty, &b.ty].into_iter().all(|t| {
                        t.is_numeric() || matches!(t, Ty::Char) || self.cx.table.is_enum(t)
                    }) {
                        "Dazzle has no implicit conversions (spec §5.1) — cast one side"
                    } else {
                        match self.string_beside_text((lhs, &a.ty), (rhs, &b.ty)) {
                            Some(help) => {
                                viewed = help;
                                &viewed
                            }
                            None => "a comparison is of two values of one type (spec §11.2)",
                        }
                    };
                    let d = Diagnostic::error(
                        codes::INVALID_OPERANDS,
                        format!("cannot compare `{x}` with `{y}`"),
                    )
                    .at(self.cx.file, span, "operands have different types");
                    // `ev.type == sdl::SDL_EventType::SDL_QUIT`: the enumerator is also a
                    // constant, untyped, that compares with the integer as it is (T-0413).
                    let (d, said) = self.with_c_enumerator_constant(d, (lhs.span, &a.ty, &b.ty));
                    let (d, said) = match said {
                        true => (d, true),
                        false => self.with_c_enumerator_constant(d, (rhs.span, &b.ty, &a.ty)),
                    };
                    let d = if said { d } else { d.with_help(help) };
                    self.cx.diags.push(d);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // A `T?` is compared only with `none`, which asks whether it is empty (spec
                // §9). Two optionals have no comparison in the spec, and used to reach C++
                // as `Opt == Opt`, which does not compile (invariant 7).
                // `null` too, for `^str`, the text pointer (§5.6).
                let text = view_pointer(&a.ty) || view_pointer(&b.ty);
                let is_none = |x: &Expr| {
                    matches!(x.kind, ExprKind::None) || (text && matches!(x.kind, ExprKind::Null))
                };
                // Through a reference too, which compares what it refers to (T-0988).
                let is_optional = |t: &Ty| matches!(t.peeled_refs(), Ty::Optional(_));
                let optional = is_optional(&a.ty) || is_optional(&b.ty);
                // `wielded == slot`: an optional against a value of what it holds, equal
                // when it holds that value (spec §9.4, D-0132). Where the payload compares as
                // the machine does; a struct's `Eq` takes its value out first, with `or`.
                let against_value = matches!(op, Eq | Ne)
                    && match (&a.ty, &b.ty) {
                        (Ty::Optional(p), other) | (other, Ty::Optional(p))
                            if !matches!(other, Ty::Optional(_)) =>
                        {
                            self.machine_comparable(p) && assignable(p, other)
                        }
                        _ => false,
                    };
                if optional
                    && !against_value
                    && !(matches!(op, Eq | Ne) && (is_none(lhs) || is_none(rhs)))
                {
                    let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                    self.cx.error_help(
                        codes::INVALID_OPERANDS,
                        span,
                        format!("cannot compare `{x}` with `{y}`"),
                        "an optional is compared only with `none`",
                        "`x == none` asks whether it is empty, and `x == v` whether it holds `v` \
                         where `v` is a number, `bool`, `char`, enum or text; to use the value, take it out \
                         with `or` first (spec §9.4)",
                    );
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                // A user type is compared through `Eq` or `Ord`, not by the machine
                // (spec §11.2). Without this the comparison would reach C++ and fail there
                // for a struct with no `operator==`, which invariant 7 forbids. Only through
                // references: two pointers compare as addresses, which is what `p != null`
                // asks, whatever they point at (spec §5.2).
                if self.needs_operator_trait(a.ty.peeled_refs()) {
                    return self.comparison_through_trait(op, &a, &b, rhs, e);
                }
                // Two plain functions are equal when they name the same function, which is how
                // C compares their pointers (spec §5.4, T-0612). A `view fn` may hold a closure
                // and what it captured, so it has no such answer; and functions have no order.
                if let Ty::Fn { view, .. } = a.ty.peeled_refs() {
                    let view = *view || matches!(b.ty.peeled_refs(), Ty::Fn { view: true, .. });
                    if view && matches!(op, Eq | Ne) {
                        let t = self.cx.name_of(&a.ty);
                        self.cx.error_help(
                            codes::VIEW_FN_COMPARED,
                            span,
                            format!("cannot compare two `{t}` values"),
                            "a `view fn` may hold a closure",
                            "a `view fn` may hold a closure and what it captured, so two have no \
                             one answer to `==`; compare plain `fn` values, which are equal when \
                             they name the same function (spec §5.4)",
                        );
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                    if !matches!(op, Eq | Ne) {
                        let t = self.cx.name_of(&a.ty);
                        self.cx.error_help(
                            codes::INVALID_OPERANDS,
                            span,
                            format!("cannot order two `{t}` values"),
                            "functions have no order",
                            "two functions are equal or not, by `==` and `!=`, and that is all \
                             (spec §5.4)",
                        );
                        return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                    }
                }
                // Two arrays of one length are equal when their elements are (D-0230), and two
                // tuples (D-0287). How many a pack's tuple has is not known here: its `Eq` is asked.
                if let (Ty::Array { .. } | Ty::Tuple(_), Eq | Ne) = (a.ty.peeled_refs(), op) {
                    if let Ty::Tuple(parts) = a.ty.peeled_refs() {
                        if ty::pack_in(parts).is_some() {
                            return self.comparison_through_trait(op, &a, &b, rhs, e);
                        }
                    }
                    return self.compare_elements(op, &a, &b, (lhs, rhs), e);
                }
                // A slice has no `Eq`, and it, an array and a tuple no `Ord` (spec §11.2). Left to
                // the machine as a number is, it reached C++, which has no operator for it.
                if matches!(
                    a.ty.peeled_refs(),
                    Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Array { .. } | Ty::Tuple(_)
                ) {
                    let trait_name = if matches!(op, Eq | Ne) { "Eq" } else { "Ord" };
                    self.operator_needs_trait(op.as_str(), a.ty.peeled_refs(), trait_name, e.span);
                    return self.mk(e, Ty::Bool, hir::ExprKind::Error);
                }
                (Ty::Bool, a, b)
            }
            BitAnd | BitOr | BitXor | Shl | Shr => {
                let (a, b) = match self.literal_on_left(lhs, rhs, expected) {
                    Some(pair) => pair,
                    None => {
                        let a = self.expr(lhs, expected);
                        let a = self.read_operand(a, lhs);
                        let wants = !matches!(op, Shl | Shr) || self.types_count(rhs);
                        let b = self.expr(rhs, wants.then_some(&a.ty));
                        (a, self.read_operand(b, rhs))
                    }
                };
                let mut ty = None;
                for (t, at) in [(&a.ty, lhs), (&b.ty, rhs)] {
                    // Beside a left operand with a mistake in it, this one may be right (T-1266).
                    if a.ty.is_error() {
                        break;
                    }
                    if !t.is_wildcard() && !t.is_integral() {
                        let n = self.cx.name_of(t);
                        let o = op.as_str();
                        self.cx.error(
                            codes::INVALID_OPERANDS,
                            at.span,
                            format!("`{o}` needs integer operands, found `{n}`"),
                            "not an integer",
                        );
                        ty = Some(Ty::Error);
                        break;
                    }
                }
                let ty = match ty {
                    Some(t) => t,
                    // A shift's count is any integer, a number of places apart from the
                    // value's type, taken modulo its width (spec §11.1, T-0535): the result is
                    // the shifted value's type. `usize << u64` was the error type with no
                    // diagnostic, and reached the C backend.
                    None if matches!(op, Shl | Shr) => a.ty.clone(),
                    None => match join(&a.ty, &b.ty) {
                        Some(t) => t,
                        None => {
                            let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                            let o = op.as_str();
                            self.cx.error_help(
                                codes::INVALID_OPERANDS,
                                span,
                                format!("`{o}` cannot mix `{x}` and `{y}`"),
                                "operands have different types",
                                "Dazzle has no implicit numeric conversions, not even widening \
                                 (spec §5.1) — cast one side with `as`",
                            );
                            Ty::Error
                        }
                    },
                };
                if !matches!(op, Shl | Shr) {
                    self.want_from_operand(lhs, rhs, &b.ty);
                    self.want_from_operand(rhs, lhs, &a.ty);
                    self.note_operand_reads(e, lhs, rhs);
                }
                (ty, a, b)
            }
            Add | Sub | Mul | Div | Rem => {
                let early = self.literal_on_left(lhs, rhs, expected);
                let a = match &early {
                    Some((a, _)) => a.clone(),
                    None => {
                        let a = self.expr(lhs, expected);
                        self.read_operand(a, lhs)
                    }
                };
                // `v1 + v2` and `v * scalar` on a user type go through the trait §11.2
                // names for the operator (spec §11.2).
                if self.needs_operator_trait(a.ty.peeled()) {
                    let (trait_name, method) = match op {
                        Add => ("Add", "add"),
                        Sub => ("Sub", "sub"),
                        Mul => ("Mul", "mul"),
                        Div => ("Div", "div"),
                        _ => ("Rem", "rem"),
                    };
                    // The right operand is *not* given the left's type as context: `v *
                    // scalar` is what §11.2's `Rhs` parameter exists for, so the sides may
                    // differ. It is checked twice — once without context to see which
                    // implementation applies, then against that implementation's `Rhs` so an
                    // untyped literal takes the right type. `3` in `v * 3` has to become an
                    // `f32` here, not an `i32` that C++ would quietly convert.
                    let probe = self.expr_quiet(rhs);
                    let want = self.operator_rhs_type(trait_name, method, &a.ty, &probe);
                    let b = self.expr(rhs, want.as_ref());
                    let call =
                        self.operator_call(trait_name, method, &a, Some(&b), Some(rhs), span);
                    return match call {
                        Some(c) => c,
                        None => {
                            let t = a.ty.peeled().clone();
                            self.operator_needs_trait(op.as_str(), &t, trait_name, span);
                            self.mk(e, Ty::Error, hir::ExprKind::Error)
                        }
                    };
                }
                let b = match early {
                    Some((_, b)) => b,
                    None => {
                        let b = self.expr(rhs, Some(&a.ty));
                        self.read_operand(b, rhs)
                    }
                };
                // `2.0 * v`: a number on the left of a type that needs its operator trait goes
                // through the number's implementation, `impl Mul<Vec2> for f32`, which the
                // right operand's module may write (spec §11.2, D-0087, T-0753).
                // Where there is none, it is the error it always was: `*` on a vector.
                let a = if a.ty.is_numeric() && self.needs_operator_trait(b.ty.peeled()) {
                    let (trait_name, method) = match op {
                        Add => ("Add", "add"),
                        Sub => ("Sub", "sub"),
                        Mul => ("Mul", "mul"),
                        Div => ("Div", "div"),
                        _ => ("Rem", "rem"),
                    };
                    match self.number_on_left(trait_name, method, &a, &b, lhs) {
                        Some(a) => {
                            if let Some(c) = self.operator_call(
                                trait_name,
                                method,
                                &a,
                                Some(&b),
                                Some(rhs),
                                span,
                            ) {
                                return c;
                            }
                            a
                        }
                        None => a,
                    }
                } else {
                    a
                };
                let mut ty = None;
                for (t, at) in [(&a.ty, lhs), (&b.ty, rhs)] {
                    // Beside a left operand with a mistake in it, this one may be right (T-1266).
                    if a.ty.is_error() {
                        break;
                    }
                    if !t.is_wildcard() && !t.is_numeric() {
                        let n = self.cx.name_of(t);
                        let o = op.as_str();
                        let msg = format!("`{o}` cannot be applied to `{n}`");
                        let label = "not a numeric type";
                        if o == "+" && self.is_text(t) {
                            let help = operator_traits::JOINING_TEXT;
                            self.cx.error_help(codes::INVALID_OPERANDS, at.span, msg, label, help);
                        } else if let Some(help) = self.held_help(t) {
                            self.cx.error_help(codes::INVALID_OPERANDS, at.span, msg, label, help);
                        } else {
                            self.cx.error(codes::INVALID_OPERANDS, at.span, msg, label);
                        }
                        ty = Some(Ty::Error);
                        break;
                    }
                }
                self.want_from_operand(lhs, rhs, &b.ty);
                self.want_from_operand(rhs, lhs, &a.ty);
                let ty = match ty {
                    Some(t) => t,
                    None => match join(&a.ty, &b.ty) {
                        Some(t) => {
                            self.note_operand_reads(e, lhs, rhs);
                            t
                        }
                        None => {
                            let (x, y) = (self.cx.name_of(&a.ty), self.cx.name_of(&b.ty));
                            let o = op.as_str();
                            self.cx.error_help(
                                codes::INVALID_OPERANDS,
                                span,
                                format!("`{o}` cannot mix `{x}` and `{y}`"),
                                "operands have different types",
                                "Dazzle has no implicit numeric conversions, not even widening \
                                 (spec §5.1) — cast one side with `as`",
                            );
                            Ty::Error
                        }
                    },
                };
                if matches!(op, Div | Rem) && ty.is_integral() {
                    self.reject_zero_divisor(op.as_str(), rhs, &ty);
                }
                (ty, a, b)
            }
        };
        if matches!(op, Eq | Ne | Lt | Gt | Le | Ge) && self.same_place(a.id, b.id) {
            self.warn_self_compared(op, lhs, &a.ty, span);
        }
        let made = self.mk(e, ty, hir::ExprKind::Binary { op, lhs: a.id, rhs: b.id });
        if matches!(op, Add | Sub | Mul | Div) {
            self.note_constant_sum(&made, e);
        }
        made
    }

    /// Keeps `e`, a sum `made` is, where its operands are constants: whether it fits its type is
    /// asked as the body ends ([`report_literals_past_type`]).
    pub(super) fn note_constant_sum(&mut self, made: &Checked, e: &Expr) {
        fn constant(cx: &Body<'_, '_>, e: &Expr) -> bool {
            let in_block = |b: &Block| match &b.stmts[..] {
                [Stmt { kind: StmtKind::Expr(x), .. }] => constant(cx, x),
                _ => false,
            };
            match &e.kind {
                ExprKind::Int(_) | ExprKind::Float(_) | ExprKind::Bool(_) | ExprKind::Char(_) => {
                    true
                }
                ExprKind::Unary { operand, .. } => constant(cx, operand),
                ExprKind::Binary { lhs, rhs, .. } => constant(cx, rhs) && constant(cx, lhs),
                ExprKind::Cast { expr, .. } => constant(cx, expr),
                ExprKind::Field { base, name, .. } => name.name == "len" && constant(cx, base),
                ExprKind::Call { callee, args } => {
                    crate::constants::wrapping_method(callee).is_some_and(|(x, _)| constant(cx, x))
                        && args.iter().all(|a| constant(cx, a))
                }
                ExprKind::If(i) => {
                    constant(cx, &i.cond)
                        && in_block(&i.then)
                        && i.else_branch.as_ref().is_some_and(|x| constant(cx, x))
                }
                ExprKind::Block(b) => in_block(b),
                ExprKind::Path(p) => {
                    !matches!(&p.segments[..], [one] if cx.local(&one.name.name).is_some())
                }
                _ => false,
            }
        }
        let number = matches!(made.ty.peeled_refs(), Ty::Int(_) | Ty::IntLit);
        if number && constant(self, e) {
            self.hir.constant_sums.push((made.id, e.clone()));
        }
    }

    /// `h == null` and `h != null` on a handle, or on a reference to one, ask the handle, which
    /// for a `Weak` also means "what it referred to is gone" (spec §14.5). Nothing else compares
    /// one with `null`; two handles compare only through `Eq`, like any struct. `None` where the
    /// operator is another or `h` is no handle.
    fn handle_is_null(
        &mut self,
        op: BinaryOp,
        handle: &Checked,
        ast: &Expr,
        e: &Expr,
    ) -> Option<Checked> {
        if !matches!(op, BinaryOp::Eq | BinaryOp::Ne) {
            return None;
        }
        let handle_ty = self.subst(&handle.ty).peeled_refs().clone();
        let r = self.nullable(&handle_ty, ast.span)?;
        let test = self.nullable_call(&r, handle.id, &handle_ty, "is_null", e.span);
        if op == BinaryOp::Eq {
            return Some(test);
        }
        let kind = hir::ExprKind::Unary { op: UnaryOp::Not, operand: test.id };
        Some(self.mk(e, Ty::Bool, kind))
    }

    /// Whether `a` and `b` read one place: a local, or a path of fields and dereferences
    /// from it (T-0622). An index is not one, since it may fail.
    fn same_place(&self, a: hir::ExprId, b: hir::ExprId) -> bool {
        use hir::ExprKind as K;
        match (self.hir.kind(a), self.hir.kind(b)) {
            (K::Local(x), K::Local(y)) => x == y,
            (K::Field { base: x, index: i }, K::Field { base: y, index: j })
            | (K::TupleIndex { base: x, index: i }, K::TupleIndex { base: y, index: j }) => {
                let (x, y, same) = (*x, *y, i == j);
                same && self.same_place(x, y)
            }
            (K::Deref(x), K::Deref(y)) => {
                let (x, y) = (*x, *y);
                self.same_place(x, y)
            }
            _ => false,
        }
    }

    /// `x == x`: a comparison whose answer does not depend on the value, as Clippy's
    /// `eq_op` warns (T-0622). On a float, `x != x` is how C asks for a NaN, and Dazzle
    /// asks with `x.is_nan()`.
    fn warn_self_compared(&mut self, op: BinaryOp, lhs: &Expr, ty: &Ty, span: Span) {
        use BinaryOp::*;
        let Some(file) = self.cx.map.try_get(self.cx.file) else { return };
        let Some(text) = file.text().get(lhs.span.start as usize..lhs.span.end as usize) else {
            return;
        };
        let text = text.to_owned();
        let o = op.as_str();
        let float = matches!(self.subst(ty).peeled_refs(), Ty::Float(_));
        let label = match (float, op) {
            (true, Eq | Le | Ge) => "`true` unless it is NaN".to_owned(),
            (true, Ne) => "`true` only when it is NaN".to_owned(),
            (_, Eq | Le | Ge) => "always `true`".to_owned(),
            _ => "always `false`".to_owned(),
        };
        let mut d = dz_diag::Diagnostic::warning(
            codes::SELF_COMPARED,
            format!("`{text}` is compared with itself"),
        )
        .at(self.cx.file, span, label);
        d = match (float, op) {
            (true, Eq | Ne) => {
                let ask =
                    if op == Eq { format!("!{text}.is_nan()") } else { format!("{text}.is_nan()") };
                d.with_help(format!("to ask whether it is NaN, write `{ask}`"))
            }
            _ => d.with_help(format!(
                "`{o}` with the same value on both sides does not depend on it: compare it with \
                 another value, or write the answer"
            )),
        };
        self.cx.diags.push(d);
    }

    /// `0.5 * x`: a number written on the left of an operator, with nothing else to type it,
    /// is checked after the right operand and takes that operand's type, as one written on
    /// the right takes the left's (spec §2.5). Checked first and with no context, it stayed
    /// `{float}` while the operator became `f32`, and settled on `f64` once checking was
    /// done: the C++ computed `0.5 * x` in `double` and narrowed the result, which is not
    /// `f32` arithmetic, and took `raytrace`'s sky colour through two conversions per ray
    /// (T-0222). The right operand lends its type only when it is a number, so a mistake
    /// such as `2.0 * v` for a vector `v` is reported as it always was.
    ///
    /// `None` when the left operand is not a written-out number, or the right one is too,
    /// or `expected` already types it.
    fn literal_on_left(
        &mut self,
        lhs: &Expr,
        rhs: &Expr,
        expected: Option<&Ty>,
    ) -> Option<(Checked, Checked)> {
        if expected.is_some() || !self.literal_shaped(lhs) || self.literal_shaped(rhs) {
            return None;
        }
        let b = self.expr(rhs, None);
        let b = self.read_operand(b, rhs);
        let want = matches!(b.ty, Ty::Int(_) | Ty::Float(_)).then(|| b.ty.clone());
        let a = self.expr(lhs, want.as_ref());
        let a = self.read_operand(a, lhs);
        Some((a, b))
    }

    /// Whether a shift's count is read with the type of what it shifts, where it has none of its
    /// own. A count is apart from what it shifts (spec §11.1), so the `8` of `bits >> (8 * i)` is
    /// of `i`'s type and not of `bits`'s (T-1482). A sum of literals alone takes the type.
    pub(super) fn types_count(&self, count: &Expr) -> bool {
        use BinaryOp::*;
        let sums = matches!(
            count.kind,
            ExprKind::Binary { op: Add | Sub | Mul | Div | Rem | BitAnd | BitOr | BitXor, .. }
        );
        !sums || self.literal_shaped(count)
    }

    /// An integer division whose divisor is a constant zero, which would panic every time it
    /// ran (spec §5.1, §11). A float's divides to an infinity or NaN, as IEEE 754 says.
    /// `ty` is the type both sides have, which a literal divisor takes: a `u8`'s `128 + 128`
    /// is 0.
    pub(super) fn reject_zero_divisor(&mut self, op: &str, divisor: &Expr, ty: &Ty) {
        if self.const_int(divisor, Some(ty)) == Some(0) {
            self.cx.error_help(
                codes::DIVISION_BY_ZERO,
                divisor.span,
                format!("`{op}` by a constant zero"),
                "this divisor is always zero",
                "an integer division by zero panics when it runs (spec §5.1); divide by \
                 something else, or write `panic!` if failing here is the point",
            );
        }
    }

    /// `x as T` where no cast of the language's own applies: the `As<T>` its type implements
    /// (spec §10.6), or an error.
    pub(super) fn written_as(
        &mut self,
        operand: &Expr,
        mut from: Checked,
        mark: crate::build::Mark,
        to: &Ty,
        e: &Expr,
    ) -> Checked {
        // `2.5 as Meters`: `convert` takes the literal's address, so it has the type a `let`
        // would give it, as a method's receiver does (spec §2.5).
        if matches!(from.ty, Ty::IntLit | Ty::FloatLit) && self.literals_only(operand) {
            let wanted = from.ty.defaulted();
            self.hir.rollback(mark);
            from = self.expr(operand, Some(&wanted));
        }
        let Some(called) = self.converted(&from, to, "As", operand, e.span) else {
            self.refused_cast(&from.ty, to, e.span);
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        Checked { id: called, ty: to.clone() }
    }

    /// Whether `as` converts a `from` to a `to` by itself, with no code of a program's (spec
    /// §10.6). Such a cast always wins over an `As<T>` of the type's.
    pub(super) fn builtin_cast(&mut self, from: &Ty, to: &Ty, span: Span) -> bool {
        if from.is_wildcard() || to.is_wildcard() {
            return true;
        }
        if let Ty::Ptr { inner, .. } = to {
            if self.names_trait(inner) && !self.is_object_of(from, inner) {
                return false;
            }
        }
        let ok = match (from.peeled_refs(), to) {
            // Numbers convert to numbers, explicitly and possibly lossily.
            (a, b) if a.is_numeric() && b.is_numeric() => true,
            (Ty::Char, b) if b.is_integral() => true,
            (a, Ty::Char) if a.is_integral() => true,
            (Ty::Bool, b) if b.is_integral() => true,
            // A pointer's address, and — inside `unsafe` — an address back to a pointer
            // (spec §10.6, 18.49). Checked on `from` itself: `peeled` would see through it.
            _ if matches!(from, Ty::Ptr { .. } | Ty::OwnPtr { .. })
                && matches!(to, Ty::Int(IntTy::Usize)) =>
            {
                true
            }
            _ if matches!(from, Ty::Int(IntTy::Usize) | Ty::IntLit)
                && matches!(to, Ty::Ptr { .. }) =>
            {
                self.require_unsafe(span, "making a pointer from an address");
                true
            }
            // An enum converts to its backing type (spec §7.4).
            (Ty::Named { sym: id, .. }, b) if b.is_integral() => {
                matches!(self.cx.table.get(*id), Some(ItemSig::Enum { .. }))
            }
            // And any bits to a `#[flags]` enum, which C's flags are (D-0175).
            (a, b) if a.is_integral() && self.cx.table.is_flags_enum(b) => true,
            _ => matches!(
                (from, to),
                (Ty::Ptr { .. } | Ty::OwnPtr { .. }, Ty::Ptr { .. })
                    // `"x" as &cstr`: the literal already became one from the `as`.
                    | (Ty::CStr | Ty::ConstCStr, Ty::CStr | Ty::ConstCStr)
                    | (Ty::RawCStr, Ty::RawCStr)
                    // Measuring a C string costs nothing but a `strlen` (spec §5.3).
                    | (Ty::CStr | Ty::ConstCStr, Ty::Str)
            ),
        };
        // C's own pointer may be null, and points into memory nothing here tracks, so
        // reading it as text is the programmer's word (spec §15.2, T-0112).
        let ok = ok
            || match (from, to) {
                (Ty::RawCStr, Ty::Str) => {
                    self.require_unsafe(span, "reading C's `^cstr` as text");
                    true
                }
                // C's text is a pointer to `char`s, which its library may ask back as a
                // `void *`, to free (D-0238).
                (Ty::RawCStr, Ty::Ptr { .. }) => {
                    self.require_unsafe(span, "a pointer cast");
                    true
                }
                _ => false,
            };
        // A function to and from a raw pointer, `dlsym`'s or `GetProcAddress`'s: the
        // programmer's word that the address is that function, as `p as ^T` is for data
        // (spec §10.6, §15.2; the user's call, T-0094).
        // A closure, `view fn`, is two words and not an address, so it is not one of them.
        // `(fn(i32) -> i32)?` is C's pointer with `none` as null, so the cast reaches it too:
        // a null address is `none`.
        let raw_ptr = |t: &Ty| matches!(t, Ty::Ptr { .. });
        let fn_like = |t: &Ty| match t {
            Ty::Fn { view, .. } => !view,
            Ty::Optional(inner) => matches!(**inner, Ty::Fn { view: false, .. }),
            _ => false,
        };
        let ok = ok
            || match (from, to) {
                (f, t) if fn_like(f) && raw_ptr(t) => {
                    self.require_unsafe(span, "taking a function's address as a pointer");
                    true
                }
                (f, t) if raw_ptr(f) && fn_like(t) => {
                    self.require_unsafe(span, "calling an address as a function");
                    true
                }
                _ => false,
            };
        // A string's bytes, viewed; and bytes or a pointer taken as text, which nothing
        // checks is UTF-8 or terminated — `str::from_utf8` is the checked way (spec §5.3).
        let u8_slice =
            |t: &Ty| matches!(t, Ty::Slice { elem, .. } if matches!(**elem, Ty::Int(IntTy::U8)));
        let u8_ptr = |t: &Ty| matches!(t, Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } if matches!(**inner, Ty::Int(IntTy::U8)));
        ok || match (from, to) {
            (Ty::Str, t) if u8_slice(t) && !matches!(t, Ty::Slice { mutable: true, .. }) => true,
            (f, Ty::Str) if u8_slice(f) => {
                self.require_unsafe(span, "taking bytes as a `str` without checking them");
                true
            }
            (f, Ty::CStr | Ty::RawCStr) if u8_ptr(f) => {
                self.require_unsafe(span, "taking a pointer as a C string");
                true
            }
            _ => false,
        }
    }

    /// Whether a pointer to a `trait_ty`'s object can be made of a `from`: a pointer to one, or to a
    /// type that implements the trait. An object is its address and its type's functions, and
    /// nothing says which those are for any other pointer, or for an address (spec §7.6).
    fn is_object_of(&self, from: &Ty, trait_ty: &Ty) -> bool {
        let (Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }) = from else { return false };
        let to = Ty::Ptr { mutable: false, inner: Arc::new(trait_ty.clone()) };
        let from = Ty::Ptr { mutable: false, inner: inner.clone() };
        **inner == *trait_ty || self.base_convertible(&to, &from)
    }

    fn names_trait(&self, t: &Ty) -> bool {
        matches!(t, Ty::Named { sym, .. } if self.cx.res.symbol(*sym).kind == SymbolKind::Trait)
    }

    /// `as` between types that neither the language nor an `As<T>` converts (spec §10.6).
    fn refused_cast(&mut self, from: &Ty, to: &Ty, span: Span) {
        if from.is_wildcard() || to.is_wildcard() {
            return;
        }
        if matches!((from, to), (Ty::Str, Ty::CStr)) {
            self.cx.error_help(
                codes::INVALID_CAST,
                span,
                "a runtime `str` cannot become a `cstr`",
                "not a string literal",
                "a `str` has no zero after its last byte, so a C string needs a copy of it: \
                 `String(s)` makes one, which a C function's `&cstr` parameter takes as it is, \
                 and `.as_cstr()` borrows it as a `&cstr` while the `String` lives (spec §5.3). \
                 A string literal is a `cstr` as it is",
            );
            return;
        }
        let (a, b) = (self.cx.name_of(from), self.cx.name_of(to));
        // `as` on a reference converts what it refers to, so that is what an `impl` is for.
        let source = match from {
            Ty::Ref { inner, .. } => (**inner).clone(),
            t => t.clone(),
        };
        let builtin = "`as` converts between numbers, between pointers, and from an enum to its \
                       backing type";
        // Only a type someone declares can be given a conversion (spec §7.6), and a parameter
        // has the ones its bounds say. No number implements `As`, whose casts are built in, so
        // a bound on a number would be met by nothing meant.
        let object = match to {
            Ty::Ptr { inner, .. } if self.names_trait(inner) => Some(self.cx.name_of(inner)),
            _ => None,
        };
        let help = if let Some(of) = object {
            format!(
                "a `{b}` is an object and the functions its type has for `{of}`, so it is made of a \
                 pointer to a type that implements `{of}`: cast to that type first (spec §7.6)"
            )
        } else if matches!((&source, to), (Ty::Fn { .. }, Ty::Fn { .. })) {
            format!(
                "one function type becomes another through its address: `f as ^void as {b}`, \
                 inside `unsafe` (spec §10.6)"
            )
        } else if ty::is_abstract(&source) && !to.is_numeric() {
            let s = self.cx.name_of(&source);
            format!("`{s}` has only what its bounds give it: bound it, `{s}: As<{b}>` (spec §10.6)")
        } else if matches!(source, Ty::Named { .. }) || matches!(to, Ty::Named { .. }) {
            format!(
                "{builtin}; from or to any other type it calls `As<{b}>`, which `{}` does not \
                 implement (spec §10.6)",
                self.cx.name_of(&source)
            )
        } else {
            format!("{builtin} (spec §10.6)")
        };
        let d = Diagnostic::error(codes::INVALID_CAST, format!("cannot cast `{a}` to `{b}`"))
            .at(self.cx.file, span, "invalid conversion")
            .with_help(help);
        let d = self.through_usize(d, from, to, span);
        self.cx.diags.push(d);
    }

    /// The left operand of `2.0 * v` as the implementation for a number that accepts `v`
    /// takes it, or `None` when there is none (spec §11.2, T-0753). An untyped number on
    /// the left, `2 * v`, takes the type of the one number that has one: it was checked
    /// with no context and settled on its own default, which may not be it.
    fn number_on_left(
        &mut self,
        trait_name: &str,
        method: &str,
        a: &Checked,
        b: &Checked,
        lhs: &Expr,
    ) -> Option<Checked> {
        let has = |this: &mut Self, t: &Ty| {
            let before = this.cx.diags.len();
            // The one an operand does not fit is returned too, for its diagnostic: not one.
            let found = this
                .select_operator_impl(trait_name, method, t, Some(&b.ty), Span::DUMMY)
                .is_some_and(|(_, sig)| {
                    sig.params.first().is_some_and(|p| assignable(&p.ty, &b.ty))
                });
            this.cx.diags.truncate(before);
            found
        };
        if has(self, &a.ty) {
            return Some(a.clone());
        }
        if !self.literal_shaped(lhs) {
            return None;
        }
        use dz_hir::ty::FloatTy::*;
        use IntTy::*;
        let mut numbers = vec![Ty::Float(F32), Ty::Float(F64)];
        if !matches!(a.ty, Ty::Float(_)) {
            numbers.extend([I32, I64, U32, U64, I8, I16, U8, U16, Isize, Usize].map(Ty::Int));
        }
        let fits: Vec<Ty> = numbers.into_iter().filter(|t| has(self, t)).collect();
        let [t] = fits.as_slice() else { return None };
        let a = self.expr(lhs, Some(t));
        Some(self.read_operand(a, lhs))
    }
}

/// Whether both are arrays, whose lengths or elements then differ, or they would compare.
fn arrays_apart(a: &Ty, b: &Ty) -> bool {
    matches!((a.peeled_refs(), b.peeled_refs()), (Ty::Array { .. }, Ty::Array { .. }))
}
