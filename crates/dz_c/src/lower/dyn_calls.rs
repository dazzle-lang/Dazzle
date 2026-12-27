//! Calls through a `virtual` method or a `&Trait`.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// The pointer a polymorphic receiver is read through, when it is one: the receiver
    /// itself when it is a reference or a pointer, or the pointer it dereferences. `None`
    /// for a value, whose type is the one it was made as.
    pub(super) fn object_pointer(&self, recv: ExprId) -> Option<ExprId> {
        let pointer = |t: &Ty| {
            matches!(t, Ty::Ref { inner, .. } | Ty::Ptr { inner, .. } | Ty::OwnPtr { inner, .. }
                if matches!(&**inner, Ty::Named { .. }))
        };
        if pointer(self.ty(recv)) {
            return Some(recv);
        }
        match self.body.expr(recv).kind {
            ExprKind::Deref(inner) if pointer(self.ty(inner)) => Some(inner),
            // A method's `self` is typed as the value, and is a pointer in C.
            ExprKind::Local(l)
                if self.body.local(l).name == "self"
                    && self.body.local(l).kind == dz_hir::LocalKind::Param
                    && self_behind_pointer(self.body)
                    && matches!(self.ty(recv), Ty::Named { .. }) =>
            {
                Some(recv)
            }
            _ => None,
        }
    }

    /// `p.m(args)` for a `virtual` `m` through pointer `p`: the slot of `p`'s table, read
    /// by the table type of the struct `p` points at (spec §7.3).
    pub(super) fn virtual_call(
        &mut self,
        object: ExprId,
        name: &str,
        args: &[ExprId],
        ty: &Ty,
    ) -> Expr {
        let pty = self.ty(object).clone();
        let Ty::Named { sym, args: targs } = pty.peeled_refs().clone() else {
            return self.unsupported("a `virtual` call on a type that is not a struct");
        };
        let Some(decl) =
            self.g.poly_slots(sym).into_iter().find(|(_, k)| k == name).map(|(d, _)| d)
        else {
            return self.unsupported(format!("the slot of `virtual` method `{name}`"));
        };
        let Some((ret, params)) = self.g.poly_slot_types(sym, &targs, decl, name) else {
            return self.unsupported(format!("the signature of `virtual` method `{name}`"));
        };
        if args.len() < params.len() {
            return self.unsupported("a `virtual` call leaving an argument to its default");
        }
        let table = self.g.poly_table_type(sym, &targs);
        let p = if matches!(pty, Ty::Named { .. } | Ty::Ref { .. }) {
            self.pointer_to(object)
        } else {
            self.expr(object)
        };
        let written = self.receiver_written(object, false, args);
        let p = if p.is_simple() && !written { p } else { self.temp_of(&pty, p) };
        let mut vals = vec![p.clone()];
        let given = self.args_in_order(args);
        for ((v, item), want) in given.into_iter().zip(self.flat_items(args)).zip(&params) {
            let at = self.item_ty(&item);
            vals.push(self.coerce_arg(item_expr(&item), v, &at, want));
        }
        if self.g.passes_result(&ret) {
            let p = self.result_arg();
            vals.push(p);
        }
        let slot = Expr::Cast(format!("const {table}*"), Box::new(p.arrow("dz_vt")))
            .arrow(names::field(name));
        let call = Expr::CallPtr(Box::new(slot), vals);
        // A method that lends `&T` read as the `T` it lends, as `call` does.
        let lends = matches!(ret, Ty::Ref { .. }) && !lends_view(&ret);
        if lends && !matches!(ty, Ty::Ref { .. }) && self.g.trait_object(&ret).is_none() {
            return call.deref();
        }
        call
    }

    /// The trait object a receiver is read through: the receiver itself when it is a
    /// handle, or the handle it dereferences.
    pub(super) fn dyn_handle_of(&self, recv: ExprId) -> Option<ExprId> {
        if self.g.trait_object(self.ty(recv)).is_some() {
            return Some(recv);
        }
        // A reference to a trait object, as `for &w in ws` binds one: read through it.
        if let Ty::Ref { inner, .. } = self.ty(recv) {
            if self.g.trait_object(inner).is_some() {
                return Some(recv);
            }
        }
        if let ExprKind::Deref(inner) = self.body.expr(recv).kind {
            if self.g.trait_object(self.ty(inner)).is_some() {
                return Some(inner);
            }
        }
        None
    }

    /// `h.m(args)` through trait object `h`: its table's slot, given the object.
    pub(super) fn dyn_call(
        &mut self,
        recv: ExprId,
        trait_sym: SymbolId,
        name: &str,
        args: &[ExprId],
    ) -> Expr {
        let handle = self.dyn_handle_of(recv).expect("a trait object receiver");
        let hty = self.ty(handle).clone();
        let h = self.expr(handle);
        // The table and the object are read by the call, after the arguments (T-1395).
        let written = self.receiver_written(handle, false, args);
        let h = if h.is_simple() && !written { h } else { self.temp_of(&hty, h) };
        let h = match &hty {
            Ty::Ref { inner, .. } if self.g.trait_object(&hty).is_none() => {
                let inner = (**inner).clone();
                let v = h.deref();
                self.temp_of(&inner, v)
            }
            _ => h,
        };
        // Arguments left out take the trait's defaults (spec §7.6).
        let defaults = self.trait_body(trait_sym, name);
        let slot = self.g.trait_slots(trait_sym).into_iter().find(|(m, _)| m == name);
        let wanted = slot.as_ref().map_or(args.len(), |(_, s)| s.params.len());
        let calls = defaults.as_ref().is_some_and(|(b, _)| {
            let left = b.param_defaults.iter().take(wanted).skip(args.len());
            left.flatten().any(|d| default_calls(b, *d))
        });
        let mut vals = vec![h.clone().field("data")];
        let outer =
            self.call_defaults.replace(CallDefaults { callee: None, from_trait: defaults.clone() });
        let given = self.args_before(args, calls);
        self.call_defaults = outer;
        // Each argument as the slot's parameter wants it, as any other call's (T-1217).
        for (i, (v, item)) in given.into_iter().zip(self.flat_items(args)).enumerate() {
            let at = self.item_ty(&item);
            vals.push(match slot.as_ref().and_then(|(_, s)| s.params.get(i)) {
                Some(p) => self.coerce_arg(item_expr(&item), v, &at, &p.ty),
                None => v,
            });
        }
        let mut left_out = Vec::new();
        if let Some((b, fname)) = defaults {
            for i in args.len()..wanted {
                match b.param_defaults.get(i).copied().flatten() {
                    Some(d) => {
                        let v = self.default_arg(&b, d, &format!("{fname}__default{i}"));
                        let first = b.params.len().saturating_sub(b.param_defaults.len());
                        let ty = b.params.get(first + i).map(|p| b.local(*p).ty.clone());
                        left_out.push((v, ty.unwrap_or(Ty::Error)));
                    }
                    None => {
                        let what = format!("a call of `{name}` through a trait object missing argument {i} (defaults has {} params, wants {wanted})", b.params.len());
                        let v = self.unsupported(what);
                        left_out.push((v, Ty::Error));
                    }
                }
            }
        }
        vals.extend(self.defaults_in_order(left_out));
        if slot.is_some_and(|(_, s)| self.g.passes_result(&s.ret)) {
            let p = self.result_arg();
            vals.push(p);
        }
        let slot = self.g.handle_table(trait_sym, h).arrow(names::field(name));
        Expr::CallPtr(Box::new(slot), vals)
    }
}
