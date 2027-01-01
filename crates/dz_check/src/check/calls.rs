//! Calls: what is called, and constructors and variants called by name (spec §7.2, §7.4).

use super::*;

impl Body<'_, '_> {
    pub(super) fn call(
        &mut self,
        callee: &Expr,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Checked {
        let span = e.span;
        // `f::Type::zero()`, `f::Type` being what a `#for` calls its field's type (§13.6).
        if let ExprKind::Path(p) = &callee.kind {
            if let Some(p) = self.field_type_path(p) {
                let callee = Expr { span: callee.span, kind: ExprKind::Path(p) };
                return self.call(&callee, args, expected, e);
            }
        }
        // A method call parses as a call on a field access.
        if let ExprKind::Field { base, name, generics } = &callee.kind {
            if let Some(c) = self.field_call(e, base, name, args, None) {
                return c;
            }
            if self.type_with_a_dot(base, name) {
                for a in args {
                    self.expr(a, None);
                }
                return self.mk(e, Ty::Error, hir::ExprKind::Error);
            }
            let mark = self.hir.mark();
            let mut recv = self.expr(base, None);
            // `5.hash()`, `2.5.sqrt()`: a literal receiver has nothing else to give it a type,
            // so it takes the one `let` would — `i32` or `f64` (spec §2.5) — and is checked
            // again with it, leaving no untyped node behind for codegen.
            // So does arithmetic on literals alone, `(3 - 3).sign()` (D-0134).
            if matches!(recv.ty, Ty::IntLit | Ty::FloatLit) && self.literals_only(base) {
                let wanted = recv.ty.defaulted();
                self.hir.rollback(mark);
                recv = self.expr(base, Some(&wanted));
            }
            // `words[1].trim()` is called on the `&str` itself, whose text the result is in, not
            // on a reference to where the list keeps it (T-0915).
            if matches!(&recv.ty, Ty::Ref { inner, .. }
                if matches!(**inner, Ty::Ref { .. } | Ty::Str | Ty::CStr | Ty::Slice { .. }))
            {
                recv = self.view_read_out(base, recv);
            }
            recv = self.read_to_one(base.span, recv);
            let base_ty = recv.ty.clone();
            let peeled = base_ty.peeled().clone();
            if matches!(base_ty.peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. }) {
                self.require_unsafe(callee.span, "calling a method through a `^T`");
            }
            // A member with no address has none to hand a method (T-0399).
            self.refuse_unaddressable_receiver(base);
            // `a.clone()`: every `Clone` type has it, plain data included, and nothing
            // declares it as a method — the `clone` an `impl Clone` writes fills a value in
            // from `other` (spec §6.3, D-0106). A type with a `clone` method of its own
            // keeps it.
            if name.name == "clone" && args.is_empty() && !self.has_own_method(base, "clone") {
                self.no_method_type_args(generics, name);
                return self.clone_call(recv, name, e);
            }

            // A method on a generic parameter comes from its bounds, and from nothing else
            // (spec §8.1). Resolution is static: the bound names one trait method, and
            // monomorphization turns the call into a direct one (§7.6).
            // `self` in a trait's default body reaches a method the trait requires through
            // a supertrait as a bound does (spec §7.6, T-0242). A trait object does not: its
            // vtable has the trait's own methods.
            let via_supertrait = match &peeled {
                Ty::Named { sym, .. } => {
                    self.cx.res.symbol(*sym).kind == SymbolKind::Trait
                        && self.is_own_self(recv.id)
                        && !self
                            .cx
                            .table
                            .struct_sig(*sym)
                            .is_some_and(|s| s.overloads.contains_key(&name.name))
                        && self.cx.table.self_trait_bounds(&peeled).is_some_and(|own| {
                            self.cx.table.trait_closure(&own, &peeled).iter().any(|r| {
                                self.cx
                                    .table
                                    .struct_sig(r.trait_sym)
                                    .is_some_and(|s| s.overloads.contains_key(&name.name))
                            })
                        })
                }
                _ => false,
            };
            if ty::is_abstract(&peeled) || via_supertrait {
                let found = self.param_method(&peeled, &name.name, args, span);
                let Some((trait_sym, sig)) = found else {
                    self.no_such_member_on_param(&peeled, name, "method");
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                };
                if self.is_special_trait(trait_sym) {
                    return self.special_member_called(name, args, e);
                }
                if sig.is_mut {
                    self.require_mutable_receiver(base, &base_ty, &name.name);
                }
                // `Self` in the trait's signature is this parameter.
                let sig = instantiate_self(&sig, &peeled);
                // The method's own type parameters, if it has any (D-0108).
                let written =
                    PathSegment { span: name.span, name: name.clone(), generics: generics.clone() };
                let (sig, method_args) =
                    self.solve_method(sig, Some(&written), args, span, &name.name);
                let args = self.check_args(&sig, args, span, &name.name);
                let ty = fallible_result(&sig, self.subst(&sig.ret));
                let callee = hir::Callee::Method {
                    recv: recv.id,
                    owner: trait_sym,
                    name: name.name.clone(),
                    method_args,
                };
                return self.mk(e, ty, hir::ExprKind::Call { callee, args });
            }

            // `n.hash()`, `a.cmp(&b)` on a primitive: the prelude traits the machine's own
            // types implement without an `impl` (spec §11.2, §14.2). Codegen lowers the call
            // to the operator or the shim function it stands for.
            let builtin_receiver =
                matches!(peeled, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Str)
                    || self.cx.table.is_enum(&peeled);
            if builtin_receiver {
                for trait_name in
                    ["Hash", "Eq", "Ord", "Float", "Integer", "Number", "Enum", "Flags"]
                {
                    let Some(trait_sym) = self.cx.table.prelude_trait_named(trait_name) else {
                        continue;
                    };
                    if !self.cx.table.builtin_implements(&peeled, trait_name, &[]) {
                        continue;
                    }
                    let Some(sig) = self
                        .cx
                        .table
                        .struct_sig(trait_sym)
                        .and_then(|s| s.methods.get(&name.name))
                        .cloned()
                    else {
                        continue;
                    };
                    self.no_method_type_args(generics, name);
                    let sig = instantiate_self(&sig, &peeled);
                    let args = self.check_args(&sig, args, span, &name.name);
                    let ty = fallible_result(&sig, self.subst(&sig.ret));
                    let callee = hir::Callee::Method {
                        recv: recv.id,
                        owner: trait_sym,
                        name: name.name.clone(),
                        method_args: Vec::new(),
                    };
                    return self.mk(e, ty, hir::ExprKind::Call { callee, args });
                }
                // `n.sqrt()` on an integer: the method exists, on the other kind of number.
                let other = match peeled {
                    Ty::Int(_) => Some(("Float", "`f32` and `f64`", "as f32")),
                    Ty::Float(_) => Some(("Integer", "the integer types", "as i32")),
                    _ => None,
                };
                let declared_there = other.and_then(|(trait_name, owners, cast)| {
                    let t = self.cx.table.prelude_trait_named(trait_name)?;
                    let sig = self.cx.table.struct_sig(t)?;
                    sig.methods.contains_key(&name.name).then_some((owners, cast))
                });
                if let Some((owners, cast)) = declared_there {
                    let shown = self.cx.name_of(&peeled);
                    self.cx.error_help(
                        codes::NO_SUCH_METHOD,
                        name.span,
                        format!("`{shown}` has no method `{}`", name.name),
                        format!("`{}` is a method of {owners}", name.name),
                        format!(
                            "convert first — `(value {cast}).{}(…)` — since numbers never \
                             convert on their own (spec §5.1, §14.4)",
                            name.name
                        ),
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
            }

            if let Some(sym) = peeled.named() {
                {
                    let type_args: Vec<Ty> = match &peeled {
                        Ty::Named { args, .. } => args.clone(),
                        _ => Vec::new(),
                    };
                    // A base's methods are the derived type's, so the lookup walks the
                    // chain; the type that declared it is the one whose visibility applies
                    // and the one the HIR records (spec §7.3, 18.32).
                    let owner = self.cx.table.method_owner(sym, &name.name).unwrap_or(sym);
                    // A generic base's method reads its `T` as the base's argument (T-0035).
                    let type_args = self.cx.table.args_as(sym, &type_args, owner);
                    if self.is_special_trait(owner) {
                        return self.special_member_called(name, args, e);
                    }
                    if self.hides_an_older(&peeled, owner, &name.name) {
                        if let Some(c) =
                            self.trait_method_call(&recv, base, &peeled, name, generics, args, e)
                        {
                            return c;
                        }
                    }
                    let recv_mut = self.receiver_mutable(base, &base_ty);
                    if let Some((sig, key)) = self.method_by_args(
                        owner,
                        &type_args,
                        &name.name,
                        args,
                        span,
                        Some(recv_mut),
                    ) {
                        self.check_member_visible(
                            owner, &name.name, sig.vis, sig.span, name.span, "method",
                        );
                        // No receiver: it is the type's function, not the value's (§7.3).
                        if sig.takes_self.is_none() {
                            let tname = self.cx.res.symbol(owner).name.clone();
                            self.cx.error_help(
                                codes::NO_SUCH_METHOD,
                                name.span,
                                format!("`{tname}::{}` takes no `self`", name.name),
                                "called on a value",
                                format!(
                                    "call it through the type: `{tname}::{}(…)` (spec §7.3)",
                                    name.name
                                ),
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                        if sig.is_mut {
                            self.require_mutable_receiver(base, &base_ty, &name.name);
                        }
                        self.require_unsafe_call(span, &sig, &name.name);
                        // A trait's generic method is one function per implementation and
                        // type argument, chosen where the receiver's type is known; a trait
                        // object's vtable has no slot for it (D-0108). Only `self` in the
                        // trait's own default body names the trait and is not one.
                        if sig.is_generic()
                            && self.cx.res.symbol(owner).kind == SymbolKind::Trait
                            && !self.is_own_self(recv.id)
                        {
                            let tname = self.cx.res.symbol(owner).name.clone();
                            let r = if sig.is_mut { "&mut " } else { "&" };
                            self.cx.error_help(
                                codes::GENERIC_METHOD_THROUGH_OBJECT,
                                name.span,
                                format!(
                                    "`{tname}::{}` has type parameters of its own, and cannot \
                                     be called through a `^{tname}`",
                                    name.name
                                ),
                                "called through a trait object",
                                format!(
                                    "a trait object's vtable has one function per method, and \
                                     this one is a function per type argument: call it on a \
                                     value whose type is known, or a parameter bounded by \
                                     `{tname}`, `fn f<W: {tname}>(w: {r}W)` (D-0108)"
                                ),
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                        let written = PathSegment {
                            span: name.span,
                            name: name.clone(),
                            generics: generics.clone(),
                        };
                        let (sig, method_args) =
                            self.solve_method(sig, Some(&written), args, span, &name.name);
                        let args = self.check_args(&sig, args, span, &name.name);
                        let ty = fallible_result(&sig, self.subst(&sig.ret));
                        let callee = hir::Callee::Method {
                            recv: recv.id,
                            owner,
                            name: name.name.clone(),
                            method_args,
                        };
                        let call = self.mk(e, ty, hir::ExprKind::Call { callee, args });
                        if let Some(key) = key {
                            self.hir.mark_method_key(call.id, key);
                        }
                        return call;
                    }
                    // A trait's method, through an implementation for this type (spec §7.6).
                    if let Some(c) =
                        self.trait_method_call(&recv, base, &peeled, name, generics, args, e)
                    {
                        return c;
                    }
                    // Not a method: fall through so the field-access path reports.
                    let sig_has_field = self
                        .cx
                        .table
                        .struct_sig(sym)
                        .map(|s| s.fields.iter().any(|f| f.name == name.name))
                        .unwrap_or(false);
                    // A type argument that was refused says nothing of what the type has: one
                    // mistake (invariant 6).
                    if !sig_has_field && peeled.mentions_error() {
                        for a in args {
                            self.expr(a, None);
                        }
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                    // A generic implementation would provide it, but the arguments miss its
                    // bound: `List<Plain>.sort()` wants `Plain: Ord` (spec §7.6, §8.1).
                    if !sig_has_field {
                        if let Some((tr, arg, bound)) =
                            self.cx.table.unmet_bound_for(&peeled, &name.name)
                        {
                            let t = self.cx.name_of(&peeled);
                            let a = self.cx.name_of(&arg);
                            let b = self.cx.trait_ref_name(&bound);
                            let tname = self.cx.res.symbol(tr).name.clone();
                            self.cx.error_help(
                                codes::UNSATISFIED_BOUND,
                                name.span,
                                format!(
                                    "`{t}` has `{}` only when `{a}` implements `{b}`",
                                    name.name
                                ),
                                format!("`{a}` does not implement `{b}`"),
                                if self.cx.trait_out_of_reach(bound.trait_sym) {
                                    self.cx.out_of_reach_help(bound.trait_sym)
                                } else {
                                    format!(
                                        "`{}` comes from `{tname}`, implemented for `{t}` when \
                                         its argument is `{b}`: implement `{b}` for `{a}` (spec \
                                         §7.6)",
                                        name.name
                                    )
                                },
                            );
                            for a in args {
                                self.expr(a, None);
                            }
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                    }
                    if !sig_has_field {
                        let owner = self.cx.res.symbol(sym).name.clone();
                        // A base's methods are among the ones this type has, so they are
                        // among the ones worth suggesting (spec §7.3).
                        let names: Vec<String> = self
                            .cx
                            .table
                            .with_bases(sym)
                            .iter()
                            .filter_map(|s| self.cx.table.methods_sig(*s))
                            .flat_map(|s| s.overloads.keys().cloned())
                            .collect();
                        let suggestion = habits::method_meant(&name.name, &names);
                        // Implemented for another instance only — `get_str` is for a map
                        // whose keys are `String` (spec §7.6, §14.2).
                        let elsewhere = self.cx.table.impl_for_other_instance(&peeled, &name.name);
                        let mut d = match &elsewhere {
                            Some(_) => dz_diag::Diagnostic::error(
                                codes::NO_SUCH_METHOD,
                                format!(
                                    "`{}` has no method `{}`",
                                    self.cx.name_of(&peeled),
                                    name.name
                                ),
                            ),
                            None => dz_diag::Diagnostic::error(
                                codes::NO_SUCH_METHOD,
                                format!("`{owner}` has no method `{}`", name.name),
                            ),
                        }
                        .at(self.cx.file, name.span, "unknown method");
                        if let Some((tr, for_ty)) = elsewhere {
                            let tname = self.cx.res.symbol(tr).name.clone();
                            let shown = self.cx.name_of(&for_ty);
                            d = d.with_help(format!(
                                "`{}` comes from `{tname}`, which is implemented for `{shown}` \
                                 and not for this type (spec §7.6)",
                                name.name
                            ));
                        } else if let Some(found) = self.cx.res.left_out_member(sym, &name.name) {
                            // An imported class's member the header has and the import left
                            // out: its reason, and no "did you mean" (T-0015).
                            d = dz_resolve::explain_left_out(d, &name.name, found);
                        } else if let Some(new) = (self.cx.res.symbol(sym).module
                            == self.cx.res.prelude)
                            .then(|| renamed_positional(&owner, &name.name))
                            .flatten()
                        {
                            // A name `std` gave up when its positional methods took `_at`:
                            // the new name takes the same arguments, so the rename is certain.
                            d = d
                                .with_help(format!(
                                    "a method that takes a position ends in `_at`: this is \
                                     `{new}` (spec §14.4)"
                                ))
                                .with_fix(
                                    format!("rename to `{new}`"),
                                    vec![dz_diag::Edit {
                                        file: self.cx.file,
                                        span: name.span,
                                        text: new.to_owned(),
                                    }],
                                );
                        } else if let Some(s) = suggestion {
                            d = d.did_you_mean(&s);
                        } else if let Some(help) = self.held_help(&peeled) {
                            d = d.with_help(help);
                        }
                        self.cx.diags.push(d);
                        for a in args {
                            self.expr(a, None);
                        }
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
            } else if let Some(c) =
                self.trait_method_call(&recv, base, &peeled, name, generics, args, e)
            {
                // A type with no methods of its own — `f32`, say — has a trait's, through an
                // implementation for it (spec §7.6).
                return c;
            } else if let Ty::Array { elem, .. } = &peeled {
                // An array has its slice's methods: `arr.get(i)` is `arr[..].get(i)`, a
                // writable slice's first where the array may be written (spec §5.3).
                let writable = match &base_ty {
                    Ty::Ref { mutable, .. } => *mutable,
                    _ => self.place_mutability(base) == Some(true),
                };
                for mutable in [true, false] {
                    if mutable && !writable {
                        continue;
                    }
                    let mark = self.hir.mark();
                    let ty = Ty::Slice { mutable, elem: elem.clone() };
                    let whole = self.hir.expr(
                        base.span,
                        ty.clone(),
                        hir::ExprKind::SliceRange { base: recv.id, start: None, end: None },
                    );
                    if let Some(c) =
                        self.trait_method_call(&whole, base, &ty, name, generics, args, e)
                    {
                        return c;
                    }
                    self.hir.rollback(mark);
                }
            } else if let Ty::Slice { mutable: true, elem } = &peeled {
                // A writable slice reads as a read-only one, so it has that one's methods:
                // `get` and `slice` beside its own `get_mut` and `slice_mut` (spec §5.3).
                // Read as `xs[..]`, so the implementation is the read-only slice's.
                let mark = self.hir.mark();
                let read = Ty::Slice { mutable: false, elem: elem.clone() };
                let whole = self.hir.expr(
                    base.span,
                    read.clone(),
                    hir::ExprKind::SliceRange { base: recv.id, start: None, end: None },
                );
                if let Some(c) =
                    self.trait_method_call(&whole, base, &read, name, generics, args, e)
                {
                    return c;
                }
                self.hir.rollback(mark);
            }
        }

        // `Describe::name(&v)` — a trait's method named through the trait (spec §7.6).
        if let ExprKind::Path(p) = &callee.kind {
            if p.segments.len() >= 2 {
                let prefix =
                    Path { span: p.span, segments: p.segments[..p.segments.len() - 1].to_vec() };
                // `T::zero()`, `Self::zero()`, `Small::zero()`: a trait's function with no
                // receiver (spec §7.6, D-0123).
                let last = &p.segments[p.segments.len() - 1];
                if let Some(c) = self.trait_fn_call(&prefix, last, args, e) {
                    return c;
                }
                if let Some(tsym) = self.path_symbol(&prefix) {
                    if self.cx.res.symbol(tsym).kind == SymbolKind::Trait {
                        let method = &p.segments[p.segments.len() - 1];
                        return self.qualified_trait_call(tsym, method, args, e);
                    }
                    // `ButtonState::initial()`, `Dir::first()` — a union's or an enum's function
                    // with no receiver (spec §7.4, §7.5).
                    let kind = self.cx.res.symbol(tsym).kind;
                    if matches!(kind, SymbolKind::Union | SymbolKind::Enum) {
                        let seg = &p.segments[p.segments.len() - 1];
                        if self.is_associated_fn(tsym, &seg.name.name) {
                            return self.associated_call(tsym, &prefix, seg, args, e);
                        }
                    }
                    // `UiElement::draw(self)` — a base's version, called without virtual
                    // dispatch, which is how an `override` builds on what it replaces
                    // (spec §7.3, 18.32).
                    if self.cx.res.symbol(tsym).kind == SymbolKind::Struct {
                        let method = p.segments[p.segments.len() - 1].name.clone();
                        if let Some(owner) = self.cx.table.method_owner(tsym, &method.name) {
                            // A function with no receiver is the type's own, called with
                            // exactly its arguments (spec §7.3).
                            if self.is_associated_fn(owner, &method.name) {
                                if owner != tsym {
                                    self.a_base_declares(tsym, owner, &method, "function");
                                    for a in args {
                                        self.expr(a, None);
                                    }
                                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                                }
                                let seg = &p.segments[p.segments.len() - 1];
                                return self.associated_call(tsym, &prefix, seg, args, e);
                            }
                            return self.qualified_base_call(tsym, owner, &method, args, e);
                        }
                    }
                }
            }
        }

        // A local, a parameter or a field that holds a function hides the module's function, type
        // or builtin of its name in a call too (spec §7.1). One that holds anything else hides none:
        // `total += total(xs)` calls the function.
        let hidden = |p: &Path| {
            p.segments.len() == 1
                && self.local(&p.segments[0].name.name).is_some_and(|l| match l.ty.peeled_refs() {
                    Ty::Optional(t) => matches!(t.peeled_refs(), Ty::Fn { .. }),
                    t => matches!(t, Ty::Fn { .. }),
                })
        };
        let named = match &callee.kind {
            ExprKind::Path(p) if !hidden(p) => Some(p),
            _ => None,
        };
        // A constructor call: `Buffer(8)`, or `Buffer<f32>(8)` for a generic struct.
        if let Some(p) = named {
            if let Some(sym) = self.path_symbol(p) {
                if self.cx.res.symbol(sym).kind == SymbolKind::Struct {
                    let last = p.segments.last().expect("a path has segments");
                    if let Some(c) = self.ctor_call(sym, last, callee.span, args, expected, e) {
                        return c;
                    }
                }
            }
            // A named function: use its signature, which knows about default arguments
            // (spec §7.2). The generic `Ty::Fn` path below cannot, since a function type
            // does not record which parameters have defaults.
            if let Some(sym) = self.path_symbol(p) {
                let sym = self.pick_foreign_overload(sym, args, span);
                // Which of the two it means is not known (T-1102).
                if self.cx.res.redefined.contains(&sym) {
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                if let Some(ItemSig::Fn(sig)) = self.cx.table.get(sym) {
                    let mut sig = sig.clone();
                    let name = self.cx.res.symbol(sym).name.clone();
                    // A generic function is called with concrete types, so its parameters
                    // are solved from the arguments before the call is checked (spec §8.1).
                    // The solution is kept on the call: it is what monomorphization
                    // instantiates the function with.
                    let mut type_args = Vec::new();
                    if sig.is_generic() {
                        let last = p.segments.last().expect("a path has segments");
                        let (solved, targs) =
                            self.solve_call(&sig, last, args, span, &name, false, None);
                        sig = solved;
                        type_args = targs;
                    }
                    if sig.is_unsafe {
                        self.require_unsafe_call(span, &sig, &name);
                    }
                    self.entry_of_a_thread(sym, &mut sig, args);
                    let args = self.check_args(&sig, args, span, &name);
                    let ty = fallible_result(&sig, self.subst(&sig.ret));
                    let callee = hir::Callee::Fn { sym, type_args };
                    return self.mk(e, ty, hir::ExprKind::Call { callee, args });
                }
            }

            // Builtins are untyped until the stdlib exists: arity is checked by
            // `builtin_arity`, and a formatting call's literal by `check_format` (§12.9).
            // `str::from_utf8(bytes)`: the checked way from bytes to text — `none` when they
            // are not valid UTF-8 (spec §5.3). `bytes as str` is the unchecked one.
            if p.segments.len() == 2
                && p.segments[0].name.name == "str"
                && p.segments[1].name.name == "from_utf8"
            {
                let want = Ty::Slice { mutable: false, elem: Arc::new(Ty::Int(IntTy::U8)) };
                if args.len() != 1 {
                    self.cx.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`str::from_utf8` takes 1 argument, found {}", args.len()),
                        "wrong number of arguments",
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                let c = self.expr(&args[0], Some(&want));
                self.expect(&want, &c.ty, args[0].span);
                let kind =
                    hir::ExprKind::Builtin { name: "str_from_utf8".to_owned(), args: vec![c.id] };
                return self.mk(e, Ty::Optional(Arc::new(Ty::Str)), kind);
            }
            // `char::from_u32(n)`: the checked way from a number to a `char`, `none` when it
            // is no Unicode scalar value (spec §5.1, §10.6, T-0394). `n as char` takes a `u8`.
            if p.segments.len() == 2
                && p.segments[0].name.name == "char"
                && p.segments[1].name.name == "from_u32"
            {
                let want = Ty::Int(IntTy::U32);
                if args.len() != 1 {
                    self.cx.error(
                        codes::WRONG_ARG_COUNT,
                        span,
                        format!("`char::from_u32` takes 1 argument, found {}", args.len()),
                        "wrong number of arguments",
                    );
                    for a in args {
                        self.expr(a, None);
                    }
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
                let c = self.expr(&args[0], Some(&want));
                let c = self.read_operand(c, &args[0]);
                self.expect(&want, &c.ty, args[0].span);
                let kind =
                    hir::ExprKind::Builtin { name: "char_from_u32".to_owned(), args: vec![c.id] };
                return self.mk(e, Ty::Optional(Arc::new(Ty::Char)), kind);
            }
            // `std`'s own, which resolution accepts nowhere else.
            if p.segments.len() == 1
                && (dz_resolve::BUILTIN_FNS.contains(&p.segments[0].name.name.as_str())
                    || dz_resolve::STD_BUILTIN_FNS.contains(&p.segments[0].name.name.as_str()))
            {
                let name = p.segments[0].name.name.clone();
                if name == "typeof" {
                    return self.typeof_call(e, &p.segments[0], args, span);
                }
                if name == "dz_type_row" {
                    return self.type_row_call(e, args);
                }
                // `sizeof(T)` and `alignof(T)` take a *type*, and are spellings of `T::size`
                // and `T::align` (spec §5.5).
                if matches!(
                    name.as_str(),
                    "sizeof" | "alignof" | "counted_across_threads" | "compared_by_bytes"
                ) && args.len() == 1
                {
                    if let Some(q) = self.type_argument_query(&name, &args[0]) {
                        return self.mk(e, q.0, q.1);
                    }
                }
                // `countof(A)`: how many types a pack holds, C++'s `sizeof...(A)` (§8.7).
                if name == "countof" && args.len() == 1 {
                    let (ty, kind) = self.count_query(&args[0]);
                    return self.mk(e, ty, kind);
                }
                // Codegen reads these by position, so a missing argument must be a Dazzle
                // diagnostic rather than a panic in the compiler or bad C++ (invariant 7).
                if let Some((lo, hi)) = builtin_arity(&name) {
                    if args.len() < lo || args.len() > hi {
                        let want = if lo == hi { lo.to_string() } else { format!("{lo} or {hi}") };
                        let msg = format!(
                            "`{name}` takes {want} {}, found {}",
                            plural(hi, "argument"),
                            args.len()
                        );
                        if name == "construct" && args.len() > hi {
                            // A constructor's arguments make the value, which `construct`
                            // then stores (spec §14.3, T-0588).
                            self.cx.error_help(
                                codes::WRONG_ARG_COUNT,
                                span,
                                msg,
                                "wrong number of arguments",
                                "`construct` stores one value: give it the constructor's call, \
                                 `construct(dst, T(a, b))` (spec §14.3)",
                            );
                        } else {
                            self.cx.error(
                                codes::WRONG_ARG_COUNT,
                                span,
                                msg,
                                "wrong number of arguments",
                            );
                        }
                        for a in args {
                            self.expr(a, None);
                        }
                        return self.mk(e, Ty::Error, hir::ExprKind::Error);
                    }
                }
                // The placement primitives write memory nothing tracks (spec §5.2, §14.3).
                if matches!(
                    name.as_str(),
                    "construct" | "destroy" | "move_out" | "memcpy" | "memmove" | "static_slice"
                ) {
                    self.require_unsafe(span, &format!("`{name}`"));
                }
                if name == "static_slice" {
                    return self.static_slice_call(e, args);
                }
                if name == "error" {
                    return self.error_call(e, args, span);
                }
                let mut checked: Vec<Checked> = Vec::with_capacity(args.len());
                if matches!(name.as_str(), "construct" | "destroy" | "move_out") {
                    let dst = self.storage(&args[0]);
                    let place = dst.ty.clone();
                    checked.push(dst);
                    // What `construct` stores is of the storage's type, as what an assignment
                    // does is (spec §14.3, T-1110).
                    if let Some(value) = args.get(1) {
                        let v = self.expr(value, Some(&place));
                        if self.stored_in_a_pointer(&args[0], &place, &v.ty) {
                            return self.mk(e, Ty::Error, hir::ExprKind::Error);
                        }
                        self.expect(&place, &v.ty, value.span);
                        self.own_store(&place, value, v.id);
                        self.reject_temporary_slice(&place, value, &v.ty);
                        checked.push(v);
                    }
                    // What they write has to be writable: a `^T` promises its pointee is only
                    // read (spec §5.2).
                    if !matches!(checked[0].ty, Ty::Error) {
                        self.require_writable(&args[0], &name);
                    }
                } else {
                    checked.extend(args.iter().map(|a| self.expr(a, None)));
                }
                if name == "memcpy" || name == "memmove" {
                    if let (Some(dst), Some(c)) = (args.first(), checked.first()) {
                        if matches!(
                            c.ty,
                            Ty::Ptr { mutable: false, .. } | Ty::OwnPtr { mutable: false, .. }
                        ) {
                            let n = self.cx.name_of(&c.ty);
                            self.cx.error_help(
                                codes::NOT_MUTABLE,
                                dst.span,
                                format!("`{name}` writes through its first argument"),
                                format!("this is a read-only `{n}`"),
                                "the destination must be a `^mut` pointer (spec §5.2, §14.3)",
                            );
                        }
                    }
                }
                let ids = checked.iter().map(|c| c.id).collect();
                // `blackbox` hands back exactly what it was given (spec §19 M15). Its type
                // cannot come from the fixed table: the whole point is that the value
                // survives, and a benchmark passes whatever it is measuring.
                // `move_out(p[i])` hands back the value that was in the storage (spec §14.3).
                let ty = if matches!(name.as_str(), "blackbox" | "move_out") {
                    checked.first().map(|c| c.ty.clone()).unwrap_or(Ty::Void)
                } else {
                    builtin_call_type(&name)
                };
                return self.mk(e, ty, hir::ExprKind::Builtin { name, args: ids });
            }
        }

        let outer = self.method_callee.replace(callee.span);
        let c = self.expr(callee, None);
        self.method_callee = outer;
        // `handlers[0](x)`, `for &f in handlers { f(x) }`: a function reached through a
        // reference is read out of it and called, as it is plain data (spec §5.4, D-0182).
        // Through each one there is: an element of a `List<&mut fn()>` is a reference to one.
        let c = if matches!(self.subst(&c.ty).peeled_refs(), Ty::Fn { .. }) {
            self.read_to(callee.span, c, |t| matches!(t, Ty::Fn { .. }))
        } else {
            c
        };
        let callee_ty = c.ty.clone();
        let (ty, arg_ids) = match &callee_ty {
            Ty::Fn { params, ret, main_thread, is_unsafe, .. } => {
                if is_unsafe.0 {
                    let shown = self.cx.name_of(&callee_ty);
                    let safe = Ty::Fn {
                        params: params.clone(),
                        ret: ret.clone(),
                        kills: ty::FnKills::none(),
                        main_thread: *main_thread,
                        is_unsafe: ty::Unsafe(false),
                        view: false,
                    };
                    let safe = self.cx.name_of(&safe);
                    self.require_unsafe_because(
                        span,
                        &format!("calling through `{shown}`"),
                        format!(
                            "a function pointer C gave may be of another type than C declares, \
                             as a loader's are, and an `unsafe fn` asks something of its caller. \
                             Wrap the call in `unsafe {{ … }}` to vouch for it, or give the \
                             function the type you know it has once, `f as ^void as {safe}` in \
                             `unsafe` (spec §5.4, §15.2)"
                        ),
                    );
                }
                if main_thread.0 {
                    // Inside `unsafe` too, as a call by name is (T-0707): C's are always there.
                    self.needs_main_thread_as(
                        span,
                        "calls a `#[main_thread] fn`, which runs on the main thread only"
                            .to_owned(),
                        true,
                    );
                }
                let params = params.clone();
                let ids = self.fn_value_args(&params, args, span);
                ((**ret).clone(), ids)
            }
            // Nothing is called of what never comes, `panic!(…).draw()`.
            Ty::Never => {
                for a in args {
                    self.expr(a, None);
                }
                return c;
            }
            t => {
                if matches!(t.peeled_refs(), Ty::Optional(inner) if matches!(**inner, Ty::Fn { .. }))
                {
                    // A C function pointer, which may be null (spec §15.2, T-0381).
                    let n = self.cx.name_of(t);
                    self.cx.error_help(
                        codes::NOT_CALLABLE,
                        callee.span,
                        format!("`{n}` is not callable"),
                        "a function or `none`",
                        "it may be `none`, as a C function pointer may be null: call what it \
                         holds through `or`, `(f or return)(x)`, or bind it with `if let g = f` \
                         (spec §15.2)",
                    );
                } else if !t.is_wildcard() {
                    let n = self.cx.name_of(t);
                    self.cx.error(
                        codes::NOT_CALLABLE,
                        callee.span,
                        format!("`{n}` is not callable"),
                        "not a function",
                    );
                }
                let ids = args.iter().map(|a| self.expr(a, None).id).collect();
                (Ty::Error, ids)
            }
        };
        let callee = hir::Callee::Value(c.id);
        self.mk(e, ty, hir::ExprKind::Call { callee, args: arg_ids })
    }

    /// `Buffer(8)`: a call of one of `sym`'s constructors, `last` the path's segment that
    /// may write its type arguments, and `expected` the type wanted there, which gives those
    /// neither it nor the arguments do. `None` where no constructor was picked, which
    /// `pick_ctor` has reported.
    fn ctor_call(
        &mut self,
        sym: SymbolId,
        last: &dz_ast::PathSegment,
        callee_span: Span,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Option<Checked> {
        let span = e.span;
        // `List([1, 2, 3])`: the literal, made one (spec §14.2, D-0278).
        if let [Expr { kind: ExprKind::ArrayLit(elems), .. }] = args {
            if let Some(kind) = self.collection_kind(sym) {
                return Some(self.collection_of_literal(sym, last, kind, elems, expected, e));
            }
        }
        let ctors = self.cx.table.struct_sig(sym).map(|s| s.ctors.clone()).unwrap_or_default();
        let name = self.cx.res.symbol(sym).name.clone();
        let index = self.pick_ctor(&ctors, args, span, &name);
        let sig = ctors.get(index).cloned()?;
        // A constructor is a member, private unless it says otherwise, so a type can make
        // its values only through its own functions (spec §4).
        self.check_member_visible(sym, &name, sig.vis, sig.span, callee_span, "constructor");
        // A generic struct's parameters are solved exactly as a generic function's are:
        // written (`Buffer<f32>(8)`) or inferred from the arguments (spec §8.1), and what is
        // left from the type wanted, `let xs: List<i32> = List()` (D-0193). The result is the
        // instantiation.
        let (sig, ty) = if self.cx.table.is_generic(sym) && last.name.name == "Self" {
            // `Self(8)` in `Buffer<T>` makes one of the same `T`, whatever it is given.
            let args = self.owner_args(sym, last);
            (self.cx.instantiate_sig(sym, &args, &sig), Ty::Named { sym, args })
        } else if self.cx.table.is_generic(sym) {
            let generic = FnSig { generics: self.cx.table.type_params(sym).to_vec(), ..sig };
            let handle = self.cx.is_prelude_handle(sym);
            let own = generic.generics.iter().map(|d| Ty::Param(d.param.clone())).collect();
            // A `T?` is filled from a `T`.
            let wanted = match expected.map(|t| self.subst(t)) {
                Some(Ty::Optional(inner)) => (*inner).clone(),
                Some(t) => t,
                None => Ty::Error,
            };
            let made = Some((Ty::Named { sym, args: own }, wanted));
            let (solved, targs) = self.solve_call(&generic, last, args, span, &name, handle, made);
            (solved, Ty::Named { sym, args: targs })
        } else {
            (sig, Ty::plain(sym))
        };
        // A C++ constructor is given the object it makes, and may keep it.
        self.require_unsafe_call(span, &sig, &format!("{name}::{name}"));
        let args = self.check_args(&sig, args, span, &name);
        self.refuse_abstract(sym, span);
        let callee = hir::Callee::Ctor { owner: sym, index };
        Some(self.mk(e, ty, hir::ExprKind::Call { callee, args }))
    }

    /// The function given to `spawn` may kill what is under a `#[thread_local]` static: it is the
    /// new thread's first, so nothing called it that could hold a view of the thread's own (spec
    /// §6.7, §22.11, D-0275). So the parameter's type allows what the function kills of those.
    fn entry_of_a_thread(&mut self, sym: SymbolId, sig: &mut FnSig, args: &[Expr]) {
        let spawns = self.cx.prelude_decl("spawn", SymbolKind::Fn) == Some(sym);
        let (true, Some(entry), Some(first)) = (spawns, args.first(), sig.params.first_mut())
        else {
            return;
        };
        let Ty::Fn { kills: given, .. } = self.expr_quiet_as(entry, &first.ty) else { return };
        let own = given.of_statics(|s| self.cx.table.is_thread_local(s));
        if let (Ty::Fn { kills, .. }, false) = (&mut first.ty, own.kills_no_static()) {
            *kills = own;
        }
    }

    /// `Event::Sound(5)`: a variant carrying a struct is built as its struct is, so the
    /// call is that struct's constructor's, and `Event::Sound(s)` wraps a `Sound` already
    /// made (spec §7.5; the user's call, T-0041). `None` where the path is not such a
    /// variant.
    pub(super) fn carried_variant_call(
        &mut self,
        p: &Path,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Option<Checked> {
        let (owner, index) = self.union_variant_path(p)?;
        self.carried(owner, index)?;
        let union_args = self.variant_args(p, owner, expected, None);
        let last = p.segments.last().expect("a path has segments");
        Some(self.variant_from_call(owner, index, union_args, last, args, e))
    }

    /// `.Sound(5)` where an `Event` is wanted: [`Self::carried_variant_call`] with the union
    /// taken from what is expected, as `.Sound{ id: 5 }` takes it (spec §7.5).
    pub(super) fn carried_dot_call(
        &mut self,
        name: &Ident,
        args: &[Expr],
        expected: Option<&Ty>,
        e: &Expr,
    ) -> Option<Checked> {
        let want = match expected.map(|t| self.subst(t))? {
            Ty::Optional(inner) => (*inner).clone(),
            t => t,
        };
        let Ty::Named { sym: owner, args: union_args } = want else { return None };
        let index = match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => {
                variants.iter().position(|v| v.name == name.name)?
            }
            _ => return None,
        };
        self.carried(owner, index)?;
        let last =
            dz_ast::PathSegment { span: name.span, name: name.clone(), generics: Vec::new() };
        Some(self.variant_from_call(owner, index, union_args, &last, args, e))
    }

    /// The struct `owner`'s variant `index` carries, if it is a bare one.
    pub(super) fn carried(&self, owner: SymbolId, index: usize) -> Option<SymbolId> {
        match self.cx.table.get(owner) {
            Some(ItemSig::Union { variants, .. }) => variants.get(index)?.carries,
            _ => None,
        }
    }

    /// The variant `index` of `owner`, carrying a struct, from a call's arguments: the one
    /// value wrapped when it is that struct, its constructor's arguments otherwise.
    fn variant_from_call(
        &mut self,
        owner: SymbolId,
        index: usize,
        union_args: Vec<Ty>,
        last: &dz_ast::PathSegment,
        args: &[Expr],
        e: &Expr,
    ) -> Checked {
        let carried = self.carried(owner, index).expect("a bare variant");
        let union_ty = Ty::Named { sym: owner, args: union_args };
        let carried_ty = Ty::plain(carried);
        let wraps = args.len() == 1
            && matches!(self.expr_quiet_as(&args[0], &carried_ty),
                Ty::Named { sym, .. } if sym == carried);
        let value = if wraps {
            let c = self.expr(&args[0], Some(&carried_ty));
            self.expect(&carried_ty, &c.ty, args[0].span);
            c
        } else {
            match self.ctor_call(carried, last, last.span, args, None, e) {
                Some(c) => c,
                None => {
                    for a in args {
                        self.expr(a, None);
                    }
                    let union = self.cx.res.symbol(owner).name.clone();
                    let name = self.cx.res.symbol(carried).name.clone();
                    let variant = &last.name.name;
                    self.cx.error_help(
                        codes::NOT_CALLABLE,
                        last.span,
                        format!("`{name}` has no constructor for `{union}::{variant}(…)` to call"),
                        format!("only a `{name}` can be given here"),
                        format!(
                            "write its fields, `{union}::{variant}{{ … }}`, or give it a `{name}` \
                             already made (spec §7.5)"
                        ),
                    );
                    return self.mk(e, Ty::Error, hir::ExprKind::Error);
                }
            }
        };
        let kind = hir::ExprKind::UnionVariant {
            owner,
            index,
            payload: vec![Some(value.id)],
            whole: true,
        };
        self.mk(e, union_ty, kind)
    }

    /// The storage `construct`, `destroy` or `move_out` is given (spec §14.3). A reference names
    /// its referent's, as the target of an assignment does (spec §5.2, D-0141): `construct(r, v)`
    /// on an `r: &mut T` stores the `T`. One reached by an index or `^` is a slot that holds a
    /// reference, a container's element, and is itself the storage.
    fn storage(&mut self, dst: &Expr) -> Checked {
        let c = self.expr(dst, None);
        match (&dst.kind, self.subst(&c.ty)) {
            (ExprKind::Path(_) | ExprKind::Field { .. }, Ty::Ref { inner, .. }) => {
                self.hir.expr(dst.span, (*inner).clone(), hir::ExprKind::Deref(c.id))
            }
            _ => c,
        }
    }

    /// Whether `construct(p, v)` was given the pointer to where `v` goes rather than the place,
    /// `p[0]`, having said so.
    fn stored_in_a_pointer(&mut self, dst: &Expr, place: &Ty, value: &Ty) -> bool {
        let Ty::Ptr { inner, .. } = self.subst(place) else { return false };
        let value = self.subst(value);
        let holds = |t: &Ty| !matches!(t, Ty::Error) && assignable(t, &value);
        if value.is_wildcard() || assignable(place, &value) || !holds(&inner) {
            return false;
        }
        let pointer = self.cx.name_of(place);
        let text = self.cx.text(dst.span).unwrap_or("p");
        self.cx.error_help(
            codes::TYPE_MISMATCH,
            dst.span,
            "`construct` stores a value in a place, and this is a pointer to one",
            format!("this is a `{pointer}`"),
            format!("name the place it points to: `construct({text}[0], …)` (spec §14.3)"),
        );
        true
    }

    /// `error(code?, "…", args…)` (spec §9.1, §9.2): the `Error` it builds, a literal of
    /// `std`'s struct — its code, its message formatted as `format!` formats one, so any
    /// `Format` argument is written, and its `#location` — handed to `error`, which fails
    /// with it. The message is placed as `format!`'s `String` is, where the caller keeps
    /// the error (§14.6, T-0617).
    fn error_call(&mut self, e: &Expr, args: &[Expr], span: Span) -> Checked {
        let fails = Ty::Fallible(Arc::new(Ty::Never));
        // The code is optional and comes first: a first argument that is not the format
        // string is the code (§9.1).
        let has_code = args.len() > 1 && format_literal(&args[0]).is_none();
        let at = usize::from(has_code);
        let error = self.cx.prelude_decl("Error", SymbolKind::Struct);
        let (Some(error), true) = (error, args.len() > at) else {
            if args.len() <= at {
                self.cx.error_help(
                    codes::BAD_FORMAT_STRING,
                    span,
                    "`error` needs a format string",
                    "no format string",
                    "write `error(\"…\")` (spec §9.1)",
                );
            }
            for a in args {
                self.expr(a, None);
            }
            return self.mk(e, fails, hir::ExprKind::Error);
        };
        let code = if has_code {
            let c = self.expr(&args[0], None);
            let integral = c.ty.is_integral() || self.cx.table.is_enum(&c.ty);
            if !integral && !c.ty.is_wildcard() && !c.ty.mentions_error() {
                let shown = self.cx.name_of(&c.ty);
                self.cx.error_help(
                    codes::TYPE_MISMATCH,
                    args[0].span,
                    format!("an error's code is a `u32`, and this is a `{shown}`"),
                    "not an integer or an enum",
                    "give a number, or a variant of an enum of your own (spec §9.2)",
                );
            }
            let cast = hir::ExprKind::Cast { operand: c.id, explicit: false };
            Some(self.hir.expr(args[0].span, Ty::Int(IntTy::U32), cast).id)
        } else {
            None
        };
        let format = Ident { span, name: "format".to_owned() };
        let message = self.format_macro(e, &format, &args[at..]);
        let location = hir::ExprKind::Intrinsic { name: "location".into(), args: Vec::new() };
        let location = self.hir.expr(span, Ty::Builtin(ty::BuiltinTy::SourceLocation), location);
        let names: Vec<String> = self
            .cx
            .table
            .struct_sig(error)
            .map(|s| s.fields.iter().map(|f| f.name.clone()).collect())
            .unwrap_or_default();
        let fields = names
            .iter()
            .map(|n| match n.as_str() {
                "code" => code,
                "message" => Some(message.id),
                "location" => Some(location.id),
                _ => None,
            })
            .collect();
        let value = hir::ExprKind::StructLit { ty: error, fields };
        let value = self.hir.expr(span, Ty::plain(error), value).id;
        self.mk(e, fails, hir::ExprKind::Builtin { name: "error".into(), args: vec![value] })
    }
}

/// `SourceLocation`, read through a reference as `.` would.
pub(crate) fn is_source_location(t: &Ty) -> bool {
    matches!(t.peeled_refs(), Ty::Builtin(dz_hir::ty::BuiltinTy::SourceLocation))
}

/// How many arguments a builtin takes, where codegen depends on the count. `None` for the
/// variadic formatting calls, which §12.9's format-string checking will cover.
fn builtin_arity(name: &str) -> Option<(usize, usize)> {
    Some(match name {
        "destroy"
        | "move_out"
        | "sizeof"
        | "alignof"
        | "countof"
        | "blackbox"
        | "dyn_sizeof"
        | "dyn_alignof"
        | "counted_across_threads"
        | "compared_by_bytes"
        | "reload_value" => (1, 1),
        // `construct(dst)` default-constructs; `construct(dst, v)` copies or moves in.
        "construct" => (1, 2),
        "memcpy" | "memmove" => (3, 3),
        "static_slice" => (2, 2),
        _ => return None,
    })
}

fn builtin_call_type(name: &str) -> Ty {
    match name {
        "sizeof" | "alignof" | "countof" | "dyn_sizeof" | "dyn_alignof" => Ty::Int(IntTy::Usize),
        // `error(...)` is the failure case of whatever `!->` signature encloses it, so its
        // payload is `Never` and unifies with any success type (spec §9.1).
        "error" => Ty::Fallible(Arc::new(Ty::Never)),
        "counted_across_threads" | "compared_by_bytes" => Ty::Bool,
        _ => Ty::Void,
    }
}
