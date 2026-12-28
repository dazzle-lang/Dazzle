//! Calls, of a function, a wrapper or a constructor.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn call(
        &mut self,
        e: ExprId,
        callee: &hir::Callee,
        args: &[ExprId],
        ty: &Ty,
    ) -> Expr {
        use hir::Callee as C;
        // Only this call's argument types, not those of a call among its arguments.
        let want_arg_tys = std::mem::take(&mut self.want_arg_tys);
        // Likewise what an `or` on this call asks of it (`or_expr`).
        let out_req = self.out_req.take();
        if let Some(v) = self.wrapped_call(e, callee, args, ty) {
            return self.static_text(callee, v);
        }
        let (fname, recv, callee_body): (Option<String>, Option<ExprId>, Option<crate::BodyRef>) =
            match callee {
                C::Fn { sym, type_args } => {
                    let f = self.g.fn_name(*sym, type_args);
                    let b = self.g.fn_body(*sym, type_args);
                    (f.map(|f| self.timed_wait(f)), None, b)
                }
                C::Ctor { owner, index } => {
                    let oargs = match ty {
                        Ty::Named { args, .. } => args.clone(),
                        _ => Vec::new(),
                    };
                    let member = BodyOwner::Ctor { owner: *owner, index: *index };
                    let f = self.g.member_name(*owner, &oargs, &member, &format!("new{index}"));
                    let b = self.g.member_body(*owner, &oargs, &member);
                    (f, None, b)
                }
                C::Method { recv, owner, name, method_args } => {
                    // Through a reference, a `virtual` method is the object's own, read from
                    // its table (spec §7.3). On a value the type is known, and the call is
                    // the type's own.
                    let virtual_call = self.g.table.struct_sig(*owner).is_some_and(|s| {
                        s.methods.get(name).is_some_and(|m| m.dispatch != dz_ast::Dispatch::Static)
                    });
                    if virtual_call {
                        if let Some(object) = self.object_pointer(*recv) {
                            return self.virtual_call(object, name, args, ty);
                        }
                    }
                    let recv_ty = self.ty(*recv).peeled().clone();
                    let is_trait = self.g.res.symbol(*owner).kind == SymbolKind::Trait;
                    if is_trait && self.dyn_handle_of(*recv).is_some() {
                        return self.dyn_call(*recv, *owner, name, args);
                    }
                    // A trait the type has with no `impl`, whose methods are C's own operators
                    // and functions: `std`'s `Number`, `Hash`, `Ord` and the like on a machine's
                    // type (spec §11.2, §14.4). Asked of the trait, never of the method's name:
                    // a program's own trait may have a `clamp` too (T-1371).
                    let built_in = is_trait
                        && self
                            .g
                            .table
                            .prelude_names_of(*owner)
                            .is_some_and(|t| self.g.table.builtin_implements(&recv_ty, t, &[]));
                    if built_in {
                        if let Some(v) = self.primitive_trait_call(*recv, &recv_ty, name, args) {
                            return v;
                        }
                    }
                    // `k.name()`: an enum's `Enum`, made per enum (D-0130).
                    if is_trait
                        && self.g.table.is_dazzle_enum(&recv_ty)
                        && self.g.table.prelude_names_of(*owner) == Some("Enum")
                    {
                        let Some(f) = self.g.enum_fn(&recv_ty, name, ty, None) else {
                            return self.unsupported(format!("`Enum::{name}`"));
                        };
                        let r = self.expr(*recv);
                        let rt = self.ty(*recv).clone();
                        let r = self.one_reference(r, &rt);
                        let r = if matches!(self.ty(*recv), Ty::Ref { .. } | Ty::Ptr { .. }) {
                            r.deref()
                        } else {
                            r
                        };
                        return Expr::call(f, vec![r]);
                    }
                    // `f.has(.A)`: a `#[flags]` enum's `Flags`, made per enum (D-0175). The
                    // two that change `f` take it by address.
                    if is_trait
                        && self.g.table.is_flags_enum(&recv_ty)
                        && self.g.table.prelude_names_of(*owner) == Some("Flags")
                    {
                        let Some(f) = self.g.flags_fn(&recv_ty, name) else {
                            return self.unsupported(format!("`Flags::{name}`"));
                        };
                        let by_ref = matches!(self.ty(*recv), Ty::Ref { .. } | Ty::Ptr { .. });
                        let r = self.expr(*recv);
                        let rt = self.ty(*recv).clone();
                        let r = self.one_reference(r, &rt);
                        let r = match (name.as_str(), by_ref) {
                            ("has", true) => r.deref(),
                            ("has", false) => r,
                            (_, true) => r,
                            (_, false) => r.addr(),
                        };
                        let mark = self.out.last().map_or(0, Vec::len);
                        let given = self.args_in_order(args);
                        let r = match name.as_str() {
                            "has" => self.before_args(r, *recv, &recv_ty, mark, args, &given),
                            _ => r,
                        };
                        let mut vals = vec![r];
                        vals.extend(given);
                        return Expr::call(f, vals);
                    }
                    if built_in && matches!(recv_ty, Ty::Int(_) | Ty::Float(_)) {
                        // `std`'s number traits and the operators on a number (spec §14.4).
                        // A method neither handles (`2.0 * v`'s `mul`) is called as any other is,
                        // which lowers the receiver and arguments again: what lowering them
                        // here emitted is taken back first, or a receiver that is a block,
                        // `unsafe { (value as ^f32)^ }.format(f)`, ran twice.
                        let mark = (
                            self.out.last().map_or(0, Vec::len),
                            self.stmt_drops.len(),
                            self.lifted.len(),
                        );
                        let r = self.expr(*recv);
                        let rt = self.ty(*recv).clone();
                        let r = self.one_reference(r, &rt);
                        let r =
                            if matches!(self.ty(*recv), Ty::Ref { .. }) { r.deref() } else { r };
                        let before = self.out.last().map_or(0, Vec::len);
                        let given = self.args_in_order(args);
                        let r = self.before_args(r, *recv, &recv_ty, before, args, &given);
                        let mut operands = vec![r];
                        operands.extend(given);
                        // `2.0 * v`: an operator whose right operand is no number is the
                        // number's implementation for that type, `impl Mul<Vec2> for f32`,
                        // called as any other is (spec §11.2, T-0753).
                        let numbers = !args.first().is_some_and(|a| {
                            !matches!(self.ty(*a).peeled(), Ty::Int(_) | Ty::Float(_))
                        });
                        if let Some(op) = operator_method(name).filter(|_| numbers) {
                            if operands.len() == 2 {
                                let b = operands.pop().unwrap();
                                let a = operands.pop().unwrap();
                                let b = if matches!(
                                    args.first().map(|a| self.ty(*a)),
                                    Some(Ty::Ref { .. })
                                ) {
                                    b.deref()
                                } else {
                                    b
                                };
                                return match op {
                                    BinaryOp::Eq => Expr::binary("==", a, b),
                                    BinaryOp::Ne => Expr::binary("!=", a, b),
                                    BinaryOp::Lt => Expr::binary("<", a, b),
                                    BinaryOp::Le => Expr::binary("<=", a, b),
                                    BinaryOp::Gt => Expr::binary(">", a, b),
                                    BinaryOp::Ge => Expr::binary(">=", a, b),
                                    _ => {
                                        let at = self.body.expr(e).span;
                                        self.arith(op, &recv_ty, a, b, at)
                                    }
                                };
                            }
                        }
                        if let Some(c) = self.g.num_call(name, &recv_ty, operands) {
                            return c;
                        }
                        if let Some(out) = self.out.last_mut() {
                            out.truncate(mark.0);
                        }
                        self.stmt_drops.truncate(mark.1);
                        self.lifted.truncate(mark.2);
                    }
                    if is_trait {
                        let arg = args.first().map(|a| self.ty(*a).clone());
                        match self.g.table.resolve_impl(
                            *owner,
                            &recv_ty,
                            name,
                            arg.as_ref(),
                            Some(ty),
                        ) {
                            Some((imp, map)) => {
                                let f = self.g.impl_fn_name(imp, &map, name, method_args);
                                let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                                (f, Some(*recv), b)
                            }
                            None => {
                                let what = format!(
                                    "a call of `{name}` on {}, whose implementation the prototype cannot find",
                                    self.g.mangle(&recv_ty)
                                );
                                return self.unsupported(what);
                            }
                        }
                    } else {
                        let oargs = match &recv_ty {
                            Ty::Named { sym, args } if sym == owner => args.clone(),
                            Ty::Named { sym, args } => self.g.table.args_as(*sym, args, *owner),
                            _ => Vec::new(),
                        };
                        let (f, b) = if method_args.is_empty() {
                            let member = BodyOwner::Method { owner: *owner, name: name.clone() };
                            let f =
                                self.g.member_name(*owner, &oargs, &member, &names::method(name));
                            let b = self.g.member_body(*owner, &oargs, &member);
                            (f, b)
                        } else {
                            let f = self.g.method_instance_name(*owner, &oargs, name, method_args);
                            let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                            (f, b)
                        };
                        (f, Some(*recv), b)
                    }
                }
                C::Assoc { owner, type_args, name, method_args } => {
                    let (f, b) = if method_args.is_empty() {
                        let member = BodyOwner::Method { owner: *owner, name: name.clone() };
                        let f =
                            self.g.member_name(*owner, type_args, &member, &names::method(name));
                        let b = self.g.member_body(*owner, type_args, &member);
                        (f, b)
                    } else {
                        let f = self.g.method_instance_name(*owner, type_args, name, method_args);
                        let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                        (f, b)
                    };
                    (f, None, b)
                }
                // `Kind::from_value(n)`: an enum's `Enum` has no implementation; it is made
                // per enum, as the C++ build's (D-0130).
                C::TraitFn { trait_sym, self_ty, name, .. }
                    if self.g.table.is_dazzle_enum(self_ty)
                        && self.g.table.prelude_names_of(*trait_sym) == Some("Enum") =>
                {
                    let given = args.first().map(|a| self.ty(*a).peeled_refs().clone());
                    let Some(f) = self.g.enum_fn(self_ty, name, ty, given.as_ref()) else {
                        return self.unsupported(format!("`Enum::{name}`"));
                    };
                    let vals = self.args_in_order(args);
                    return Expr::call(f, vals);
                }
                C::TraitFn { trait_sym, self_ty, name, method_args } => {
                    let arg = args.first().map(|a| self.ty(*a).clone());
                    match self.g.table.resolve_impl(
                        *trait_sym,
                        self_ty,
                        name,
                        arg.as_ref(),
                        Some(ty),
                    ) {
                        Some((imp, map)) => {
                            let f = self.g.impl_fn_name(imp, &map, name, method_args);
                            let b = f.as_ref().and_then(|f| self.g.requested_body(f));
                            (f, None, b)
                        }
                        None => {
                            return self
                                .unsupported(format!("`{name}` on a type with no implementation"))
                        }
                    }
                }
                // `Base::m(self)`: the base's own body, called as written whatever the object
                // is (spec §7.3, 18.32).
                C::BaseMethod { recv, owner, name } => {
                    let owner = self.g.table.method_owner(*owner, name).unwrap_or(*owner);
                    let oargs = match self.ty(*recv).peeled() {
                        Ty::Named { sym, args } => self.g.table.args_as(*sym, args, owner),
                        _ => Vec::new(),
                    };
                    let member = BodyOwner::Method { owner, name: name.clone() };
                    let f = self.g.member_name(owner, &oargs, &member, &names::method(name));
                    let b = self.g.member_body(owner, &oargs, &member);
                    (f, Some(*recv), b)
                }
                C::Value(f) => {
                    let f = *f;
                    let fv = self.expr(f);
                    let mark = self.out.last().map_or(0, Vec::len);
                    let vals = self.args_in_order(args);
                    let ft = self.ty(f).clone();
                    let fv = self.before_args(fv, f, &ft, mark, args, &vals);
                    // Each argument as the function type's parameter: a variadic function
                    // as a value takes its slice, which `[5, 6]` becomes (spec §8.7).
                    let vals = match self.ty(f).peeled().clone() {
                        Ty::Fn { params, .. }
                            if params.len() == vals.len() && args.len() == vals.len() =>
                        {
                            let mut out = Vec::with_capacity(vals.len());
                            for ((v, a), p) in vals.into_iter().zip(args).zip(params.iter()) {
                                let at = self.ty(*a).clone();
                                out.push(self.coerce(v, &at, p));
                            }
                            out
                        }
                        _ => vals,
                    };
                    let mut vals = vals;
                    let fty = self.ty(f).peeled().clone();
                    if let Ty::Fn { ret, .. } = &fty {
                        if self.g.passes_result(ret) {
                            vals.push(self.call_placement(e));
                        }
                    }
                    if let Ty::Fn { params, ret, view: true, .. } = &fty {
                        return self.call_view_fn(fv, params, ret, vals);
                    }
                    return Expr::CallPtr(Box::new(fv), vals);
                }
            };
        let Some(fname) = fname else {
            let what = match callee {
                C::Fn { sym, .. } => {
                    let s = self.g.res.symbol(*sym);
                    format!("`{}` of module `{}`", s.name, self.g.ws.module(s.module).name)
                }
                C::Method { name, .. } | C::Assoc { name, .. } | C::TraitFn { name, .. } => {
                    format!("`{name}`")
                }
                _ => format!("{callee:?}").chars().take(120).collect(),
            };
            return self
                .unsupported(format!("a call of {what}, whose body the prototype cannot find"));
        };
        let mut vals = Vec::new();
        if let Some(r) = recv {
            // The receiver: by pointer when the method takes `&self` or `&mut self`.
            let by_ref = callee_body.as_deref().map(self_behind_pointer);
            let rv = match by_ref {
                // A method called through a pointer is given the pointer (spec §5.2). A `^T`
                // is `T const*` to C, and `self` a plain pointer: `p^.format(…)`.
                Some(true) if matches!(self.ty(r), Ty::Ptr { .. } | Ty::OwnPtr { .. }) => {
                    let v = self.expr(r);
                    let rt = self.ty(r).clone();
                    let want = Ty::Ref { mutable: true, inner: rt.peeled().clone().into() };
                    self.as_reference(v, &rt, &want)
                }
                Some(true) if self.through_read_only(r) => {
                    let v = self.pointer_to(r);
                    let pt = self.ty(r).peeled().clone();
                    let c = format!("{}*", self.g.c_ty(&pt));
                    Expr::Cast(c, Box::new(v))
                }
                Some(true) => self.pointer_to(r),
                _ => {
                    let rt = self.ty(r).clone();
                    let v = self.expr(r);
                    if is_view(rt.peeled_refs()) {
                        self.viewed(v, &rt)
                    } else if matches!(rt, Ty::Ref { .. }) {
                        self.one_reference(v, &rt).deref()
                    } else {
                        v
                    }
                }
            };
            vals.push(rv);
        }
        // The defaults it leaves out, and whether any calls something: what is given is then
        // complete before it (spec §7.2).
        let trait_defaults = self.trait_defaults(callee);
        let defaults_call = callee_body.as_ref().is_some_and(|b| {
            let given = self.flat_items(args).len();
            let first = usize::from(recv.is_some()) + usize::from(takes_self_ctor(b));
            (given..b.params.len().saturating_sub(first)).any(|i| {
                let of = |b: &Body| b.param_defaults.get(i).copied().flatten();
                match (of(b), &trait_defaults) {
                    (Some(d), _) => default_calls(b, d),
                    (None, Some((tb, _))) => of(tb).is_some_and(|d| default_calls(tb, d)),
                    (None, None) => false,
                }
            })
        });
        if (!args.is_empty() || defaults_call) && !vals.is_empty() {
            let r = vals.pop().unwrap();
            let rt = self.ty(recv.unwrap()).clone();
            let by_ref = callee_body.as_deref().is_some_and(self_behind_pointer);
            // A view or a pointer an argument gives another value is read before it (T-1395).
            let through = !by_ref && matches!(rt, Ty::Ref { .. }) && !lends_view(&rt);
            // The object a pointer is read for, `p^.m()`, or its own where the method is lent it.
            let kept = match self.body.expr(recv.unwrap()).kind {
                ExprKind::Deref(p) if by_ref => Some(p),
                _ if by_ref
                    && !matches!(rt, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }) =>
                {
                    None
                }
                _ => recv,
            };
            let written = kept.is_some_and(|k| self.receiver_written(k, through, args));
            let r = if r.is_simple() && !written {
                r
            } else {
                // The receiver is evaluated before the arguments.
                let rc = if by_ref {
                    format!("{}*", self.g.c_ty(rt.peeled()))
                } else if is_view(rt.peeled_refs()) {
                    self.g.c_ty(rt.peeled_refs())
                } else {
                    self.g.c_ty(&rt)
                };
                let name = self.fresh("recv");
                self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(r) });
                Expr::raw(name)
            };
            vals.push(r);
        }
        // A base's method called on a derived struct takes the base's pointer (spec §7.3).
        if let (Some(rid), Some(b)) = (recv, &callee_body) {
            if self_behind_pointer(b) && !vals.is_empty() {
                let want = b.params.first().map(|p| b.local(*p).ty.peeled_refs().clone());
                let have = self.ty(rid).peeled().clone();
                if let Some(want @ Ty::Named { .. }) = want {
                    if matches!(have, Ty::Named { .. })
                        && self.g.mangle(&want) != self.g.mangle(&have)
                        && self.g.trait_object(&want).is_none()
                    {
                        let r = vals.pop().unwrap();
                        let c = format!("{}*", self.g.c_ty(&want));
                        vals.push(Expr::Cast(c, Box::new(r)));
                    }
                }
            }
        }
        let outer = self.call_defaults.replace(CallDefaults {
            callee: callee_body.clone().map(|b| (b, fname.clone())),
            from_trait: trait_defaults.clone(),
        });
        let given = self.args_before(args, defaults_call);
        self.call_defaults = outer;
        // Each argument as its parameter's type wants it.
        let param_tys: Vec<Ty> = match &callee_body {
            Some(b) => {
                let ctor_self = matches!(b.owner, BodyOwner::Ctor { .. })
                    && b.params.first().is_some_and(|p| b.local(*p).name == "self");
                let skip = usize::from(recv.is_some()) + usize::from(ctor_self);
                b.params.iter().skip(skip).map(|p| b.local(*p).ty.clone()).collect()
            }
            None => Vec::new(),
        };
        let given_tys = self.flat_tys(args);
        let given_ids: Vec<_> = self.flat_items(args).iter().map(item_expr).collect();
        let given_n = given.len();
        for (i, v) in given.into_iter().enumerate() {
            let v = match (param_tys.get(i), given_tys.get(i)) {
                (Some(pt), Some(at)) => {
                    self.coerce_arg(given_ids.get(i).copied().flatten(), v, at, pt)
                }
                _ => v,
            };
            vals.push(v);
        }
        // Arguments left out take the callee's defaults, written here (spec §7.2).
        if let Some(b) = &callee_body {
            let first = usize::from(recv.is_some()) + usize::from(takes_self_ctor(b));
            let wanted = b.params.len().saturating_sub(first);
            let mut defaults = Vec::new();
            for i in given_n..wanted {
                let own = b.param_defaults.get(i).copied().flatten();
                let v = match (own, &trait_defaults) {
                    (Some(d), _) => self.default_arg(b, d, &format!("{fname}__default{i}")),
                    (None, Some((tb, tname))) => {
                        match tb.param_defaults.get(i).copied().flatten() {
                            Some(d) => self.default_arg(tb, d, &format!("{tname}__default{i}")),
                            None => self.unsupported("a call missing an argument"),
                        }
                    }
                    (None, None) => self.unsupported("a call missing an argument"),
                };
                let ty = param_tys.get(i).cloned().unwrap_or(Ty::Error);
                defaults.push((v, ty));
            }
            vals.extend(self.defaults_in_order(defaults));
        }
        // A variadic C function of `printf`'s kind takes its text after a `"%s"` format, so
        // a `%` in the text is printed rather than read (spec §15.2, T-0008).
        if let C::Fn { sym, .. } = callee {
            // An imported parameter's own C spelling, where Dazzle's pointer is another C
            // type: `char *` for a `^mut i8` (spec §15.2).
            if let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) {
                // A slice the recipe's `spans` made of a pointer and its length is passed
                // as the two again: its `ptr` where the pointer was, and its `len`, cast to
                // the length's type, where C wants that (spec §15.1, T-0378).
                let mut lengths = Vec::new();
                for (i, (v, p)) in vals.iter_mut().zip(&sig.params).enumerate() {
                    if let Some((at, len_ty)) = &p.span_len {
                        // An array given for it is made a slice first, as for any slice.
                        let value = match given_tys.get(i) {
                            Some(given) => self.coerce(v.clone(), given, &p.ty),
                            None => v.clone(),
                        };
                        let (ptr, len) = self.span_parts(e, value, &p.ty, len_ty);
                        lengths.push((*at, len));
                        *v = ptr;
                    }
                    if let Some(c) = &p.c_cast {
                        if !c.contains("::") {
                            *v = Expr::Cast(c.clone(), Box::new(v.clone()));
                        }
                    }
                }
                lengths.sort_by_key(|(at, _)| *at);
                for (at, len) in lengths {
                    vals.insert(at.min(vals.len()), len);
                }
            }
            if self.g.table.printf_fns.contains(sym) && !vals.is_empty() {
                vals.insert(vals.len() - 1, Expr::raw("\"%s\""));
            }
        }
        if want_arg_tys {
            self.call_arg_tys = callee_body.as_ref().map(|b| self.param_c_tys(b));
        }
        // A function that takes a result placement is passed where this call's value goes,
        // after every argument it writes (spec §14.6, T-0117 stage 2).
        if callee_body.as_ref().is_some_and(|b| self.g.takes_result(&b.owner)) {
            let p = self.call_placement(e);
            vals.push(p);
        }
        // Under an `or`, a body in its out form is called so, writing its value and its error
        // where the `or` said: a `bool`, not the result struct; a large value is written where
        // the `let` declares it ([`out_kind`]).
        let kind = self.g.out_form(&fname);
        if let Some(req) = out_req.filter(|r| kind == Some(r.kind())) {
            for slot in req.value.into_iter().chain(req.error) {
                let p = match slot {
                    OutSlot::Ptr(p) => p,
                    OutSlot::Decl(ty, name) => {
                        self.push(Stmt::Decl { ty, name: name.clone(), init: None });
                        Expr::raw(name).addr()
                    }
                };
                vals.push(p);
            }
            self.out_used = true;
            return Expr::call(format!("{fname}{OUT_SUFFIX}"), vals);
        }
        let call = self.static_text(callee, Expr::call(fname, vals));
        // `xs[i]` on a container is its `index`, which lends `&T`; the checker types the
        // call as the `T` it reads (spec §7.7).
        let lends = callee_body
            .as_ref()
            .is_some_and(|b| matches!(b.ret, Ty::Ref { .. }) && !lends_view(&b.ret));
        if lends
            && !matches!(ty, Ty::Ref { .. })
            && self.g.trait_object(&callee_body.as_ref().unwrap().ret).is_none()
        {
            return call.deref();
        }
        call
    }

    /// The pointer and the length C takes for `slice`, a slice the recipe's `spans` made of the
    /// two (spec §15.1): the length in C's type for it, or a panic where it does not fit.
    fn span_parts(&mut self, call: ExprId, slice: Expr, ty: &Ty, len_ty: &Ty) -> (Expr, Expr) {
        let slice = if slice.is_simple() { slice } else { self.temp_of(ty, slice) };
        let mut len = slice.clone().field("len");
        let bits = self.g.ws.target.pointer_bits();
        // No slice in memory is longer than half of it.
        let whole = dz_check::ty::IntTy::Isize.range(bits).1;
        if let Ty::Int(i) = len_ty {
            let max = i.range(bits).1;
            if max < whole {
                let at = self.location(self.body.expr(call).span).addr();
                len = Expr::call("dz_span_len", vec![len, Expr::raw(format!("{max}u")), at]);
            }
        }
        (slice.field("ptr"), Expr::Cast(self.g.c_ty(len_ty), Box::new(len)))
    }

    /// A header's function the recipe's `static_text` names returns C's `char *`, and
    /// Dazzle's `const &str` is it measured, once, here (spec §15.1, T-0421). No header's
    /// function returns a `dz_str` of its own, so its result typed `const &str` is one.
    fn static_text(&mut self, callee: &hir::Callee, call: Expr) -> Expr {
        let hir::Callee::Fn { sym, .. } = callee else { return call };
        if self.g.ws.module(self.g.res.symbol(*sym).module).foreign.is_none() {
            return call;
        }
        match self.g.table.get(*sym) {
            Some(ItemSig::Fn(sig)) if sig.ret == Ty::ConstStr => {
                Expr::call("dz_cstr_as_str", vec![Expr::cast("const char*", call)])
            }
            // A `char *` result is Dazzle's `^mut i8`, which C spells `int8_t *`, a pointer
            // to another type: cast as a parameter is (spec §15.2).
            Some(ItemSig::Fn(sig)) if sig.ret_cast => {
                let ret = sig.ret.clone();
                Expr::Cast(self.g.c_ty(&ret), Box::new(call))
            }
            _ => call,
        }
    }

    /// A call of what a C++ header declares, through the wrapper `dz` writes over it
    /// (T-0352, `wrap.rs`): the receiver, a class by value and a class result go by pointer,
    /// everything else as C passes it, and the defaults a call leaves out are the wrapper's.
    /// `None` for any other call.
    /// The overload of C++ class `owner`'s member `name` the call `e` reached, and its
    /// wrapper's target. The checker keys overloads `name`, `name#1`, … in the order the
    /// class declares them (spec §15.3), and the wrapper counts them the same way.
    fn wrapped_overload(
        &self,
        e: ExprId,
        owner: SymbolId,
        name: &str,
    ) -> Option<(dz_check::FnSig, Option<crate::wrap::Target>)> {
        self.g.wrapped(owner)?;
        let s = self.g.table.struct_sig(owner)?;
        let key = match (self.body.method_key(e), s.overloads.get(name)) {
            (Some(k), _) => k.to_owned(),
            (None, Some(keys)) if keys.len() == 1 => keys[0].clone(),
            _ => name.to_owned(),
        };
        let sig = s.methods.get(&key)?.clone();
        let nth = key.split_once('#').map_or(0, |(_, n)| n.parse().unwrap_or(0));
        Some((sig, self.g.wrapped_method(owner, Some(name), nth)))
    }

    fn wrapped_call(
        &mut self,
        e: ExprId,
        callee: &hir::Callee,
        args: &[ExprId],
        ty: &Ty,
    ) -> Option<Expr> {
        use crate::wrap::Target;
        use hir::Callee as C;
        let (owner, sig, target, recv) = match callee {
            // `Buffer::make(8)`: a C++ class's `static` member function (spec §15.2).
            C::Assoc { owner, name, .. } => {
                let (sig, target) = self.wrapped_overload(e, *owner, name)?;
                (*owner, sig, target, None)
            }
            // `a + b` on a C++ class: the operator trait's implementation the checker made
            // from its `operator+`, which has no body, only the operator's wrapper (T-0358).
            C::Method { recv, owner, name, .. }
                if self.g.res.symbol(*owner).kind == SymbolKind::Trait =>
            {
                let recv_ty = self.ty(*recv).peeled().clone();
                let class = recv_ty.named()?;
                let (_, i) = self.g.wrapped(class)?;
                let arg = args.first().map(|a| self.ty(*a).clone());
                let (imp, _) =
                    self.g.table.resolve_impl(*owner, &recv_ty, name, arg.as_ref(), Some(ty))?;
                let imp = &self.g.table.impls()[imp];
                let k = imp.foreign?;
                let sig = imp.methods.get(name)?.clone();
                (class, sig, Some(Target::Method(i, k)), Some(*recv))
            }
            C::Fn { sym, .. } => {
                let (_, i) = self.g.wrapped(*sym)?;
                let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) else { return None };
                (*sym, sig.clone(), Some(Target::Fn(i)), None)
            }
            C::Method { recv, owner, name, .. } => {
                let (sig, target) = self.wrapped_overload(e, *owner, name)?;
                (*owner, sig, target, Some(*recv))
            }
            C::Ctor { owner, index } => {
                self.g.wrapped(*owner)?;
                let sig = self.g.table.struct_sig(*owner)?.ctors.get(*index)?.clone();
                (*owner, sig, self.g.wrapped_method(*owner, None, *index), None)
            }
            _ => return None,
        };
        let ctor = matches!(callee, C::Ctor { .. });
        // A slice the recipe's `spans` made is a pointer and a length to C++.
        let spans = sig.params.iter().take(args.len()).filter(|p| p.span_len.is_some()).count();
        let wrapper = target.and_then(|t| self.g.wrapper_of(owner, t, args.len() + spans));
        let Some(fname) = wrapper else {
            let what = format!("a call of {}", self.g.res.symbol(owner).name);
            return Some(self.unsupported(format!(
                "{what}, whose C++ declaration has a type no wrapper passes yet (T-0352)"
            )));
        };
        let mut params: Vec<String> = Vec::new();
        let mut vals: Vec<Expr> = Vec::new();
        // A class result is built where the C says, a temporary of the call's own.
        let made = ctor || self.g.is_class_value(&sig.ret);
        let out = if made {
            let c = self.g.c_ty(ty);
            let name = self.fresh("made");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            params.push("void*".into());
            vals.push(Expr::raw(name.clone()).addr());
            Some(Expr::raw(name))
        } else {
            None
        };
        if let Some(r) = recv {
            let p = match self.ty(r) {
                Ty::Ptr { .. } | Ty::OwnPtr { .. } => self.expr(r),
                _ => self.pointer_to(r),
            };
            let p = if p.is_simple() && !self.receiver_written(r, false, args) {
                p
            } else {
                let rt = self.ty(r).peeled().clone();
                let c = format!("{}*", self.g.c_ty(&rt));
                let name = self.fresh("recv");
                self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(p) });
                Expr::raw(name)
            };
            params.push("const void*".into());
            vals.push(p);
        }
        let given = self.args_in_order(args);
        let (before, mut lengths) = (vals.len(), Vec::new());
        for ((v, a), p) in given.into_iter().zip(args).zip(&sig.params) {
            let at = self.ty(*a).clone();
            let v = self.coerce_arg(Some(*a), v, &at, &p.ty);
            if let (Some((nth, len_ty)), Ty::Slice { mutable, elem }) = (&p.span_len, &p.ty) {
                let (ptr, len) = self.span_parts(e, v, &p.ty, len_ty);
                let to = Ty::Ptr { mutable: *mutable, inner: elem.clone() };
                params.push(self.g.c_ty(&to));
                vals.push(ptr);
                lengths.push((*nth, self.g.c_ty(len_ty), len));
            } else if self.g.is_class_value(&p.ty) {
                // Its bytes, which the wrapper moves into the call and then destroys.
                let t = self.temp_of(&p.ty, v);
                params.push("void*".into());
                vals.push(t.addr());
            } else {
                params.push(self.g.c_ty(&p.ty));
                vals.push(v);
            }
        }
        lengths.sort_by_key(|(at, ..)| *at);
        for (at, c, len) in lengths {
            let at = (before + at).min(vals.len());
            params.insert(at, c);
            vals.insert(at, len);
        }
        // Where the call is, for the panic an exception reaching the wrapper becomes (D-0149).
        params.push("const void*".into());
        vals.push(self.location(self.body.expr(e).span).addr());
        let ret = if made {
            "void".to_owned()
        } else if sig.ret == Ty::ConstStr {
            // A recipe's `static_text`: the wrapper returns C++'s `const char*`, which
            // `static_text` measures, as a C function's is (T-0746).
            "const char*".to_owned()
        } else {
            self.g.c_ty(&sig.ret)
        };
        self.g.declare_wrapper(&fname, &ret, &params);
        let call = Expr::call(fname, vals);
        Some(match out {
            Some(made) => {
                self.push(Stmt::Expr(call));
                made
            }
            None => call,
        })
    }

    /// In a debug build, a guard per tie the function's clause promises not to kill (spec
    /// §6.7, T-0116): for each `&mut` input whose type ties a pointer field, the field's value
    /// is remembered on entry, and on every way out a different one traps, naming the
    /// function and the tie. With `check_trusted`, the blocks the elements own are remembered
    /// too, unless the clause kills `[*]`. The checks are entries of the outermost scope, so
    /// they run last on every way out, as the C++ output's `TieGuard`s are destroyed.
    pub(super) fn tie_guards(&mut self) {
        let root = self.g.ws.module(self.g.ws.root);
        if root.build.optimize != dz_project::Optimize::Debug {
            return;
        }
        let check_trusted = root.build.check_trusted;
        let body = self.body;
        let (sig, name) = match &body.owner {
            BodyOwner::Method { owner, name } => {
                let Some(sig) = self.g.table.methods_sig(*owner).and_then(|s| s.methods.get(name))
                else {
                    return;
                };
                (sig.clone(), format!("{}::{name}", self.g.res.symbol(*owner).name))
            }
            BodyOwner::Fn(sym) => {
                let Some(ItemSig::Fn(sig)) = self.g.table.get(*sym) else { return };
                (sig.clone(), self.g.res.symbol(*sym).name.clone())
            }
            _ => return,
        };
        if sig.kills_unknown {
            return;
        }
        let mut inputs: Vec<(String, String, SymbolId)> = Vec::new();
        for p in &body.params {
            let local = body.local(*p);
            let (writable, pointee) = match &local.ty {
                Ty::Named { .. } if local.name == "self" => {
                    (sig.takes_self == Some(true), local.ty.clone())
                }
                Ty::Ref { mutable, inner } => (*mutable, (**inner).clone()),
                _ => continue,
            };
            let Ty::Named { sym, .. } = pointee else { continue };
            if writable {
                inputs.push((local.name.clone(), self.names[p.index()].clone(), sym));
            }
        }
        for (param, c, sym) in inputs {
            let table = self.g.table;
            let Some(s) = table.struct_sig(sym) else { continue };
            let arrays: Vec<(String, String)> = s
                .fields
                .iter()
                .filter(|f| matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .filter_map(|f| f.tie.clone().map(|t| (t, field_name(f))))
                .collect();
            for (tie, field) in &arrays {
                let killed = sig.kills.iter().any(|path| {
                    path.root.name == param
                        && match path.steps.first() {
                            None => true,
                            Some(dz_ast::TieStep::Tie(t)) => t.name == *tie,
                            Some(dz_ast::TieStep::Field(f)) => names::field(&f.name) == *field,
                            Some(dz_ast::TieStep::Elements(_)) => false,
                            // One type's part, which may be any of them: not checked here.
                            Some(dz_ast::TieStep::Keyed(..)) => true,
                        }
                });
                if killed {
                    continue;
                }
                let was = self.fresh("tie");
                let at = format!("(const void*){c}->{field}");
                self.push(Stmt::Decl {
                    ty: "const void*".into(),
                    name: was.clone(),
                    init: Some(Expr::raw(at.clone())),
                });
                self.guard(Expr::raw(format!("{at} != {was}")), &name, &format!("{param}@{tie}"));
            }
            // `[*]`: the blocks the elements own, found by walking the tracker's live blocks
            // from the input, must all still be the same allocations when the function ends.
            // The container's own arrays are its pointer ties', so they are left out.
            let elements_killed = sig.kills.iter().any(|path| {
                path.root.name == param
                    && matches!(path.steps.first(), None | Some(dz_ast::TieStep::Elements(_)))
            });
            let arrays: Vec<String> = s
                .fields
                .iter()
                .filter(|f| f.tie.is_some() && matches!(f.ty, Ty::Ptr { .. } | Ty::OwnPtr { .. }))
                .map(field_name)
                .collect();
            if !check_trusted || elements_killed || arrays.is_empty() {
                continue;
            }
            let prelude = self.g.ws.prelude;
            let (Some(snap), Some(kept)) = (
                self.g.res.lookup(prelude, "trusted_elements"),
                self.g.res.lookup(prelude, "trusted_elements_kept"),
            ) else {
                continue;
            };
            let (Some(snap), Some(kept)) = (self.g.fn_name(snap, &[]), self.g.fn_name(kept, &[]))
            else {
                continue;
            };
            let skip = self.fresh("skip");
            let list: Vec<String> = arrays.iter().map(|f| format!("(size_t){c}->{f}")).collect();
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: format!("{skip}[]"),
                init: Some(Expr::raw(format!("{{ {} }}", list.join(", ")))),
            });
            let handle = self.fresh("elems");
            self.push(Stmt::Decl {
                ty: "size_t".into(),
                name: handle.clone(),
                init: Some(Expr::call(
                    snap,
                    vec![
                        Expr::raw(format!("(size_t){c}")),
                        Expr::raw(format!("sizeof *{c}")),
                        Expr::raw(skip),
                        Expr::raw(arrays.len().to_string()),
                    ],
                )),
            });
            let held = Expr::call(kept, vec![Expr::raw(handle)]);
            self.guard(Expr::Unary("!", Box::new(held)), &name, &format!("{param}[*]"));
        }
    }

    /// A trap if `killed`, run on every way out of the function, after what it declared is dropped.
    pub(super) fn guard(&mut self, killed: Expr, function: &str, tie: &str) {
        let trap = Expr::call(
            "dz_tie_killed".to_owned(),
            vec![Expr::raw(format!("\"{function}\"")), Expr::raw(format!("\"{tie}\""))],
        );
        let k = self.defers.len();
        self.defers.push(vec![Stmt::If {
            cond: killed,
            then: vec![Stmt::Expr(trap)],
            els: Vec::new(),
        }]);
        if let Some(sc) = self.scopes.first_mut() {
            sc.drops.insert(0, (Expr::raw("0"), format!("{DEFER}{k}")));
        }
    }

    /// The opening `field = value` statements of the constructor being lowered, as the C++
    /// output picks them (`ctor_opening_inits`): each field's index and the assignment's
    /// target. Those build their fields, whose defaults then never run (T-0263). Only where a
    /// default would run code the program can see; in declaration order; and a value with
    /// effects never runs ahead of a later field's default that has them.
    pub(super) fn ctor_opening(&self, value_ty: &Ty) -> Vec<(usize, ExprId)> {
        let body = self.body;
        let Ty::Named { sym, args } = value_ty else { return Vec::new() };
        let Some(s) = self.g.table.struct_sig(*sym) else { return Vec::new() };
        let tys = self.g.table.field_types(*sym, args, &s.fields);
        let mut picked: Vec<(usize, ExprId, ExprId)> = Vec::new();
        for st in &body.block(body.root).stmts {
            let StmtKind::Assign { target, op: AssignOp::Assign, value, bind: false } =
                body.stmt(*st).kind
            else {
                break;
            };
            let ExprKind::Field { base, index } = body.expr(target).kind else { break };
            if !is_self(body, base)
                || index < s.inherited
                || picked.last().is_some_and(|p| p.0 >= index)
                || !self.liftable(value, true)
            {
                break;
            }
            picked.push((index, target, value));
        }
        let effects = |e: ExprId| matches!(body.expr(e).kind, ExprKind::Call { .. });
        loop {
            let lifted: Vec<usize> = picked.iter().map(|p| p.0).collect();
            let early = picked.iter().position(|&(i, _, v)| {
                effects(v)
                    && (i + 1..tys.len()).any(|j| {
                        !lifted.contains(&j)
                            && self.g.default_is_seen(
                                s.fields[j].declared_in.unwrap_or(*sym),
                                j,
                                &tys[j],
                            )
                    })
            });
            match early {
                Some(p) => picked.truncate(p),
                None => break,
            }
        }
        let Some(last) = picked.iter().rposition(|&(i, _, _)| {
            self.g.default_is_seen(s.fields[i].declared_in.unwrap_or(*sym), i, &tys[i])
        }) else {
            return Vec::new();
        };
        picked.truncate(last + 1);
        picked.into_iter().map(|(i, t, _)| (i, t)).collect()
    }

    /// The first assignment of each field whose type has no default, past the `inherited` ones the
    /// base's constructor builds and what `opening` has: each field's index and the assignment's
    /// target. The constructor must assign those at its top level, and nothing reads one before
    /// (`DZ0590`, spec §6.2), so no value was there for that assignment to drop (T-1484). One
    /// that a branch may have assigned already is left out: a value may be there.
    pub(super) fn ctor_first(
        &self,
        value_ty: &Ty,
        inherited: usize,
        opening: &[(usize, ExprId)],
    ) -> Vec<(usize, ExprId)> {
        let body = self.body;
        let Ty::Named { sym, args } = value_ty else { return Vec::new() };
        let Some(s) = self.g.table.struct_sig(*sym) else { return Vec::new() };
        let tys = self.g.table.field_types(*sym, args, &s.fields);
        let assigned = |stmt: &hir::Stmt| {
            let StmtKind::Assign { target, op: AssignOp::Assign, .. } = stmt.kind else {
                return None;
            };
            let ExprKind::Field { base, index } = body.expr(target).kind else { return None };
            is_self(body, base).then_some((index, target))
        };
        let root = &body.block(body.root).stmts;
        let mut out = Vec::new();
        for (i, ty) in tys.iter().enumerate().skip(inherited) {
            let by = s.fields[i].declared_in.unwrap_or(*sym);
            let module = self.g.res.symbol(by).module;
            let none = |t| self.g.table.missing_default(self.g.res, t, module, Some(by)).is_some();
            if s.fields[i].has_default
                || opening.iter().any(|o| o.0 == i)
                || !self.g.table.needs_drop(ty)
                || !none(ty)
            {
                continue;
            }
            let mut found = root.iter().filter_map(|st| Some((*st, assigned(body.stmt(*st))?)));
            let Some((at, (_, target))) = found.find(|(_, (f, _))| *f == i) else { continue };
            let from = body.stmt(at).span.start;
            let before =
                |st: &hir::Stmt| st.span.start < from && assigned(st).is_some_and(|(f, _)| f == i);
            if !body.stmts.iter().any(before) {
                out.push((i, target));
            }
        }
        out
    }

    /// Whether a constructor's opening assignment may build its field from `e`: a literal,
    /// a parameter, or a call of those.
    fn liftable(&self, e: ExprId, top: bool) -> bool {
        let body = self.body;
        let param = |l: LocalId| body.params.contains(&l) && body.local(l).name != "self";
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_) => true,
            ExprKind::Local(l) => param(*l) && !self.g.table.needs_drop(&body.local(*l).ty),
            ExprKind::Move(inner) => match body.expr(*inner).kind {
                ExprKind::Local(l) if param(l) => {
                    top || !self.g.table.needs_drop(&body.local(l).ty)
                }
                _ => false,
            },
            ExprKind::Call { callee: hir::Callee::Ctor { .. } | hir::Callee::Fn { .. }, args } => {
                args.iter().all(|a| self.liftable(*a, false))
            }
            _ => false,
        }
    }

    /// Leaves `place`, a `ty` (`c` in C) moved from, reset (spec §6.4, D-0116): all zero, or
    /// its type's reset where a default is a constant or it carries a table.
    pub(super) fn reset(&mut self, place: Expr, ty: &Ty, c: &str) {
        let s = match self.g.reset_fn(ty) {
            Some(f) => Expr::call(f, vec![place.addr()]),
            None => Expr::call(
                "memset",
                vec![place.addr(), Expr::raw("0"), Expr::raw(format!("sizeof({c})"))],
            ),
        };
        self.push(Stmt::Expr(s));
    }

    /// The C type of each parameter of `b`, as `function` writes its prototype.
    fn param_c_tys(&mut self, b: &Body) -> Vec<String> {
        let is_ctor = matches!(b.owner, BodyOwner::Ctor { .. });
        let self_behind = self_behind_pointer(b);
        let mut out = Vec::new();
        for (i, &p) in b.params.iter().enumerate() {
            let local = b.local(p);
            if is_ctor && local.name == "self" {
                continue;
            }
            let c = self.g.c_ty(&local.ty);
            if self_behind && i == 0 && !matches!(local.ty, Ty::Ref { .. }) {
                out.push(format!("{c}*"));
            } else {
                out.push(c);
            }
        }
        out
    }

    /// `f`, whose body `b` takes a pack as one tuple, as a function taking the pack's
    /// elements one by one, `flat` being every parameter that function takes (spec §8.7).
    pub(super) fn flat_wrapper(&mut self, f: &str, b: &Body, flat: &[Ty], ret: &Ty) -> Expr {
        let name = format!("{f}__flat");
        if !self.g.helpers.insert(name.clone()) {
            return Expr::raw(name);
        }
        let flat_c: Vec<String> = flat.iter().map(|t| self.g.c_ty(t)).collect();
        let ret_c = self.g.c_ty(ret);
        let params: Vec<String> =
            flat_c.iter().enumerate().map(|(i, c)| format!("{c} p{i}")).collect();
        let pack_at = b.params.iter().position(|p| Some(*p) == b.pack_param).unwrap_or(0);
        let elems = flat.len() + 1 - b.params.len().min(flat.len() + 1);
        let mut passed = Vec::new();
        let mut next = 0;
        for (i, &p) in b.params.iter().enumerate() {
            if i == pack_at {
                let tc = self.g.c_ty(&b.local(p).ty);
                let parts: Vec<String> = (next..next + elems).map(|k| format!("p{k}")).collect();
                let parts = if parts.is_empty() { "0".to_owned() } else { parts.join(", ") };
                passed.push(format!("({tc}){{{parts}}}"));
                next += elems;
            } else {
                passed.push(format!("p{next}"));
                next += 1;
            }
        }
        let mut params = params;
        let passes = self.g.passes_result(ret);
        if passes {
            let a = self.g.allocator_ptr();
            params.push(format!("{} {RESULT_PLACEMENT}", self.g.c_ty(&a)));
        }
        if self.g.named_takes_result(f) {
            passed.push(if passes {
                RESULT_PLACEMENT.to_owned()
            } else {
                self.g.heap_placement_text()
            });
        }
        let params = if params.is_empty() { "void".to_owned() } else { params.join(", ") };
        let call = format!("{f}({})", passed.join(", "));
        let body = if ret_c == "void" { format!("{call};") } else { format!("return {call};") };
        let body = if passes && !self.g.named_takes_result(f) {
            format!("(void){RESULT_PLACEMENT};\n    {body}")
        } else {
            body
        };
        let _ = writeln!(self.g.helper_protos, "static {ret_c} {name}({params});");
        let _ =
            write!(self.g.helper_defs, "static {ret_c} {name}({params}) {{\n    {body}\n}}\n\n");
        Expr::raw(name)
    }
}

/// Whether `e` is a method's or a constructor's `self`, or what it refers to.
fn is_self(body: &Body, e: ExprId) -> bool {
    match body.expr(e).kind {
        ExprKind::Local(l) => body.local(l).name == "self",
        ExprKind::Deref(inner) => {
            matches!(body.expr(inner).kind, ExprKind::Local(l) if body.local(l).name == "self")
        }
        _ => false,
    }
}
