//! Operators through traits (spec §11.2).

use super::*;

/// How two texts are joined, where `+` was written.
pub(super) const JOINING_TEXT: &str =
    "two texts are joined into a new one by `format!(\"{}{}\", a, b)`, \
     and `s += b` adds `b` at the end of a `String` (spec §12.9, §14.2)";

impl Body<'_, '_> {
    pub(super) fn needs_operator_trait(&self, t: &Ty) -> bool {
        match t {
            Ty::Param(_) | Ty::Assoc(_) => true,
            Ty::Named { sym, .. } => matches!(
                self.cx.table.get(*sym),
                Some(ItemSig::Struct(_)) | Some(ItemSig::Union { .. })
            ),
            _ => false,
        }
    }

    /// The `Rhs` of whichever implementation of `trait_name` accepts `arg` (spec §11.2).
    ///
    /// Used as the expected type when the right operand is checked for real, so an untyped
    /// literal settles on the implementation's type rather than on its own default.
    pub(super) fn operator_rhs_type(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Ty,
        arg: &Ty,
    ) -> Option<Ty> {
        // A probe: the real call reports an ambiguity, so this one must not as well — and
        // an ambiguous operand is left untyped, or the real call would see it already
        // settled on the first implementation and have nothing to report.
        let before = self.cx.diags.len();
        let found = self.select_operator_impl(trait_name, method, recv, Some(arg), Span::DUMMY);
        let ambiguous = self.cx.diags.len() > before;
        self.cx.diags.truncate(before);
        if ambiguous {
            return None;
        }
        let (_, sig) = found?;
        sig.params.first().map(|p| p.ty.clone())
    }

    /// Which implementation of an operator's trait applies to this pair of operands.
    ///
    /// A type may implement `Mul<f32>` and `Mul<Vec2>` both, so the applicable one is the
    /// one whose `Rhs` accepts the right operand — not one built from the operand's type,
    /// which would miss `v * 3` where the literal is still untyped (spec §11.2).
    pub(super) fn select_operator_impl(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Ty,
        arg: Option<&Ty>,
        span: Span,
    ) -> Option<(TraitRef, FnSig)> {
        let trait_sym = self.cx.prelude_trait(trait_name)?;
        let self_ty = recv.peeled().clone();
        let declared = self.declared_traits_of(&self_ty);
        let found: Vec<(TraitRef, FnSig)> = self
            .cx
            .table
            .trait_closure(&declared, &self_ty)
            .into_iter()
            .filter(|r| r.trait_sym == trait_sym)
            .filter_map(|r| {
                let sig = self.cx.table.trait_method(&r, &self_ty, method)?;
                Some((r, sig))
            })
            .collect();
        if found.is_empty() {
            return None;
        }
        // An implementation that does not accept this operand is still returned when it is
        // the only one: the argument check then names both types, the better diagnostic.
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
        let i = self.pick_overload(&sigs, arg, span, method);
        let several = sigs.len() > 1;
        found.into_iter().nth(i).map(|(r, mut sig)| {
            // What several give for an operand with a mistake in it is not known (T-1266).
            if several && arg.is_some_and(Ty::is_error) {
                sig.ret = Ty::Error;
            }
            (r, sig)
        })
    }

