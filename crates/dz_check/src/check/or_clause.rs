//! Optionals and the `or` clause (spec §9.4).

use super::*;

impl Body<'_, '_> {
    /// The `Nullable` implementation of `t`, when it is a handle — a struct that `null`,
    /// `== null`, `or` and `if let` treat as a pointer (spec §14.5, 18.62).
    pub(super) fn nullable(&self, t: &Ty, span: Span) -> Option<TraitRef> {
        if !matches!(t, Ty::Named { .. }) {
            return None;
        }
        let trait_sym = self.cx.prelude_trait("Nullable")?;
        let r = TraitRef { trait_sym, args: Vec::new(), span };
        self.satisfies(t, &r).then_some(r)
    }

    /// `recv.name()` through the handle's `Nullable` implementation, typed by it.
    pub(super) fn nullable_call(
        &mut self,
        r: &TraitRef,
        recv: hir::ExprId,
        recv_ty: &Ty,
        name: &str,
        span: Span,
    ) -> Checked {
        let ret = match self.cx.table.trait_method(r, recv_ty, name) {
            Some(sig) => self.subst(&sig.ret),
            None => Ty::Error,
        };
        let callee = hir::Callee::Method {
            recv,
            owner: r.trait_sym,
            name: name.to_owned(),
            method_args: Vec::new(),
        };
        self.hir.expr(span, ret, hir::ExprKind::Call { callee, args: Vec::new() })
    }

    /// `e or clause`.
    ///
    /// Three different things can fail, and this is the one eliminator for all of them: a
    /// fallible call carries an `Error`, a `T?` carries nothing, and a `^T` carries
    /// nothing. The single rule the clause must satisfy is that it produces the success
    /// type or diverges.
    pub(super) fn or_expr(
        &mut self,
        operand: &Expr,
        clause: &OrClause,
        e: &Expr,
        _expected: Option<&Ty>,
    ) -> Checked {
        // The clause's own position is what matters; the operand is a subexpression.
        let stmt_position = std::mem::replace(&mut self.stmt_position, false);
        let mut subject = self.expr(operand, None);
        // `a or b or c` where `a or b` is a `T` already, or `b` leaves: nothing is left that
        // can fail (spec §9.4).
        if matches!(operand.kind, ExprKind::Or { .. })
            && self.never_absent(&subject.ty, operand.span)
        {
            self.cx.error_help(
                codes::CHAINED_OR,
                operand.span,
                "nothing is left here for the last `or` to replace",
                "this always gives a value",
                "in a chain, `a or b or c`, each value but the last may be absent, a `T?`; a call \
                 that can fail is given a clause of its own, `a() or { b() or c }` (spec §9.4)",
            );
            subject.ty = Ty::Error;
        }
        // An `Rc`, `Weak` or `Box` is reached as a `^T` is, through a guard (spec §14.5).
        let subject = match self.guarded_handle(&subject, operand) {
            Some((guarded, _, _)) => guarded,
            None => subject,
        };
        self.or_on(subject, operand.span, clause, e, stmt_position)
    }

