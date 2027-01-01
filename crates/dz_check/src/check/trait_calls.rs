//! Methods called through a trait, a bound or a base (spec §7.2, §7.6, §8.1).

use super::*;

impl Body<'_, '_> {
    /// `v.name(…)` reaching a trait's method through an implementation for `v`'s type (spec
    /// §7.6) — one the `impl` writes, or a default the trait supplies. `None` when no
    /// implementation provides `name`.
    ///
    /// A type's own methods have already been tried, so they win over a trait's. Two
    /// implementations of one trait at different arguments are chosen between by the first
    /// argument (§18.27); two *traits* both providing `name` is ambiguous, and the answer is
    /// to name the trait: `Describe::name(&v)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn trait_method_call(
        &mut self,
        recv: &Checked,
        base: &Expr,
        peeled: &Ty,
        name: &Ident,
        generics: &[Type],
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        if self.is_special_trait_method(peeled, name) {
            return Some(self.special_member_called(name, args, e));
        }
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for (idx, r, _) in self.cx.table.impls_for(peeled) {
            let own = self.cx.table.impls()[idx].methods.get(&name.name);
            let written = own.is_some();
            // Called on the type, the method is the implementation's, and its parameters
            // are passed by the names it gives them (spec §7.2).
            let own_names: Option<Vec<String>> =
                own.map(|m| m.params.iter().map(|p| p.name.clone()).collect());
            let default = self
                .cx
                .table
                .struct_sig(r.trait_sym)
                .and_then(|s| s.methods.get(&name.name))
                .is_some_and(|m| m.has_body);
            if !written && !default {
                continue;
            }
            if let Some(mut sig) = self.cx.table.trait_method(&r, peeled, &name.name) {
                if let Some(names) = own_names.filter(|n| n.len() == sig.params.len()) {
                    for (p, n) in sig.params.iter_mut().zip(names) {
                        p.name = n;
                    }
                }
                found.push((r.trait_sym, sig));
            }
        }
        if self.newer_gives_way(peeled, &name.name, &mut found) || found.is_empty() {
            return None;
        }
        let (trait_sym, sig) = if found.len() == 1 {
            found.remove(0)
        } else if found.iter().all(|(t, _)| *t == found[0].0) {
            let sigs: Vec<FnSig> = found.iter().map(|(_, s)| s.clone()).collect();
            let arg = args.first().map(|a| self.expr_quiet(a));
            let i = self.pick_overload(&sigs, arg.as_ref(), span, &name.name);
            found.swap_remove(i)
        } else {
            let traits: Vec<String> =
                found.iter().map(|(t, _)| self.cx.res.symbol(*t).name.clone()).collect();
            let first = traits[0].clone();
            self.cx.error_help(
                codes::AMBIGUOUS_CALL,
                name.span,
                format!("`{}` is provided by both `{}`", name.name, traits.join("` and `")),
                "ambiguous method",
                format!(
                    "name the trait to choose one: `{first}::{}(&v, …)` (spec §7.6)",
                    name.name
                ),
            );
            found.remove(0)
        };
        if sig.is_mut {
            self.require_mutable_receiver(base, &recv.ty, &name.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // A trait's method may have type parameters of its own, solved here as a struct
        // method's are; the implementation's instance is chosen by monomorphization (D-0108).
        let written =
            PathSegment { span: name.span, name: name.clone(), generics: generics.to_vec() };
        let (sig, method_args) = self.solve_method(sig, Some(&written), args, span, &name.name);
        let args = self.check_args(&sig, args, span, &name.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: trait_sym,
            name: name.name.clone(),
            method_args,
        };
        Some(self.mk(e, ty, hir::ExprKind::Call { callee, args }))
    }

    /// `move(x)`, written where `x` alone now means the same (D-0106): `DZ0423`, with the fix
    /// that unwraps it. Certain: where `x` owns something it moves anyway, and where it is
    /// plain data the move and the copy are the same bytes, the source unread after either.
    /// The brackets go too only where nothing outside them could take part of what was inside,
    /// `3 * move(a + 1)`, and where they hold nothing else, a comment say (T-0827).
    pub(super) fn move_removed(&mut self, e: &Expr, inner: &Expr) {
        let word = Span { start: e.span.start, end: e.span.start + "move".len() as u32 };
        let binds = matches!(
            inner.kind,
            ExprKind::Path(_)
                | ExprKind::Call { .. }
                | ExprKind::Field { .. }
                | ExprKind::Index { .. }
        );
        let bare = inner.span.start == word.end + 1 && e.span.end == inner.span.end + 1;
        let edits = if !binds || !bare {
            vec![dz_diag::Edit { file: self.cx.file, span: word, text: String::new() }]
        } else {
            vec![
                dz_diag::Edit {
                    file: self.cx.file,
                    span: Span { start: e.span.start, end: inner.span.start },
                    text: String::new(),
                },
                dz_diag::Edit {
                    file: self.cx.file,
                    span: Span { start: inner.span.end, end: e.span.end },
                    text: String::new(),
                },
            ]
        };
        self.cx.diags.push(
            dz_diag::Diagnostic::error(codes::MOVE_REMOVED, "`move` is no longer written")
                .at(self.cx.file, e.span, "write the value alone")
                .with_help(
                    "a value that is not plain data moves wherever it is used by value, and \
                     plain data copies, so `move(x)` is `x`; write `x.clone()` to keep a copy \
                     (D-0106)",
                )
                .with_fix("remove `move(…)`", edits),
        );
    }

    /// `a.clone()`: the value `a` reaches, read by value as a copy (spec §6.3, D-0106). It
    /// is the place itself, through any reference or pointer the receiver is, so every
    /// later phase sees the copy it always built — in its placement, by the type's `impl
    /// Clone` or field by field — and the body lists it so that no read of it is a move.
    pub(super) fn clone_call(&mut self, recv: Checked, name: &Ident, e: &Expr) -> Checked {
        let mut value = recv;
        while let Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. } =
            &value.ty
        {
            let inner = (**inner).clone();
            value = self.hir.expr(e.span, inner, hir::ExprKind::Deref(value.id));
        }
        let ty = self.subst(&value.ty);
        if ty.is_wildcard() {
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        if !self.cx.table.copyable(&ty) {
            let shown = self.cx.name_of(&ty);
            let why = self
                .cx
                .table
                .move_only_because(&ty, &|t| self.cx.name_of(t))
                .unwrap_or_else(|| "it owns a resource".to_owned());
            let help = if ty::is_abstract(&ty) {
                format!("{why}: bound it by `Clone`, or move the value instead")
            } else if self.cx.table.may_be_cut(&ty, &|_| String::new()).is_some() {
                // `std`'s handle, which no program gives an `impl`.
                why
            } else {
                format!(
                    "{why}: move the value instead, or give `{shown}` an `impl Clone` (spec \
                     §6.3)"
                )
            };
            self.cx.error_help(
                codes::IMPLICIT_COPY,
                name.span,
                format!("`{shown}` cannot be cloned"),
                "not `Clone`",
                help,
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        // The read is the receiver's own node: a second node for it would leave the first
        // one built and unreachable, which every pass walking the arena would then meet.
        //
        // `a.clone().clone()` copies the copy: one node holds one mark, so the first is given to
        // the second as the value of a block (T-0917).
        if self.hir.is_clone(value.id) && !self.cx.table.plain(&ty) {
            let tail = self.hir.stmt(e.span, hir::StmtKind::Expr(value.id));
            let block = self.hir.block(e.span, vec![tail]);
            value = self.hir.expr(e.span, value.ty.clone(), hir::ExprKind::Block(block));
        }
        self.hir.mark_clone(value.id);
        value
    }

    /// Is `name` `drop` or `clone` on a type whose `impl Drop` / `impl Clone` provides it?
    /// Those are the destructor and the copy constructor, and nothing calls them by name:
    /// `a.clone()`, with no argument, is the clone, and never reaches here.
    fn is_special_trait_method(&self, ty: &Ty, name: &Ident) -> bool {
        let trait_named = match name.name.as_str() {
            "drop" => "Drop",
            "clone" => "Clone",
            "reload" => "Reload",
            _ => return false,
        };
        let Some(special) = self.cx.prelude_trait(trait_named) else { return false };
        self.cx.table.traits_of(ty).iter().any(|r| r.trait_sym == special)
    }

    /// Is `sym` `Drop`, `Clone` or `Reload`, whose one method nothing calls by name? Asked of the trait
    /// a bound, a trait object or a type's own name led to (T-0838).
    pub(super) fn is_special_trait(&self, sym: SymbolId) -> bool {
        let sym = Some(sym);
        ["Drop", "Clone", "Reload"].iter().any(|t| sym == self.cx.prelude_trait(t))
    }

    /// `x.drop()` or `x.clone(y)`: both run by themselves — at the end of the scope, and on
    /// every clone (spec §6.4, §6.5) — so calling one would run it twice. And `x.reload()`, which
    /// needs no `kills` for what it ends of `x`, as nothing that has a view of that calls it (§17.6).
    pub(super) fn special_member_called(
        &mut self,
        name: &Ident,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let help = if name.name == "drop" {
            "a value's `drop` runs by itself at the end of its scope; to end its life early, \
             write `let _ = x`, which moves it nowhere and drops it there (spec §6.5)"
        } else if name.name == "reload" {
            "`dz dev` runs it, once it has put new code in the program; what it does and other \
             code needs too goes in a method of the type's own, which both call (spec §17.6)"
        } else {
            "an `impl Clone`'s `clone` fills in a value at its defaults, and runs by itself: \
             write `a.clone()`, with no argument, for a copy of `a` (spec §6.3)"
        };
        self.cx.error_help(
            codes::NO_SUCH_METHOD,
            name.span,
            format!("`{}` cannot be called by name", name.name),
            "runs by itself",
            help,
        );
        for a in args {
            self.expr(a, None);
        }
        self.mk(e, Ty::Error, hir::ExprKind::Error)
    }

    /// Is `name` on `sym` a function with no receiver? Overloads of one name agree on it:
    /// a receiver-less overload beside a method would make `T::name(x)` mean two things.
    pub(super) fn is_associated_fn(&self, sym: SymbolId, name: &str) -> bool {
        let Some(s) = self.cx.table.methods_sig(sym) else { return false };
        let Some(keys) = s.overloads.get(name) else { return false };
        keys.iter().filter_map(|k| s.methods.get(k)).any(|m| m.takes_self.is_none())
    }

    /// `T::zero()`, `Self::zero()` and `Small::zero()`: a function a trait declares with no
    /// receiver, called on a type that implements the trait (spec §7.6, D-0123). On a type
    /// parameter, or `Self` in a trait's default, through its bounds; on a concrete type,
    /// through its implementations, where a function of the type's own of that name wins.
    /// `None` when the path is not one of these, so the caller goes on as before; and for
    /// a concrete type that has no such function, after reporting it (DZ0305), since the
    /// resolver left the name for this to decide.
    pub(super) fn trait_fn_call(
        &mut self,
        prefix: &Path,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        let name = &seg.name;
        let head = prefix.segments.last()?;
        let single = prefix.segments.len() == 1;
        let is_param = single && self.cx.param_in_scope(&head.name.name).is_some();
        let declared = if is_param { None } else { self.path_symbol(prefix) };
        // A header's name for a number is the number (spec §15.2, D-0239).
        let alias = declared.is_some_and(|s| self.cx.res.symbol(s).kind == SymbolKind::TypeAlias);
        let builtin =
            alias || single && declared.is_none() && crate::builtin_type(&head.name.name).is_some();
        let concrete_type = declared.filter(|s| {
            matches!(
                self.cx.res.symbol(*s).kind,
                SymbolKind::Struct | SymbolKind::Union | SymbolKind::Enum
            )
        });
        if !is_param && concrete_type.is_none() && !builtin {
            return None;
        }
        // A type's own member of the name is the type's: its function, method or variant.
        if let Some(sym) = concrete_type {
            if self.cx.res.symbol(sym).path_member(&name.name).is_some()
                || self
                    .cx
                    .table
                    .methods_sig(sym)
                    .is_some_and(|s| s.overloads.contains_key(&name.name))
            {
                return None;
            }
        }
        // A builtin is named as itself: `str` alone is not a type a value has (§5.3).
        let ty = match (builtin && !alias).then(|| crate::builtin_type(&head.name.name)).flatten() {
            Some(t) => t,
            None => self.cx.lower_type_inner(&Type {
                span: prefix.span,
                kind: TypeKind::Path(prefix.clone()),
            }),
        };
        let ty = self.subst(&ty);
        if ty.is_wildcard() {
            return None;
        }
        // In a trait's own default body `Self` is spelled as the trait, and each
        // implementer's copy says itself (`replace_ty`): its functions are the trait's.
        let own_trait = match &ty {
            Ty::Named { sym, .. } if self.cx.res.symbol(*sym).kind == SymbolKind::Trait => {
                Some(*sym)
            }
            _ => None,
        };
        let abstract_ty = ty::is_abstract(&ty) || own_trait.is_some();
        let refs: Vec<TraitRef> = if let Some(t) = own_trait {
            let args = self.cx.table.type_params(t).iter().map(ParamDef::as_arg).collect();
            let root = TraitRef { trait_sym: t, args, span: prefix.span };
            self.cx.table.trait_closure(&[root], &ty)
        } else if ty::is_abstract(&ty) {
            let bounds = self.cx.table.abstract_bounds(&ty);
            self.cx.table.trait_closure(&bounds, &ty)
        } else {
            let mut refs = self.cx.table.traits_of(&ty);
            // `Kind::from_value(n)`: an enum has `Enum` with no `impl` to find (D-0130).
            if let Some(t) = self.cx.table.prelude_trait_named("Enum") {
                if self.cx.table.is_dazzle_enum(&ty) {
                    refs.push(TraitRef { trait_sym: t, args: Vec::new(), span: prefix.span });
                }
            }
            refs
        };
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for r in &refs {
            let Some(declared) =
                self.cx.table.struct_sig(r.trait_sym).and_then(|s| s.methods.get(&name.name))
            else {
                continue;
            };
            if declared.takes_self.is_some() || found.iter().any(|(t, _)| *t == r.trait_sym) {
                continue;
            }
            // A concrete type's implementation writes it, or the trait gives a body, or the
            // type has the trait with no `impl` at all, as an enum has `Enum`.
            let built_in = self
                .cx
                .table
                .prelude_names_of(r.trait_sym)
                .is_some_and(|n| self.cx.table.builtin_implements(&ty, n, &r.args));
            if !abstract_ty && !declared.has_body && !built_in {
                let written = self.cx.table.impls_for(&ty).iter().any(|(idx, ir, _)| {
                    ir.trait_sym == r.trait_sym
                        && self.cx.table.impls()[*idx].methods.contains_key(&name.name)
                });
                if !written {
                    continue;
                }
            }
            if let Some(sig) = self.cx.table.trait_method(r, &ty, &name.name) {
                found.push((r.trait_sym, sig));
            }
        }
        let shown = self.cx.name_of(&ty);
        if found.is_empty() && concrete_type.is_some() {
            if let Some(c) = self.type_trait_method_call(&ty, &refs, seg, args, e) {
                return Some(c);
            }
        }
        // `P::size()`: a query is a value, and written without the brackets (spec §5.5, T-1100).
        if let Some(query) = hir::TypeQuery::from_name(&name.name)
            .filter(|_| found.is_empty() && own_trait.is_none())
        {
            let written: Vec<&str> = prefix.segments.iter().map(|s| s.name.name.as_str()).collect();
            let written = written.join("::");
            let also = match query {
                hir::TypeQuery::Size => format!(", or `sizeof({written})`"),
                hir::TypeQuery::Align => format!(", or `alignof({written})`"),
                _ => String::new(),
            };
            let mut d = Diagnostic::error(
                codes::NOT_CALLABLE,
                format!("`{shown}::{}` is a value, not a function", name.name),
            )
            .at(self.cx.file, name.span, "a compile-time query")
            .with_help(format!(
                "write `{written}::{}`, with no brackets{also} (spec §5.5)",
                name.name
            ));
            if args.is_empty() {
                let brackets = Span::new(seg.span.end as usize, span.end as usize);
                let edit =
                    dz_diag::Edit { file: self.cx.file, span: brackets, text: String::new() };
                d = d.with_fix("remove the brackets", vec![edit]);
            }
            self.cx.diags.push(d);
            for a in args {
                self.expr(a, None);
            }
            return Some(self.mk(e, query.result(), hir::ExprKind::TypeQuery { ty, query }));
        }
        if found.is_empty() {
            // A builtin's own functions, `str::from_utf8`, are found where they always were,
            // and a base's by the caller (spec §7.3).
            let inherited =
                concrete_type.is_some_and(|s| self.cx.table.method_owner(s, &name.name).is_some());
            if is_param || builtin || inherited {
                return None;
            }
            // A field's name was refused with the path, unless a trait declares it too.
            let end = self.cx.ws.layer_end(self.cx.module);
            let field = concrete_type
                .is_some_and(|s| self.cx.res.symbol(s).member(&name.name).is_some())
                && !self.cx.res.some_trait_declares(&name.name, end);
            if !field {
                self.cx.error(
                    codes::NO_SUCH_MEMBER,
                    name.span,
                    format!("`{shown}` has no member `{}`", name.name),
                    "not found",
                );
            }
            for a in args {
                self.expr(a, None);
            }
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        if found.len() > 1 {
            let traits: Vec<String> =
                found.iter().map(|(t, _)| self.cx.res.symbol(*t).name.clone()).collect();
            self.cx.error_help(
                codes::AMBIGUOUS_CALL,
                name.span,
                format!("`{}` is provided by both `{}`", name.name, traits.join("` and `")),
                "ambiguous function",
                format!(
                    "the call names only the type, `{shown}`, so it cannot choose between them; \
                     rename one of the functions (spec §7.6)"
                ),
            );
        }
        let (trait_sym, sig) = found.swap_remove(0);
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        let shown = format!("{shown}::{}", name.name);
        let number = self.enum_number(trait_sym, seg, args);
        let seg = number.as_ref().unwrap_or(seg);
        let (sig, method_args) = self.solve_method(sig, Some(seg), args, span, &shown);
        let checked_args = self.check_args(&sig, args, span, &name.name);
        let ret = fallible_result(&sig, self.subst(&sig.ret));
        let callee =
            hir::Callee::TraitFn { trait_sym, self_ty: ty, name: name.name.clone(), method_args };
        Some(self.mk(e, ret, hir::ExprKind::Call { callee, args: checked_args }))
    }

    /// `Kind::from_value(n)` with the type of the number written in it, `from_value<u8>(n)`, as
    /// what it is given says: a reference to a number is read, as for any parameter that is a
    /// number, and a literal is an `i64`, which holds more of them than the `i32` one is alone
    /// (spec §7.4, D-0231). `None` for any other call, and for what is no number, which is left to
    /// the bound to refuse.
    fn enum_number(
        &mut self,
        trait_sym: SymbolId,
        seg: &PathSegment,
        args: &[Expr],
    ) -> Option<PathSegment> {
        let [n] = args else { return None };
        if seg.name.name != "from_value"
            || !seg.generics.is_empty()
            || self.cx.table.prelude_names_of(trait_sym) != Some("Enum")
        {
            return None;
        }
        let given = self.expr_quiet(n);
        let ty = match self.subst(&given).peeled_refs() {
            Ty::Int(i) => Ty::Int(*i),
            Ty::IntLit => Ty::Int(IntTy::I64),
            _ => return None,
        };
        let span = seg.span;
        let name = Ident { name: self.cx.name_of(&ty), span };
        let path = Path { span, segments: vec![PathSegment { span, name, generics: Vec::new() }] };
        let generics = vec![Type { span, kind: TypeKind::Path(path) }];
        Some(PathSegment { generics, ..seg.clone() })
    }

    /// `Vec2::eq(self, rhs)`: a trait's method with a receiver, named through a concrete
    /// type, is that type's implementation, called on a receiver that is one or inherits
    /// from one, as `Base::method(self, …)` is a base's own method (spec §7.3, T-0619). It is
    /// how a derived struct that adds fields writes `Eq`, which it does not inherit, on its
    /// base's. The receiver is converted to the type, so the base's implementation runs, not
    /// the derived one that is calling it. `None` when no trait the type has gives it one.
    fn type_trait_method_call(
        &mut self,
        ty: &Ty,
        refs: &[TraitRef],
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Option<Checked> {
        let name = &seg.name;
        let span = e.span;
        let mut found: Vec<(SymbolId, FnSig)> = Vec::new();
        for r in refs {
            let takes_self = self
                .cx
                .table
                .struct_sig(r.trait_sym)
                .and_then(|s| s.methods.get(&name.name))
                .is_some_and(|m| m.takes_self.is_some());
            if !takes_self || found.iter().any(|(t, _)| *t == r.trait_sym) {
                continue;
            }
            if let Some(sig) = self.cx.table.trait_method(r, ty, &name.name) {
                found.push((r.trait_sym, sig));
            }
        }
        if found.len() != 1 {
            return None;
        }
        let (trait_sym, sig) = found.swap_remove(0);
        if self.is_special_trait(trait_sym) {
            return Some(self.special_member_called(name, args, e));
        }
        let shown = format!("{}::{}", self.cx.name_of(ty), name.name);
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{shown}` needs the value to call it on"),
                "no receiver",
                format!("pass it first: `{shown}(self, …)` (spec §7.3)"),
            );
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        };
        let recv_expr = match &first.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => first,
        };
        let recv = self.expr(recv_expr, None);
        let peeled = recv.ty.peeled().clone();
        let fits = peeled == *ty
            || match (ty, &peeled) {
                (Ty::Named { sym: b, args: ba }, Ty::Named { sym: d, args: da }) => {
                    self.is_base_of(*b, ba, *d, da)
                }
                _ => false,
            };
        if !fits {
            if !peeled.is_wildcard() {
                let have = self.cx.name_of(&recv.ty);
                let want = self.cx.name_of(ty);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    first.span,
                    format!("`{have}` is not a `{want}`"),
                    format!("not a `{want}`"),
                    format!(
                        "`{shown}` is called on a `{want}` or on something that inherits from \
                         one (spec §7.3)"
                    ),
                );
            }
            for a in rest {
                self.expr(a, None);
            }
            return Some(self.mk(e, Ty::Error, hir::ExprKind::Error));
        }
        if sig.is_mut {
            self.require_mutable_receiver(recv_expr, &recv.ty, &name.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // As `ty` itself, so the call reaches its implementation: a reference to the
        // derived value, converted to one to its base, which it begins with.
        let recv_id = if peeled == *ty {
            recv.id
        } else {
            let mutable = sig.is_mut;
            let reference = if matches!(recv.ty, Ty::Ref { .. }) {
                recv.id
            } else {
                let r = Ty::reference(mutable, peeled.clone());
                let kind = hir::ExprKind::Ref { mutable, place: recv.id, temporary: false };
                self.hir.expr(first.span, r, kind).id
            };
            let as_base = Ty::reference(mutable, ty.clone());
            let cast = hir::ExprKind::Cast { operand: reference, explicit: false };
            self.hir.expr(first.span, as_base, cast).id
        };
        let (sig, method_args) = self.solve_method(sig, Some(seg), rest, span, &shown);
        let checked_args = self.check_args(&sig, rest, span, &name.name);
        let ret = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv_id,
            owner: trait_sym,
            name: name.name.clone(),
            method_args,
        };
        Some(self.mk(e, ret, hir::ExprKind::Call { callee, args: checked_args }))
    }

    /// `Quat::identity()`, `Buffer<f32>::with_capacity(8)` (spec §7.3).
    pub(super) fn associated_call(
        &mut self,
        owner: SymbolId,
        prefix: &Path,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let span = e.span;
        let name = &seg.name;
        // Written on the path, or — inside the type's own body — its parameters in scope.
        let generic = !self.cx.table.type_params(owner).is_empty();
        let type_args = match prefix.segments.last() {
            Some(seg) if generic => self.owner_args(owner, seg),
            _ => Vec::new(),
        };
        let Some((sig, key)) = self.method_by_args(owner, &type_args, &name.name, args, span, None)
        else {
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        self.check_member_visible(owner, &name.name, sig.vis, sig.span, name.span, "function");
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &name.name);
        }
        // Named as it is written, so "write it out" says `Crate::fresh<T>(…)`.
        let shown = format!("{}::{}", self.cx.res.symbol(owner).name, name.name);
        let (sig, method_args) = self.solve_method(sig, Some(seg), args, span, &shown);
        let checked_args = self.check_args(&sig, args, span, &name.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Assoc { owner, type_args, name: name.name.clone(), method_args };
        let call = self.mk(e, ty, hir::ExprKind::Call { callee, args: checked_args });
        if let Some(key) = key {
            self.hir.mark_method_key(call.id, key);
        }
        call
    }

    /// The function of `owner` with no receiver whose name starts as `method` does and which
    /// takes arguments of these types: `File::write_text` for `File::write(&path, "text")`.
    fn function_for_args(&self, owner: SymbolId, method: &str, given: &[Ty]) -> Option<String> {
        let sig = self.cx.table.methods_sig(owner)?;
        let start = format!("{method}_");
        let mut found: Vec<&String> = sig
            .overloads
            .iter()
            .filter(|(name, _)| name.starts_with(&start))
            .filter(|(_, keys)| {
                keys.iter().filter_map(|k| sig.methods.get(k)).any(|m| {
                    m.takes_self.is_none()
                        && m.vis == Vis::Public
                        && m.params.len() == given.len()
                        && m.params.iter().zip(given).all(|(p, g)| p.ty.peeled() == g.peeled())
                })
            })
            .map(|(name, _)| name)
            .collect();
        found.sort();
        found.first().map(|f| (*f).clone())
    }

    /// `UiElement::draw(self, …)` — a base's version of a method (spec §7.3, 18.32).
    ///
    /// The receiver is the first argument, as it is for a trait's qualified call. The
    /// point is the *static* dispatch: inside `override fn draw`, `UiElement::draw(self)`
    /// runs the base's body, where `self.draw()` would call this one again forever.
    ///
    /// `owner` declares the method: `base`, or the nearest of its own bases that does, whose
    /// version `base` has.
    pub(super) fn qualified_base_call(
        &mut self,
        base: SymbolId,
        owner: SymbolId,
        method: &Ident,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let span = e.span;
        let bname = self.cx.res.symbol(base).name.clone();
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{bname}::{}` needs the value to call it on", method.name),
                "no receiver",
                format!("write `{bname}::{}(self, …)` (spec §7.3)", method.name),
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };

        let recv = self.expr(first, None);
        let peeled = recv.ty.peeled().clone();
        // The receiver must actually *be* one of these: the base itself, or something
        // that inherits from it. Otherwise this names a method of an unrelated type.
        let ok = match peeled.named() {
            Some(s) => s == base || self.cx.table.inherits_from(s, base),
            None => false,
        };
        if !ok {
            let shown = self.cx.name_of(&recv.ty);
            let mut given = vec![recv.ty.clone()];
            for a in rest {
                given.push(self.expr(a, None).ty);
            }
            let help = match self.function_for_args(base, &method.name, &given) {
                Some(f) => format!(
                    "`{}` is a method of a `{bname}`; what takes these arguments is \
                     `{bname}::{f}`",
                    method.name
                ),
                None => format!(
                    "`{bname}::{}` is called on a `{bname}` or on something that inherits \
                     from one (spec §7.3)",
                    method.name
                ),
            };
            self.cx.error_help(
                codes::TYPE_MISMATCH,
                first.span,
                format!("`{shown}` does not inherit from `{bname}`"),
                format!("not a `{bname}`"),
                help,
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }

        // A generic base's method reads with the arguments the receiver's type gives it:
        // `Panel::get(self)` in a `Button : Panel<i32>` is an `i32`.
        let given = match &peeled {
            Ty::Named { sym, args } => self.cx.table.args_as(*sym, args, owner),
            _ => Vec::new(),
        };
        let found = self.method_by_args(owner, &given, &method.name, rest, span, None);
        let Some((sig, _)) = found else {
            self.cx.error(
                codes::NO_SUCH_METHOD,
                method.span,
                format!("`{bname}` has no method `{}`", method.name),
                "unknown method",
            );
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        self.check_member_visible(owner, &method.name, sig.vis, sig.span, method.span, "method");
        if sig.is_mut {
            self.require_mutable_receiver(first, &recv.ty, &method.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &method.name);
        }
        let args = self.check_args(&sig, rest, span, &method.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::BaseMethod { recv: recv.id, owner, name: method.name.clone() };
        self.mk(e, ty, hir::ExprKind::Call { callee, args })
    }

    /// `Button::make()`, where `Button` has `make` from its base `Panel` alone. Only a call on a
    /// value is inherited (spec §7.3), so this names the type to write.
    pub(super) fn a_base_declares(
        &mut self,
        named: SymbolId,
        owner: SymbolId,
        member: &Ident,
        what: &str,
    ) {
        let (n, o) = (&self.cx.res.symbol(named).name, &self.cx.res.symbol(owner).name);
        let (message, help) = (
            format!("`{n}` has no {what} `{}` of its own", member.name),
            format!(
                "its base `{o}` declares it, and a type is not asked for its base's: write \
                 `{o}::{}` (spec §7.3)",
                member.name
            ),
        );
        self.cx.error_help(codes::NO_SUCH_MEMBER, member.span, message, "a base's", help);
    }

    /// `Describe::name(&v, …)` — a trait's method named through the trait, the way to choose
    /// between two traits that both provide `name` (spec §7.6). The first argument is the
    /// receiver, borrowed as a method call would borrow it.
    pub(super) fn qualified_trait_call(
        &mut self,
        tsym: SymbolId,
        seg: &PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let method = &seg.name;
        let span = e.span;
        let tname = self.cx.res.symbol(tsym).name.clone();
        if self.is_special_trait(tsym) {
            return self.special_member_called(method, args, e);
        }
        // A function with no receiver is the implementer's, named through the type, since
        // the trait alone cannot say which implementation is meant (spec §7.6, D-0123).
        let receiverless = self
            .cx
            .table
            .struct_sig(tsym)
            .and_then(|s| s.methods.get(&method.name))
            .is_some_and(|m| m.takes_self.is_none());
        if receiverless {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{tname}::{}` does not say which type's to call", method.name),
                "no type",
                format!(
                    "a trait's function with no receiver is called on a type that implements \
                     it: `T::{0}()`, `Self::{0}()` or the type's own name (spec §7.6)",
                    method.name
                ),
            );
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let Some((first, rest)) = args.split_first() else {
            self.cx.error_help(
                codes::WRONG_ARG_COUNT,
                span,
                format!("`{tname}::{}` needs the value to call it on", method.name),
                "no receiver",
                format!("pass it first: `{tname}::{}(&v)` (spec §7.6)", method.name),
            );
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        };
        let recv_expr = match &first.kind {
            ExprKind::Ref { expr, .. } => expr.as_ref(),
            _ => first,
        };
        let recv = self.expr(recv_expr, None);
        let peeled = recv.ty.peeled().clone();
        let refs: Vec<TraitRef> = if ty::is_abstract(&peeled) {
            let bounds = self.cx.table.abstract_bounds(&peeled);
            self.cx.table.trait_closure(&bounds, &peeled)
        } else {
            self.cx.table.traits_of(&peeled)
        };
        let found: Vec<FnSig> = refs
            .iter()
            .filter(|r| r.trait_sym == tsym)
            .filter_map(|r| self.cx.table.trait_method(r, &peeled, &method.name))
            .collect();
        if found.is_empty() {
            if !peeled.is_wildcard() {
                let t = self.cx.name_of(&peeled);
                self.cx.error_help(
                    codes::UNSATISFIED_BOUND,
                    first.span,
                    format!("`{t}` does not implement `{tname}::{}`", method.name),
                    format!("no `impl {tname}` for this"),
                    format!("`{tname}::{}` can only be called on a type that implements `{tname}` (spec §7.6)", method.name),
                );
            }
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let i = if found.len() == 1 {
            0
        } else {
            let arg = rest.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&found, arg.as_ref(), span, &method.name)
        };
        let sig = found[i].clone();
        if sig.is_mut {
            self.require_mutable_receiver(recv_expr, &recv.ty, &method.name);
        }
        if sig.is_unsafe {
            self.require_unsafe_call(span, &sig, &method.name);
        }
        // Through a trait object, a generic method has no slot to call (D-0108).
        if sig.is_generic() && peeled.named() == Some(tsym) && !self.is_own_self(recv.id) {
            self.cx.error_help(
                codes::GENERIC_METHOD_THROUGH_OBJECT,
                method.span,
                format!(
                    "`{tname}::{}` has type parameters of its own, and cannot be called through \
                     a `^{tname}`",
                    method.name
                ),
                "called through a trait object",
                format!(
                    "a trait object's vtable has one function per method, and this one is a \
                     function per type argument: call it on a value whose type is known, or a \
                     parameter bounded by `{tname}` (D-0108)"
                ),
            );
            for a in rest {
                self.expr(a, None);
            }
            return self.mk(e, Ty::Error, hir::ExprKind::Error);
        }
        let (sig, method_args) = self.solve_method(sig, Some(seg), rest, span, &method.name);
        let args = self.check_args(&sig, rest, span, &method.name);
        let ty = fallible_result(&sig, self.subst(&sig.ret));
        let callee = hir::Callee::Method {
            recv: recv.id,
            owner: tsym,
            name: method.name.clone(),
            method_args,
        };
        self.mk(e, ty, hir::ExprKind::Call { callee, args })
    }

    /// `.x` or `.x()` on a generic parameter that its bounds do not provide (spec §8.1).
    ///
    /// The message names the bounds, because that is the actionable part: the fix is
    /// either to use something the bound already has, or to add a bound. This is reported
    /// at the line inside the generic body, never at an instantiation (§8.6).
    pub(super) fn no_such_member_on_param(&mut self, on: &Ty, name: &Ident, what: &str) {
        let bounds = self.cx.table.abstract_bounds(on);
        let t = &self.cx.name_of(on);
        let member = &name.name;
        let (label, help) = if let (true, Ty::Assoc(p)) = (bounds.is_empty(), on) {
            let tr = self.cx.res.symbol(p.trait_sym).name.clone();
            (
                format!("`{tr}` puts no bounds on `{}`", p.name),
                format!(
                    "`{t}` is whatever the implementation chooses, so it supports only being \
                     moved, default-initialised and dropped — a bound on `type {}` in `{tr}` \
                     is what would give it more (spec §8.5)",
                    p.name
                ),
            )
        } else if let (true, Some(f)) = (bounds.is_empty(), field_of_loop(on)) {
            (
                format!("`{t}` has no bounds, so it has no {what}s"),
                format!(
                    "say what every field's type has to be, `#for {f}: SomeTrait in …`, and \
                     that trait's members are there (spec §13.6)"
                ),
            )
        } else if bounds.is_empty() {
            (
                format!("`{t}` has no bounds, so it has no {what}s"),
                format!(
                    "an unbounded `{t}` supports only being moved, default-initialised, \
                     dropped, and queried with `{t}::` — add a bound like `{t}: SomeTrait` \
                     to give it more (spec §8.2)"
                ),
            )
        } else {
            let names: Vec<String> = bounds.iter().map(|b| self.cx.trait_ref_name(b)).collect();
            let listed = names.join(" + ");
            (
                format!("not provided by `{listed}`"),
                format!(
                    "`{t}` is bounded by `{listed}`, and that is the whole of what it can \
                     do here — add `{member}` to one of those traits, or add a bound to \
                     `{t}` (spec §8.1)"
                ),
            )
        };
        self.cx.error_help(
            codes::UNSATISFIED_BOUND,
            name.span,
            format!("`{t}` has no {what} `{member}`"),
            label,
            help,
        );
    }

    /// A method one of a generic parameter's bounds provides, already read through that
    /// bound (spec §8.1).
    ///
    /// Supertraits count: a `T: Ord` may use `Eq`'s methods, because `trait Ord : Eq` means
    /// every `Ord` is an `Eq` (spec §7.6). The returned signature has both the trait's own
    /// parameters and `Self` substituted, so it is stated in terms the caller can check
    /// arguments against directly.
    ///
    /// A parameter bounded by one trait at several arguments, `T: Mul<f32> + Mul<i32>`, has
    /// a method for each, and the first argument picks between them as it does for a
    /// concrete type (§18.27).
    pub(super) fn param_method(
        &mut self,
        self_ty: &Ty,
        name: &str,
        args: &[Expr],
        span: Span,
    ) -> Option<(SymbolId, FnSig)> {
        // A parameter's bounds, or, for `Self` in a trait's default body, the trait.
        let bounds = self
            .cx
            .table
            .self_trait_bounds(self_ty)
            .unwrap_or_else(|| self.cx.table.abstract_bounds(self_ty));
        let mut found: Vec<(TraitRef, FnSig)> = Vec::new();
        for r in self.cx.table.trait_closure(&bounds, self_ty) {
            if found.iter().any(|(x, _)| x.trait_sym == r.trait_sym && x.args == r.args) {
                continue;
            }
            if let Some(sig) = self.cx.table.trait_method(&r, self_ty, name) {
                found.push((r, sig));
            }
        }
        // The closure comes off a stack, so put the bounds back in the order they were
        // written: with nothing fitting, the one the argument check reports against is then
        // the first the reader wrote, not an accident of the traversal.
        let written = |r: &TraitRef| {
            bounds.iter().position(|b| b.trait_sym == r.trait_sym && b.args == r.args)
        };
        found.sort_by_key(|(r, _)| written(r).unwrap_or(bounds.len()));
        let trait_sym = found.first()?.0.trait_sym;
        // Only one trait's implementations are chosen between by argument; a second trait
        // providing the same name keeps the first, as before.
        found.retain(|(r, _)| r.trait_sym == trait_sym);
        let sigs: Vec<FnSig> = found.iter().map(|(_, s)| instantiate_self(s, self_ty)).collect();
        let i = if sigs.len() == 1 {
            0
        } else {
            let arg = args.first().map(|a| self.expr_quiet(a));
            self.pick_overload(&sigs, arg.as_ref(), span, name)
        };
        Some((trait_sym, found.swap_remove(i).1))
    }

    pub(super) fn check_member_visible(
        &mut self,
        owner: SymbolId,
        member: &str,
        vis: Vis,
        decl_span: Span,
        use_span: Span,
        what: &str,
    ) {
        let symbol = self.cx.res.symbol(owner);
        let owner_module = symbol.module;
        let owner_name = symbol.name.clone();
        // A method written in an `impl World { … }` block is declared in that block's file
        // (spec §7.3, D-0139).
        let block_file = self.cx.table.methods_sig(owner).and_then(|s| s.method_files.get(member));
        let decl_file = block_file.copied().unwrap_or(symbol.file);

        // Inside the struct's own methods everything is reachable (spec §4). A trait's
        // methods are as visible as the trait: they are its whole interface, and seeing the
        // trait is already the visibility check (spec §4, §7.6).
        if self.self_ty == Some(owner) || symbol.kind == SymbolKind::Trait {
            return;
        }
        let ok = match vis {
            Vis::Public => true,
            // `protected` is reachable from the type that declares it and from the types
            // that inherit from it — wherever those are written, since inheriting is what
            // grants the access, not sharing a module (spec §4, §7.3, 18.32).
            Vis::Protected => self.self_ty.is_some_and(|s| self.cx.table.inherits_from(s, owner)),
            Vis::Module | Vis::Private => owner_module == self.cx.module && vis == Vis::Module,
        };
        if ok {
            return;
        }
        let module_name = self.cx.ws.module(owner_module).name.clone();
        let help = match vis {
            Vis::Module => format!("`pub(module)` is visible inside module `{module_name}` only; mark it `pub` to export it (spec §4)"),
            Vis::Protected => format!(
                "`protected` is visible to `{owner_name}` and the types that inherit from \
                 it, and to nothing else — inherit from `{owner_name}`, or mark this \
                 {what} `pub` (spec §4, §7.3)"
            ),
            // A type that inherits it is what `protected` opens a member to.
            _ if self.self_ty.is_some_and(|s| self.cx.table.inherits_from(s, owner)) => format!(
                "this {what} is private to `{owner_name}`, and a type that inherits from it \
                 does not see it; mark it `protected` to open it to them (spec §4, §7.3)"
            ),
            _ => format!("this {what} is private to `{owner_name}`; mark it `pub` or `pub(module)` (spec §4)"),
        };
        // What the member is, said at the use (T-0686): `private` only for a private one.
        let label = match vis {
            Vis::Protected => format!("protected {what}"),
            Vis::Module => format!("{what} of module `{module_name}` only"),
            _ => format!("private {what}"),
        };
        self.cx.diags.push(
            dz_diag::Diagnostic::error(
                codes::PRIVATE_FIELD,
                format!("{what} `{owner_name}::{member}` is not visible here"),
            )
            .at(self.cx.file, use_span, label)
            .with_label(dz_diag::Label::secondary(decl_file, decl_span, "declared here"))
            .with_help(help),
        );
    }
}

/// The `f` of `#for f in T::fields` that `t` is the type of, if it is one's (spec §13.6).
fn field_of_loop(t: &Ty) -> Option<&str> {
    match t {
        Ty::Param(p) if p.is_field() => p.name.strip_suffix("::Type"),
        _ => None,
    }
}