    /// A method by name, read through `sym`'s instantiation — and when `sym` has several of
    /// that name, the one whose first parameter the first argument fits (spec §18.27).
    /// The method `name` of `sym` that a call with `args` reaches, and its method key when
    /// the name has several, which a call records (`mark_method_key`, T-0017).
    ///
    /// `recv_mut` is whether the receiver can be written, for a method call: a C++ class's
    /// `const` and non-`const` overloads with the same parameters are told apart by it, as
    /// C++ tells them apart by the object's constness (spec §15.3).
    pub(super) fn method_by_args(
        &mut self,
        sym: SymbolId,
        type_args: &[Ty],
        name: &str,
        args: &[Expr],
        span: Span,
        recv_mut: Option<bool>,
    ) -> Option<(FnSig, Option<String>)> {
        let keys = self.cx.table.methods_sig(sym)?.overloads.get(name)?.clone();
        // A method of `Buffer<f32>` has `f32` wherever it wrote `T`.
        let found: Vec<(String, FnSig)> = keys
            .iter()
            .filter_map(|k| Some((k.clone(), self.cx.table.methods_sig(sym)?.methods.get(k)?)))
            .map(|(k, s)| (k, self.cx.instantiate_sig(sym, type_args, s)))
            .collect();
        if found.len() <= 1 {
            return found.into_iter().next().map(|(_, s)| (s, None));
        }
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
        // A C++ class's overloads are chosen as its free functions' are, by how many
        // arguments the call gives and then by their types (spec §15.3): C++ overloads on
        // arity, `widest(a, b)` and `widest(a, b, c)`, where Dazzle's own never do.
        let i = if self.cx.ws.module(self.cx.res.symbol(sym).module).foreign.is_some() {
            // `GetBodyInterface()` and `GetBodyInterface() const`: the receiver chooses.
            let twin = |i: usize| {
                (0..sigs.len()).any(|j| {
                    j != i
                        && sigs[j].is_mut != sigs[i].is_mut
                        && sigs[j].params.len() == sigs[i].params.len()
                        && sigs[j].params.iter().zip(&sigs[i].params).all(|(a, b)| a.ty == b.ty)
                })
            };
            let kept: Vec<usize> = match recv_mut {
                Some(m) => (0..sigs.len()).filter(|&i| !twin(i) || sigs[i].is_mut == m).collect(),
                None => (0..sigs.len()).collect(),
            };
            let narrowed: Vec<FnSig> = kept.iter().map(|&i| sigs[i].clone()).collect();
            kept[self.pick_by_args(&narrowed, args, span, &format!("`{name}`"), true)]
        } else {
            let arg = args.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&sigs, arg.as_ref(), span, name)
        };
        found.into_iter().nth(i).map(|(k, s)| (s, Some(k)))
    }

    /// Find the trait method an operator dispatches to, and build the call (spec §11.2).
    ///
    /// `None` means the operand does not implement the trait; the caller reports that,
    /// because only it knows which operator was written.
    pub(super) fn operator_call(
        &mut self,
        trait_name: &str,
        method: &str,
        recv: &Checked,
        arg: Option<&Checked>,
        arg_expr: Option<&Expr>,
        span: Span,
    ) -> Option<Checked> {
        let arg_ty = arg.map(|a| a.ty.clone());
        let (r, sig) =
            self.select_operator_impl(trait_name, method, &recv.ty, arg_ty.as_ref(), span)?;
        let recv = &self.read_to_one(span, recv.clone());
        let trait_sym = r.trait_sym;
        // A C++ operator from a header no recipe vouches for may keep the object it is
        // given, as any C++ method may (spec §15.2, D-0094), and one its recipe does not
        // mark `thread_safe` runs on the main thread only (§22.5). `sig` is the trait's, so
        // the implementation says which.
        let imp = self.cx.table.impl_of(&r, recv.ty.peeled()).and_then(|(idx, _)| {
            let imp = &self.cx.table.impls()[idx];
            imp.foreign.and(imp.methods.get(method).cloned())
        });
        if let Some(f) = imp {
            let name = format!("{trait_name}::{method}");
            self.require_unsafe_call(span, &f, &name);
            self.note_main_thread_call(span, &f, &name);
        }

        let mut arg_ids = Vec::new();
        if let (Some(a), Some(e)) = (arg, arg_expr) {
            let want = sig.params.first().map(|p| p.ty.clone()).unwrap_or(Ty::Error);
            // `Eq::eq` takes `&Self`, so borrow the operand rather than passing it —
            // otherwise a move-only type would be consumed by `==`. A temporary has nothing
            // to borrow and nothing to consume, so it goes by value and C++ binds it to the
            // `const T&` parameter itself.
            let id = match (&want, self.place_mutability(e).is_some()) {
                // `a == Vec3{…}`: a temporary goes by value, bound by C++ to the `const T&`.
                (Ty::Ref { mutable: false, inner }, false) if assignable(inner, &a.ty) => a.id,
                (Ty::Ref { mutable: false, .. }, true) => {
                    self.hir
                        .expr(
                            e.span,
                            Ty::reference(false, a.ty.clone()),
                            hir::ExprKind::Ref { mutable: false, place: a.id, temporary: false },
                        )
                        .id
                }
                _ => {
                    self.expect(&want, &a.ty, e.span);
                    a.id
                }
            };
            arg_ids.push(id);
        }

        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: trait_sym,
            name: method.to_owned(),
            method_args: Vec::new(),
        };
        let node =
            self.hir.expr(span, sig.ret.clone(), hir::ExprKind::Call { callee, args: arg_ids });
        Some(node)
    }

    /// `a == b` and `a < b` on a user type (spec §11.2).
    ///
    /// `==`/`!=` go to `Eq::eq`. The four orderings go to `Ord::cmp` and then compare its
    /// `Ordering` against the variant that answers the question — so a type implements one
    /// method and gets four operators, and `<` and `>=` cannot disagree with each other.
    pub(super) fn comparison_through_trait(
        &mut self,
        op: BinaryOp,
        a: &Checked,
        b: &Checked,
        rhs: &Expr,
        e: &Expr,
    ) -> Checked {
        use BinaryOp::*;
        let equality = matches!(op, Eq | Ne);
        let (trait_name, method) = if equality { ("Eq", "eq") } else { ("Ord", "cmp") };
        let Some(call) = self.operator_call(trait_name, method, a, Some(b), Some(rhs), e.span)
        else {
            self.operator_needs_trait(op.as_str(), a.ty.peeled(), trait_name, e.span);
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };

        if equality {
            // `!=` is `!eq(...)`; there is no separate `ne` to get out of step with `eq`.
            return match op {
                Ne => self.mk(
                    e,
                    Ty::Bool,
                    hir::ExprKind::Unary { op: UnaryOp::Not, operand: call.id },
                ),
                _ => call,
            };
        }

        // `cmp` yields an `Ordering`; each operator is one comparison against one variant.
        // `<` and `>` test for the variant, `<=` and `>=` test for its opposite.
        let (variant, negate) = match op {
            Lt => ("Less", false),
            Gt => ("Greater", false),
            Le => ("Greater", true),
            _ => ("Less", true),
        };
        let Some(ordering) = self.cx.prelude_enum("Ordering") else {
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };
        let index = match self.cx.table.get(ordering) {
            Some(ItemSig::Enum { variants, .. }) => variants.iter().position(|v| v.name == variant),
            _ => None,
        };
        let Some(index) = index else {
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };
        let want = self.hir.expr(
            e.span,
            Ty::plain(ordering),
            hir::ExprKind::EnumVariant { owner: ordering, index },
        );
        self.mk(
            e,
            Ty::Bool,
            hir::ExprKind::Binary { op: if negate { Ne } else { Eq }, lhs: call.id, rhs: want.id },
        )
    }

    /// An operator its operand's type does not provide (spec §11.2).
    /// `a += b` where `a` is not a number: `a.add_assign(b)`, through the trait the operator
    /// names, which changes `a` in place (spec §11.2, D-0131). The value is evaluated first,
    /// as for every assignment (§18.49), into a local no source can name, then the call is
    /// made on the place: `{ let rhs·assign = b; a.add_assign(rhs·assign) }`.
    pub(super) fn assign_through_trait(
        &mut self,
        op: AssignOp,
        target: &Checked,
        target_ast: &Expr,
        value: &Expr,
        span: Span,
    ) -> hir::StmtKind {
        let (trait_name, method) = match op {
            AssignOp::Sub => ("SubAssign", "sub_assign"),
            AssignOp::Mul => ("MulAssign", "mul_assign"),
            AssignOp::Div => ("DivAssign", "div_assign"),
            AssignOp::Rem => ("RemAssign", "rem_assign"),
            _ => ("AddAssign", "add_assign"),
        };
        if op == AssignOp::Add {
            if let Some(appended) = self.append_format(target, target_ast, value) {
                return appended;
            }
        }
        // As `v * 2` is checked (spec §11.2): once to see which implementation applies, then
        // against its `Rhs`, so the `2` of `v *= 2` is the `f32` of `MulAssign<f32>` and
        // not an `i32` handed to `MulAssign<Vec2>` (T-0753).
        let probe = self.expr_quiet(value);
        let want = self.operator_rhs_type(trait_name, method, &target.ty, &probe);
        self.push();
        let v = self.expr(value, want.as_ref());
        self.require_mutable(target_ast);
        let rhs = self.bind("rhs·assign", v.ty.clone(), false, LocalKind::Let, value.span);
        let held = hir::StmtKind::Let { local: Some(rhs), init: Some(v.id) };
        let held = self.hir.stmt(value.span, held);
        let read = self.hir.expr(value.span, v.ty.clone(), hir::ExprKind::Local(rhs)).id;
        let arg = Checked { ty: v.ty.clone(), id: read };
        // What the type takes on the right, so a value none of them accepts is named as
        // such, not as a mismatch with whichever implementation was nearest.
        let accepted = self.assign_operands(trait_name, method, &target.ty);
        let fits = v.ty.is_wildcard() || accepted.iter().any(|t| assignable(t, &v.ty));
        let call = if fits {
            self.operator_call(trait_name, method, target, Some(&arg), Some(value), span)
        } else {
            None
        };
        self.pop();
        let Some(call) = call else {
            if !v.ty.is_wildcard() {
                let shown = self.cx.name_of(target.ty.peeled());
                let rhs_ty = self.cx.name_of(&v.ty);
                let o = op.as_str();
                let takes: Vec<String> =
                    accepted.iter().map(|t| format!("`{}`", self.cx.name_of(t))).collect();
                let help = if takes.is_empty() {
                    format!(
                        "on a type that is not a number, `{o}` is its `{trait_name}` (spec \
                         §11.2): implement `impl {trait_name}<{rhs_ty}> for {shown} {{ … }}`"
                    )
                } else {
                    format!(
                        "`{shown}` takes {} on the right of `{o}` (spec §11.2)",
                        takes.join(", ")
                    )
                };
                self.cx.error_help(
                    codes::INVALID_OPERANDS,
                    target_ast.span,
                    format!("`{o}` cannot be applied to `{shown}` with a `{rhs_ty}`"),
                    format!("`{shown}` does not implement `{trait_name}<{rhs_ty}>`"),
                    help,
                );
            }
            return hir::StmtKind::Error;
        };
        let call = self.hir.stmt(span, hir::StmtKind::Expr(call.id));
        let block = self.hir.block(span, vec![held, call]);
        let block = self.hir.expr(span, Ty::Void, hir::ExprKind::Block(block)).id;
        hir::StmtKind::Expr(block)
    }

    /// The right-hand types `recv`'s implementations of the operator trait `trait_name` take,
    /// found as `select_operator_impl` finds them, and reporting nothing.
    pub(super) fn assign_operands(&mut self, trait_name: &str, method: &str, recv: &Ty) -> Vec<Ty> {
        let Some(trait_sym) = self.cx.prelude_trait(trait_name) else { return Vec::new() };
        let self_ty = recv.peeled().clone();
        let declared = self.declared_traits_of(&self_ty);
        self.cx
            .table
            .trait_closure(&declared, &self_ty)
            .into_iter()
            .filter(|r| r.trait_sym == trait_sym)
            .filter_map(|r| self.cx.table.trait_method(&r, &self_ty, method))
            .filter_map(|sig| sig.params.first().map(|p| p.ty.clone()))
            .collect()
    }

    /// Whether `==` on `t` is the machine's own: a number, `bool`, `char`, an enum or text,
    /// so an optional of it compares with a value of it directly (D-0132).
    pub(super) fn machine_comparable(&self, t: &Ty) -> bool {
        matches!(
            t,
            Ty::Int(_)
                | Ty::Float(_)
                | Ty::Bool
                | Ty::Char
                | Ty::Str
                | Ty::ConstStr
                | Ty::IntLit
                | Ty::FloatLit
        ) || self.cx.table.is_enum(t)
    }

    /// `name == "key"`: a `String` against a `&str`, which the text in it is viewed as (T-1245).
    pub(super) fn string_beside_text(&self, a: (&Expr, &Ty), b: (&Expr, &Ty)) -> Option<String> {
        let text = |t: &Ty| matches!(t.peeled_refs(), Ty::Str | Ty::ConstStr);
        let string = |t: &Ty| self.is_text(t) && !text(t);
        let owned = match () {
            _ if string(a.1) && text(b.1) => a.0,
            _ if string(b.1) && text(a.1) => b.0,
            _ => return None,
        };
        let written = self.cx.text(owned.span).filter(|w| !w.contains('\n')).unwrap_or("s");
        Some(format!("compare the text in it: `{written}.as_str()` is a `&str` (spec §5.3)"))
    }

    pub(super) fn operator_needs_trait(&mut self, op: &str, t: &Ty, trait_name: &str, span: Span) {
        let shown = self.cx.name_of(t);
        let skipped = self
            .cx
            .prelude_trait(trait_name)
            .and_then(|tr| Some((tr, self.cx.table.not_inherited_from(t, tr)?)));
        // A type parameter is given a trait by its bound, not by an `impl` (T-0593).
        let help = if let Some((tr, base)) = skipped {
            self.cx.not_inherited_help(t, tr, base)
        } else if op == "+" && self.is_text(t) {
            JOINING_TEXT.to_owned()
        } else if let Some(help) = self.held_help(t) {
            help
        } else if let (Ty::Tuple(_), "Eq") = (t, trait_name) {
            "the tuple of a pack has `==` where each of the pack's types has: bound it, `..A: Eq` \
             (spec §8.7)"
                .to_owned()
        } else if matches!(
            t,
            Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Array { .. } | Ty::Tuple(_)
        ) {
            "no slice, array or tuple has this one; compare what they hold (spec §11.2)".to_owned()
        } else if matches!(t, Ty::Param(_)) {
            format!(
                "operators are traits (spec §11.2): bound `{shown}` by it, `{shown}: \
                 {trait_name}`, and the body may use `{op}` on it (spec §8.2)"
            )
        } else {
            format!(
                "operators are traits (spec §11.2) — implement it: `impl {trait_name} for \
                 {shown} {{ … }}`"
            )
        };
        self.cx.error_help(
            codes::UNSATISFIED_BOUND,
            span,
            format!("`{op}` cannot be applied to `{shown}`"),
            format!("`{shown}` does not implement `{trait_name}`"),
            help,
        );
    }
}