    /// `or` on an operand already checked: what a `parallel` block's `let` line applies to
    /// the result its call left (spec §22.3), and the rest of [`Self::or_expr`].
    pub(crate) fn or_on(
        &mut self,
        subject: Checked,
        operand_span: Span,
        clause: &OrClause,
        e: &Expr,
        stmt_position: bool,
    ) -> Checked {
        // `b or 5` with `b: &u32?` — what `^u32? or return` gives — reads the optional the
        // reference refers to, as a reference reads as its value wherever one is wanted
        // (18.35). Only plain data, as any read through a reference (D-0106): anything else
        // would be moved out of a borrow, and the C would copy its bytes and drop it twice,
        // as `found[i] or return` on a `List<Formula?>` did (T-0641).
        let subject_ty = match &subject.ty {
            Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                if !self.cx.table.plain(inner) && !inner.is_wildcard() {
                    let n = self.cx.name_of(inner);
                    self.cx.error_help(
                        codes::MOVE_OUT_OF_BORROW,
                        operand_span,
                        format!("`or` would move the value out of this `&{n}`"),
                        "a reference to an optional that cannot be copied",
                        "refer to the value instead: `if let &v = …` (spec §9.4)",
                    );
                }
                (**inner).clone()
            }
            t => t.clone(),
        };
        let mut cannot_fail = false;
        let (success, payload) = match &subject_ty {
            // A fallible call is the only shape that carries an `Error` to bind.
            Ty::Fallible(inner) => ((**inner).clone(), Some(self.cx.error_ty())),
            Ty::Optional(inner) => ((**inner).clone(), None),
            // `^T or …` is the checked pointer-to-reference conversion of §5.2: the
            // failure case is null, and the success case is the reference it becomes — as
            // writable as the pointer was, so `^mut T` gives a `&mut T` and `^T` a `&T`
            // (§18.37). Safe code: the null check is the one thing that can be checked, and
            // whether the pointee is still alive is the programmer's (§1.1).
            Ty::Ptr { mutable, inner } | Ty::OwnPtr { mutable, inner } => {
                (Ty::Ref { mutable: *mutable, inner: inner.clone() }, None)
            }
            // So is C's `^cstr` to a borrowed `&cstr` (spec §15.2, T-0112).
            Ty::RawCStr => (Ty::CStr, None),
            t if t.is_wildcard() => {
                cannot_fail = matches!(t, Ty::Error);
                (Ty::Error, None)
            }
            // `&g() or return`: a prefix binds tighter than `or`, so this refers to the call
            // before its failure is dealt with (T-1002).
            Ty::Ref { mutable, inner } if matches!(**inner, Ty::Fallible(_)) => {
                let sign = if *mutable { "&mut " } else { "&" };
                let (whole, call) = (self.cx.text(e.span), self.cx.text(operand_span));
                let help = match (whole, call.and_then(|c| c.strip_prefix('&'))) {
                    (Some(w), Some(_)) => format!(
                        "write `{sign}({})`, or bind it first with a `let` (spec §11.1)",
                        w[1..].trim_start().trim_start_matches("mut ")
                    ),
                    _ => format!(
                        "write `{sign}(f() or …)`, or bind it first with a `let` (spec §11.1)"
                    ),
                };
                self.cx.error_help(
                    codes::NOT_FALLIBLE,
                    operand_span,
                    "the `&` is taken before the `or`, of a call whose failure is not dealt with",
                    "a reference to a call that can fail",
                    help,
                );
                cannot_fail = true;
                (Ty::Error, None)
            }
            t => {
                cannot_fail = true;
                let n = self.cx.name_of(t);
                self.cx.error_help(
                    codes::NOT_FALLIBLE,
                    operand_span,
                    format!("`or` needs something that can fail, found `{n}`"),
                    "this cannot fail",
                    "`or` applies to a fallible call, a `T?`, or a `^T` (spec §9.4)",
                );
                (Ty::Error, None)
            }
        };

