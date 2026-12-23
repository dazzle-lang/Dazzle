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
        let subject = self.expr(operand, None);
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
            t if t.is_wildcard() => (Ty::Error, None),
            t => {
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

        let hir_clause = match clause {
            OrClause::Value(v) => {
                // `or return`, `or break`, `or continue` and `or panic!(…)` arrive here as
                // the diverging expressions they are, and `Never` satisfies anything — so
                // divergence needs no special case, only the type rule.
                let c = self.expr(v, Some(&success));
                if !matches!(c.ty, Ty::Never) {
                    self.expect_or_clause(&success, &c.ty, v.span);
                }
                hir::OrClause::Value(c.id)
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
                        let bound = payload.clone().unwrap_or(Ty::Error);
                        Some(self.bind(&b.name, bound, false, LocalKind::Binding, b.span))
                    }
                    None => None,
                };
                self.or_blocks.push(OrBlock::default());
                let c = self.block(body, Some(&success));
                let marks = self.or_blocks.pop().expect("this clause's own entry");
                if !matches!(c.ty, Ty::Never | Ty::Void) {
                    self.expect_or_clause(&success, &c.ty, body.span);
                }
                if let (Ty::Fallible(_), None, Some(at), false) =
                    (&subject.ty, binding, marks.returns, marks.ignored)
                {
                    self.warn_error_dropped(at);
                }
                self.pop();
                hir::OrClause::Block { binding: local, body: c.id }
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
                hir::OrClause::Ignore
            }
            OrClause::Unreachable(_) => hir::OrClause::Unreachable,
        };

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

    /// The clause's own type rule, reported against the clause rather than the operand.
    fn expect_or_clause(&mut self, expected: &Ty, actual: &Ty, span: Span) {
        let expected = self.subst(expected);
        let actual = self.subst(actual);
        if assignable(&expected, &actual) {
            return;
        }
        // A fallible fallback — `a() or b()` where `b` can fail too. Nesting is a real
        // thing to want; it just has to be written out, because an `or` always produces
        // the success type and so can never be chained onto.
        if let Ty::Fallible(_) = &actual {
            self.cx.error_help(
                codes::UNUSED_RESULT,
                span,
                "this fallback can fail too, and its failure is not consumed",
                "this may fail",
                "give it a clause of its own: `a() or { b() or <fallback> }` (spec §9.4)",
            );
            return;
        }
        let (x, a) = (self.cx.name_of(&expected), self.cx.name_of(&actual));
        // A value where the success side is a reference to one, `entity.health or 7`: a
        // handle's or a pointer's `or` hands back the value where it lives, and `7` lives
        // nowhere. The user kept the refusal (T-0003); `if let` copies the value out.
        let help = match &expected {
            Ty::Ref { inner, .. } if assignable(inner, &actual) => format!(
                "this `or` reaches the value where it lives, a `{x}`, and a fallback value lives \
                 nowhere; to copy the value out or take the fallback, write `if let v = \
                 <handle> {{ v }} else {{ <fallback> }}` (spec §9.4)"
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
    }
}

pub(super) fn fallible_result(sig: &FnSig, ret: Ty) -> Ty {
    if sig.fallible {
        Ty::Fallible(Rc::new(ret))
    } else {
        ret
    }
}