        // Bare `or return` means propagate, and is legal only where the enclosing
        // signature can carry the failure (spec §9.5). Reserving it for propagation is
        // what keeps "I passed this up" and "I threw this away" from sharing a spelling.
        if let OrClause::Value(v) = clause {
            if matches!(v.kind, ExprKind::Return(None)) {
                let carries = match &subject.ty {
                    Ty::Fallible(_) => self.fallible,
                    _ => matches!(self.ret, Ty::Optional(_) | Ty::Void | Ty::Error),
                };
                if self.refuse_return_in_base_init(v.span) {
                    // Said once, as the base initialiser's mistake (invariant 6).
                } else if self.leaves_defer(v.span, "return", None) {
                    // As the `defer`'s, which runs while the function is already being left.
                } else if self.leaves_pass(v.span, "return", None) {
                    // And as the `parallel for`'s, whose other passes it would skip (T-0810).
                } else if cannot_fail {
                    // The operand is the mistake, and is reported.
                } else if !carries {
                    let ret = self.cx.name_of(&self.ret.clone());
                    // An absence in a function that can fail: its author wrote `or return`
                    // because the signature carries failures, and needs to hear that `none`
                    // is not one (spec §9.5; Rust's `?` on an `Option`, T-0303).
                    let absent_in_fallible =
                        self.fallible && !matches!(subject.ty, Ty::Fallible(_));
                    let help = if matches!(subject.ty, Ty::Fallible(_)) {
                        "mark this function `!->`, or handle the failure here with a fallback or a block (spec §9.5)"
                            .to_owned()
                    } else if absent_in_fallible {
                        "this function is `!->`, which returns an `Error`, and an absence carries none: say what went wrong, `… or return error(\"…\")`, or supply a fallback (spec §9.5)"
                            .to_owned()
                    } else {
                        format!(
                            "this function returns `{ret}`, so a bare `return` has no value to give — supply a fallback instead (spec §9.5)"
                        )
                    };
                    let (message, label) = if absent_in_fallible {
                        (
                            "an absence is not a failure to pass on",
                            "`or return` would return an `Error`, and there is none here",
                        )
                    } else {
                        (
                            "the failure has nowhere to go",
                            "`or return` propagates, and this signature cannot carry it",
                        )
                    };
                    self.cx.error_help(codes::TRY_OUTSIDE_FALLIBLE, v.span, message, label, help);
                }
                // Build the node without re-reporting: the propagation rule above has
                // already said everything there is to say about this `return`.
                let c = self.hir.expr(v.span, Ty::Never, hir::ExprKind::Return(None)).id;
                return self.mk(
                    e,
                    success,
                    hir::ExprKind::Or { operand: subject.id, clause: hir::OrClause::Value(c) },
                );
            }
        }

        // `f() or return as i32`: the cast is read as part of the clause, `(return) as i32`, so
        // it converts nothing (T-1002). As is what else is written after a jump, `or return.x`.
        if let OrClause::Value(v) = clause {
            if let Some((jump, after)) = after_a_jump(v) {
                let help = match (self.cx.text(e.span), self.cx.text(after)) {
                    (Some(whole), Some(rest)) if whole.ends_with(rest) => format!(
                        "write `({}) {}` (spec §9.4)",
                        whole[..whole.len() - rest.len()].trim_end(),
                        rest.trim_start()
                    ),
                    _ => "put the whole `or` in brackets first (spec §9.4)".to_owned(),
                };
                let word = self.cx.text(jump).unwrap_or("return").to_owned();
                self.cx.error_help(
                    codes::OR_CLAUSE_TYPE,
                    after,
                    format!("this is applied to the `{word}`, not to what the `or` gives"),
                    "read as part of the `or` clause",
                    help,
                );
                let c = self.hir.expr(v.span, Ty::Error, hir::ExprKind::Error).id;
                return self.mk(
                    e,
                    Ty::Error,
                    hir::ExprKind::Or { operand: subject.id, clause: hir::OrClause::Value(c) },
                );
            }
        }

        self.or_settled.depth += 1;
        let made = self.or_clause_settled(
            subject,
            &subject_ty,
            success,
            payload,
            operand_span,
            clause,
            e,
            stmt_position,
        );
        self.or_settled.depth -= 1;
        if self.or_settled.depth == 0 {
            self.or_settled.how.clear();
        }
        made
    }

    /// The clause checked, and what the whole `or` gives. What that is follows from what the
    /// clause gives, so a clause may be checked again as what it turned out to be. An `or` inside
    /// it is checked again with it, and settles once: checked twice at each level, twenty
    /// nested ones took seconds.
    #[allow(clippy::too_many_arguments)]
    fn or_clause_settled(
        &mut self,
        subject: Checked,
        subject_ty: &Ty,
        success: Ty,
        payload: Option<Ty>,
        operand_span: Span,
        clause: &OrClause,
        e: &Expr,
        stmt_position: bool,
    ) -> Checked {
        let key = std::ptr::from_ref(clause) as usize;
        let known = self.or_settled.how.get(&key).filter(|(of, _)| of == subject_ty);
        let known = known.map(|(_, how)| how.clone());
        let from = (self.hir.mark(), self.cx.diags.len(), self.unsafe_reported.len());
        let again = |s: &mut Self| {
            s.hir.rollback(from.0);
            s.cx.diags.truncate(from.1);
            s.unsafe_reported.truncate(from.2);
        };
        let at = or_clause_span(clause);
        let check = |s: &mut Self, wanted: &Ty| {
            s.or_clause(clause, &subject, payload.as_ref(), wanted, stmt_position)
        };
        // `a or b` with both a `T?`: the first that holds a value, and `none` where neither
        // does (spec §9.4, D-0215).
        let whole = Ty::Optional(Arc::new(success.clone()));
        let mut first = None;
        let mut first_is_gone = false;
        let how = match known {
            Some(how) => how,
            None => {
                let (made, got) = check(self, &success);
                let stays = self.or_stays_optional(subject_ty, &success, &got);
                // `a or { if c { b } else { none } }`: a `none` has no type where a `T` is
                // wanted.
                let untyped = matches!(subject_ty, Ty::Optional(_)) && self.cx.diags.len() > from.1;
                // `.Idle` names a variant of the value, and is a mistake where a reference is
                // wanted.
                let errors = self.cx.diags.len();
                let failed = errors > from.1;
                let copies = self.or_copies(&subject, &success, &got, failed);
                let mut how = OrGives::Success;
                if stays {
                    how = OrGives::Optional;
                } else {
                    if untyped {
                        again(self);
                        let (_, given) = check(self, &whole);
                        let given = self.subst(&given);
                        let fits = matches!(given, Ty::Optional(_)) && assignable(&whole, &given);
                        // Or a mistake of its own beside that one.
                        if fits && self.cx.diags.len() < errors {
                            how = OrGives::Optional;
                        }
                    }
                    if let (OrGives::Success, Some(wanted)) = (&how, copies) {
                        let mut copied = !failed;
                        if failed {
                            again(self);
                            let (_, got) = check(self, &wanted);
                            let got = self.subst(&got);
                            let fits = !got.is_wildcard() && assignable(&wanted, &got);
                            let refers =
                                matches!(got, Ty::Ref { .. }) && !matches!(wanted, Ty::Ref { .. });
                            copied = !refers
                                && !matches!(got, Ty::Never)
                                && (fits || self.cx.diags.len() == from.1);
                        }
                        if copied {
                            how = OrGives::Copy(wanted);
                        }
                    }
                }
                // Static text beside other text is text (spec §5.3, D-0277), as the arms of an `if`
                // are, and in a copy of it too, whose clause is checked again for a literal.
                let held = match &how {
                    OrGives::Success if failed || !assignable(&success, &got) => Some(&success),
                    OrGives::Copy(t) => Some(t),
                    _ => None,
                };
                let held = held.map(|t| self.subst(t));
                let text = held.as_ref().map(|t| ty::replace(t, &Ty::ConstStr, &Ty::Str));
                if let (Some(held), Some(text)) = (held, text) {
                    if text != held && ty::is_a(&text, &held) {
                        first_is_gone = true;
                        let mut fits = |wanted: &Ty| {
                            again(self);
                            let (_, got) = check(self, wanted);
                            let got = self.subst(&got);
                            assignable(wanted, &got) && self.cx.diags.len() == from.1
                        };
                        if !fits(&held) && fits(&text) {
                            how = match how {
                                OrGives::Copy(_) => OrGives::Copy(text),
                                _ => OrGives::Text(text),
                            };
                        }
                    }
                }
                if matches!(how, OrGives::Success) && !failed && !first_is_gone {
                    first = Some((made, got));
                } else {
                    again(self);
                }
                self.or_settled.how.insert(key, (subject_ty.clone(), how.clone()));
                how
            }
        };
        let mut success = success;
        match how {
            OrGives::Success => {}
            OrGives::Text(text) => success = text,
            OrGives::Optional => {
                let (made, given) = check(self, &whole);
                self.expect_or_clause(&whole, &given, at);
                let kind = hir::ExprKind::Or { operand: subject.id, clause: made };
                return self.mk(e, whole, kind);
            }
            // Checked as what the `or` gives, which a literal takes its type from.
            OrGives::Copy(wanted) => {
                let (copied, got) = check(self, &wanted);
                self.expect_or_clause(&wanted, &got, at);
                return self.or_copied(subject, operand_span, copied, wanted, e);
            }
        }
        let (hir_clause, got) = match first {
            Some(first) => first,
            None => check(self, &success),
        };
        if !self.expect_or_clause(&success, &got, at) && matches!(got, Ty::Fallible(_)) {
            // Another `or` after it, as in `a() or b() or 0`, would only say it again.
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }

        // `or ignore` discards, so the expression yields nothing at all — and where a value
        // was wanted that has just been reported, so it is an error type rather than a
        // `void` for the binding to be reported against a second time.
        let ty = match clause {
            OrClause::Ignore(_) if !stmt_position => Ty::Error,
            OrClause::Ignore(_) => Ty::Void,
            _ => success,
        };
        self.mk(e, ty, hir::ExprKind::Or { operand: subject.id, clause: hir_clause })
    }

    /// The clause, checked where a `success` is wanted, and the type of what it gives: `Never`
    /// where it gives nothing.
    fn or_clause(
        &mut self,
        clause: &OrClause,
        subject: &Checked,
        payload: Option<&Ty>,
        success: &Ty,
        stmt_position: bool,
    ) -> (hir::OrClause, Ty) {
        match clause {
            OrClause::Value(v) => {
                // `or return`, `or break`, `or continue` and `or panic!(…)` arrive here as
                // the diverging expressions they are, and `Never` satisfies anything — so
                // divergence needs no special case, only the type rule.
                let c = self.expr(v, Some(success));
                (hir::OrClause::Value(c.id), c.ty)
            }
            OrClause::Block { binding, body } => {
                self.push();
                let local = match binding {
                    Some(b) => {
                        if payload.is_none() && !subject.ty.is_wildcard() {
                            let n = self.cx.name_of(&subject.ty);
                            self.cx.error_help(
                                codes::OR_CLAUSE_TYPE,
                                b.span,
                                format!("`{n}` has no failure value to bind as `{}`", b.name),
                                "nothing to bind here",
                                "only a fallible call carries an `Error`; write `or { … }` \
                                 with no binding (spec §9.4)",
                            );
                        }
                        let bound = payload.cloned().unwrap_or(Ty::Error);
                        Some(self.bind(&b.name, bound, false, LocalKind::Binding, b.span))
                    }
                    None => None,
                };
                self.or_blocks.push(OrBlock::default());
                let c = self.block(body, Some(success));
                let marks = self.or_blocks.pop().expect("this clause's own entry");
                if let (Ty::Fallible(_), None, Some(at), false) =
                    (&subject.ty, binding, marks.returns, marks.ignored)
                {
                    self.warn_error_dropped(at);
                }
                self.pop();
                // A block that ends with no value gives none, which only a statement can do with:
                // `let v = f() or { log() }` left `v` unset (T-1558). One that leaves is `Never`.
                let ty = match c.ty {
                    Ty::Void if stmt_position => Ty::Never,
                    ty => ty,
                };
                (hir::OrClause::Block { binding: local, body: c.id }, ty)
            }
            // `or ignore` produces nothing, so it is legal only where nothing is wanted.
            OrClause::Ignore(span) => {
                if !stmt_position {
                    self.cx.error_help(
                        codes::IGNORE_PRODUCES_NO_VALUE,
                        *span,
                        "`ignore` produces no value",
                        "nothing to bind here",
                        "`or ignore` is statement position only; to keep a value supply a \
                         fallback instead (spec §9.4)",
                    );
                }
                (hir::OrClause::Ignore, Ty::Never)
            }
            OrClause::Unreachable(_) => (hir::OrClause::Unreachable, Ty::Never),
        }
    }

    /// Whether nothing of type `t` can be missing, so an `or` after it has nothing to do.
    fn never_absent(&self, t: &Ty, span: Span) -> bool {
        let t = self.subst(t);
        let fails = matches!(
            t.peeled_refs(),
            Ty::Optional(_) | Ty::Fallible(_) | Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr
        );
        !fails && !t.is_wildcard() && self.nullable(t.peeled_refs(), span).is_none()
    }

    /// Whether `a or b` is a `T?` still: `a` is one, or a reference to one, and so is what `b`
    /// gives (spec §9.4, D-0215).
    fn or_stays_optional(&self, subject: &Ty, success: &Ty, got: &Ty) -> bool {
        let (success, got) = (self.subst(success), self.subst(got));
        // `kept[i]`, a reference to an optional, is read where it can be copied.
        let read = match &got {
            Ty::Ref { inner, .. } if self.cx.table.plain(inner) => &**inner,
            t => t,
        };
        matches!(subject, Ty::Optional(_))
            && !assignable(&success, &got)
            && matches!(read, Ty::Optional(held) if assignable(&success, held))
    }

    /// The type `m.get(&k) or 0` has where the left side gives a `success`, a reference to
    /// plain data, and the clause a value, `got`: the value read out of the reference, or the
    /// clause's (spec §9.4, D-0189). `None` where the `or` gives the reference. `failed` is
    /// whether the clause was a mistake where a `success` was wanted.
    fn or_copies(&self, subject: &Checked, success: &Ty, got: &Ty, failed: bool) -> Option<Ty> {
        let (Ty::Ref { inner, .. }, got) = (self.subst(success), self.subst(got)) else {
            return None;
        };
        // A container of `&i32` gives a `&` of one, and a value beside it is the number (T-1341).
        let inner = match got {
            Ty::Ref { .. } => (*inner).clone(),
            _ => inner.peeled_refs().clone(),
        };
        // And a `&` beside it is another such reference: the one in the container, read out.
        if matches!((&inner, &got), (Ty::Ref { mutable: false, .. }, Ty::Ref { .. }))
            && !assignable(&self.subst(success), &got)
        {
            let read = !matches!(subject.ty, Ty::Fallible(_)) && assignable(&inner, &got);
            return read.then_some(inner);
        }
        let refers = matches!(&got, Ty::Ref { .. } | Ty::Never) && !failed;
        // A failed call's `Error` is not an absence, and nothing binds it here.
        if refers || matches!(subject.ty, Ty::Fallible(_)) || !self.cx.table.plain(&inner) {
            return None;
        }
        // Text a map of `const &str` gives, or a literal: one that may die is refused as such.
        let text = matches!((&inner, &got), (Ty::ConstStr, Ty::Str));
        let number = inner.is_numeric() && matches!(got, Ty::IntLit | Ty::FloatLit);
        // `m.get(&k) or spare`, a `(&T)?` and a `T?`: the value, if either has one.
        if matches!(&got, Ty::Optional(held) if assignable(&inner, held)) {
            return Some(got);
        }
        (text || number || failed || assignable(&inner, &got)).then_some(inner)
    }

    /// `m.get(&k) or 0`, giving a copy: `if let v = m.get(&k) { v } else { 0 }`, which is what
    /// it is built as, so everything that follows a value follows this one.
    fn or_copied(
        &mut self,
        subject: Checked,
        at: Span,
        clause: hir::OrClause,
        ty: Ty,
        e: &Expr,
    ) -> Checked {
        let bound = match &subject.ty {
            Ty::Optional(r) => (**r).clone(),
            Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } => (**inner).clone(),
            _ => Ty::Error,
        };
        let through = matches!(bound, Ty::Ref { .. });
        let binding = self.hir.local("_value", bound.clone(), false, at, LocalKind::Let);
        let mut value = self.hir.expr(at, bound, hir::ExprKind::Local(binding));
        if through {
            let read = match &ty {
                Ty::Optional(held) => (**held).clone(),
                t => t.clone(),
            };
            value = self.read_to(at, value, |t| assignable(&read, t));
        }
        let stmt = self.hir.stmt(at, hir::StmtKind::Expr(value.id));
        let then = self.hir.block(at, vec![stmt]);
        let other = match clause {
            hir::OrClause::Value(v) => {
                let stmt = self.hir.stmt(e.span, hir::StmtKind::Expr(v));
                self.hir.block(e.span, vec![stmt])
            }
            hir::OrClause::Block { body, .. } => body,
            // Neither gives a value, so the `or` gave the reference.
            hir::OrClause::Ignore | hir::OrClause::Unreachable => self.hir.block(at, vec![]),
        };
        let kind =
            hir::ExprKind::IfLet { binding, operand: subject.id, then, else_branch: Some(other) };
        self.mk(e, ty, kind)
    }

    /// The clause's own type rule, reported against the clause rather than the operand. `false`
    /// where it is broken.
    fn expect_or_clause(&mut self, expected: &Ty, actual: &Ty, span: Span) -> bool {
        let mut expected = self.subst(expected);
        let actual = self.subst(actual);
        if matches!(actual, Ty::Never) || assignable(&expected, &actual) {
            return !self.refuse_lending_its_own(&expected, &actual, span);
        }
        // A fallible fallback — `a() or b()` where `b` can fail too. Nesting is a real
        // thing to want; it just has to be written out, so that each failure has a clause
        // that is plainly its own.
        if let Ty::Fallible(_) = &actual {
            self.cx.error_help(
                codes::UNUSED_RESULT,
                span,
                "this fallback can fail too, and its failure is not consumed",
                "this may fail",
                "give it a clause of its own: `a() or { b() or <fallback> }` (spec §9.4)",
            );
            return false;
        }
        // A value beside a reference to plain data is held to what the `or` would give.
        if let Ty::Ref { inner, .. } = &expected {
            let value = !matches!(actual, Ty::Ref { .. }) && !assignable(inner, &actual);
            if value && self.cx.table.plain(inner) {
                expected = (**inner).clone();
            }
        }
        let (x, a) = (self.cx.name_of(&expected), self.cx.name_of(&actual));
        // `names.first() or String("none")`: the left side refers to a value that is not plain
        // data, and the fallback is one. Neither is copied, nor given a place, silently
        // (D-0189).
        let help = match &expected {
            Ty::Ref { inner, .. } if assignable(inner, &actual) => format!(
                "this `or` gives a reference to the value where it lives, `{x}`, and a fallback \
                 that is a value lives nowhere; clone the one that is there, `if let &v = … \
                 {{ v.clone() }} else {{ … }}`, or refer to a fallback that is kept, `or &other` \
                 (spec §9.4)"
            ),
            _ => "an `or` clause must produce the success type or diverge (spec §9.4)".to_owned(),
        };
        self.cx.error_help(
            codes::OR_CLAUSE_TYPE,
            span,
            format!("this `or` clause produces `{a}`, but `{x}` is needed"),
            format!("this is `{a}`"),
            help,
        );
        false
    }
}

/// What an `or` gives.
#[derive(Clone)]
enum OrGives {
    /// What its left side holds, or a reference to it.
    Success,
    /// A `T?`, as both sides are.
    Optional,
    /// A copy of what the left side refers to, of this type.
    Copy(Ty),
    /// What its left side holds, read as text that may die, as what the clause gives is.
    Text(Ty),
}

/// What each `or` in the clauses being checked was found to give, by its clause, with the type of
/// its left side. Forgotten once the outermost is done.
#[derive(Default)]
pub(super) struct OrSettled {
    depth: usize,
    how: HashMap<usize, (Ty, OrGives)>,
}

/// Where a clause starts with a `return`, `break` or `continue` that takes no value and goes on
/// past it: the jump, and what is written after it.
fn after_a_jump(clause: &Expr) -> Option<(Span, Span)> {
    let mut e = clause;
    loop {
        e = match &e.kind {
            ExprKind::Return(None) | ExprKind::Break { .. } | ExprKind::Continue { .. }
                if e.span != clause.span =>
            {
                return Some((e.span, Span { start: e.span.end, end: clause.span.end }));
            }
            ExprKind::Cast { expr, .. } => expr,
            ExprKind::Binary { lhs, .. } => lhs,
            ExprKind::Field { base, .. } => base,
            _ => return None,
        };
    }
}

pub(super) fn fallible_result(sig: &FnSig, ret: Ty) -> Ty {
    if sig.fallible {
        Ty::Fallible(Arc::new(ret))
    } else {
        ret
    }
}

/// Where a clause's value is written, which a wrong type is reported at.
fn or_clause_span(clause: &OrClause) -> Span {
    match clause {
        OrClause::Value(v) => v.span,
        OrClause::Block { body, .. } => body.span,
        OrClause::Ignore(span) | OrClause::Unreachable(span) => *span,
    }
}
