//! Assignment (spec §10).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// Whether `target` is what a pointer points to, which may be a type deriving from the
    /// pointer's: a base of it copied out is not the value its drop expects.
    fn behind_pointer(&self, target: ExprId) -> bool {
        match self.body.expr(target).kind {
            ExprKind::Deref(_) => true,
            ExprKind::Index { base, .. } => {
                matches!(self.ty(base).peeled_refs(), Ty::Ptr { .. } | Ty::OwnPtr { .. })
            }
            _ => false,
        }
    }

    pub(super) fn is_poly_ty(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named { sym, .. } if self.g.is_poly(*sym))
    }

    /// Says that what an assignment stored is there, for the drop at the end of its block, which
    /// a move out of the place before it had told to leave it.
    fn set_live(&mut self, flags: &Option<Vec<(Vec<usize>, String)>>) {
        for (_, flag) in flags.iter().flatten() {
            self.push(Stmt::Assign {
                place: Expr::raw(flag.clone()),
                op: "=",
                value: Expr::raw("true"),
            });
        }
    }

    fn out_all(&mut self, stmts: impl IntoIterator<Item = Stmt>) {
        for s in stmts {
            self.push(s);
        }
    }

    pub(super) fn assign(&mut self, target: ExprId, op: AssignOp, value: ExprId, bind: bool) {
        let target_ty = self.ty(target).clone();
        // Assigning to a `&mut T` writes what it refers to, unless a view struct's constructor
        // is binding its reference field (spec §5.2, §6.7).
        // Where what it refers to is itself a reference, `v[0] = &b` on a `List<&i32>`, it is
        // that reference that is written (T-0916).
        let given_ref = matches!(self.ty(value), Ty::Ref { .. });
        let holds_ref = matches!(&target_ty, Ty::Ref { mutable: true, inner }
            if matches!(**inner, Ty::Ref { .. }));
        // Where it is an optional, a slice or a text, and what is given is a `&` of another type, that
        // converts to it: `s = &x` to a `&mut (&i32)?`, `s = &array` to a `&mut &[]i32` (T-1405).
        let converts = matches!((&target_ty, self.ty(value)),
            (Ty::Ref { mutable: true, inner }, Ty::Ref { inner: given, .. })
                if matches!(**inner, Ty::Optional(_) | Ty::Slice { .. } | Ty::ConstSlice(_) | Ty::Str | Ty::ConstStr)
                    && inner != given);
        let holds_ref = holds_ref || converts;
        let through = matches!(target_ty, Ty::Ref { .. }) && (!given_ref || holds_ref) && !bind;
        let ty = match &target_ty {
            Ty::Ref { inner, .. } if through && given_ref => (**inner).clone(),
            _ if through => target_ty.peeled_refs().clone(),
            _ => target_ty,
        };
        let v = if self.is_control(value) {
            let c = self.g.c_ty(self.ty(value));
            let name = self.fresh("t");
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
            let vt = self.ty(value).clone();
            self.value_into(value, Dest::Var(name.clone(), vt));
            Expr::raw(name)
        } else {
            self.expr(value)
        };
        // The value is evaluated before the place it goes to, for `+=` as for `=`.
        let v = if !v.is_simple() {
            let vt = self.ty(value).clone();
            self.settled(Some(value), &vt, v)
        } else {
            v
        };
        let vt = self.ty(value).clone();
        // `best = hit` into a `Hit?`: the payload is written where it goes and the flag set,
        // as the C++ output's `Opt::set` does (T-0222), rather than built as an optional of
        // its own and copied in whole, which GCC moved through the stack twice.
        let in_place = op == AssignOp::Assign
            && matches!(&ty, Ty::Optional(inner) if **inner == vt && !self.g.niche(inner))
            && !self.ctor_init_targets.contains(&target);
        let v = if op == AssignOp::Assign && !in_place { self.coerce(v, &vt, &ty) } else { v };
        if storage::without_address(self.g.table, self.body, target).is_some() {
            let place = self.without_address(target, op != AssignOp::Assign);
            let value = match (binary_of(op), self.c_spelled(target)) {
                (Some(bop), _) => {
                    let at = self.body.expr(target).span;
                    self.arith(bop, &ty, place.clone(), v, at)
                }
                (None, Some(c)) => Expr::cast(c, v),
                (None, None) => v,
            };
            self.push(Stmt::Assign { place, op: "=", value });
            return;
        }
        let place = self.place(target);
        let place = if through && !lends_view(self.ty(target)) { place.deref() } else { place };
        let flags = if through { None } else { self.flags_under(target) };
        match op {
            AssignOp::Assign => {
                // The new value is stored before the old one is dropped (spec §6.6, D-0179), so
                // a `drop` that reaches this place finds the new one there. Where the old
                // value's drop runs only `std`'s code nothing can look, and it is dropped where
                // it is, which costs no copy. A constructor's opening assignment builds the
                // field: nothing was there.
                let building = self.ctor_init_targets.contains(&target);
                // What a reference or a pointer says is a base may be a derived struct: its
                // base's fields are written, and only what they held is dropped (T-0807). Taken
                // out first, since a drop leaves zeros over the whole of what it drops, the
                // bytes the derived struct keeps a field in too.
                let behind = through || self.behind_pointer(target);
                let store = if behind { self.g.base_store_fn(&ty) } else { None };
                let seen = !building && (store.is_some() || !self.g.drop_is_std_only(&ty));
                let sliced = store.is_some() && self.is_poly_ty(&ty);
                if in_place {
                    let p = if place.is_simple() {
                        place
                    } else {
                        self.pointer_temp(&ty, place).deref()
                    };
                    let glue = self.g.drop_glue(&ty);
                    let old = glue.as_ref().map(|_| match seen {
                        true => self.temp_of(&ty, p.clone()),
                        false => p.clone(),
                    });
                    let mut drops = match (glue.zip(old), &flags) {
                        // What a move took is not dropped again (spec §6.5, T-0618).
                        (Some((_, old)), Some(parts)) => self.drop_parts(old, &ty, parts),
                        (Some((glue, old)), None) => {
                            vec![Stmt::Expr(Expr::call(glue, vec![old.addr()]))]
                        }
                        (None, _) => Vec::new(),
                    };
                    if !seen {
                        self.out_all(drops.drain(..));
                    }
                    self.put_in(&vt, p.clone().field("value"), v);
                    self.push(Stmt::Assign {
                        place: p.field("has"),
                        op: "=",
                        value: Expr::raw("true"),
                    });
                    self.out_all(drops);
                    // There again after a move out of it, so dropped at the end (T-1223).
                    self.set_live(&flags);
                } else if let Some(glue) = match sliced {
                    true => self.g.exact_drop_glue(&ty),
                    false => self.g.drop_glue(&ty),
                }
                .filter(|_| !building)
                {
                    let p = if place.is_simple() {
                        place.clone()
                    } else {
                        self.pointer_temp(&ty, place.clone()).deref()
                    };
                    let old = match seen {
                        true if sliced => {
                            let taken = Expr::call(self.g.move_out_fn(&ty), vec![p.clone().addr()]);
                            self.temp_of(&ty, taken)
                        }
                        true => self.temp_of(&ty, p.clone()),
                        false => p.clone(),
                    };
                    let mut drops = match &flags {
                        // What a move took is not dropped again (spec §6.5, T-0618).
                        Some(parts) => self.drop_parts(old, &ty, parts),
                        None => vec![Stmt::Expr(Expr::call(glue, vec![old.addr()]))],
                    };
                    if !seen {
                        self.out_all(drops.drain(..));
                    }
                    self.stored(store, &ty, p, v);
                    self.out_all(drops);
                    self.set_live(&flags);
                } else {
                    self.stored(store, &ty, place, v);
                }
                self.turn(target);
            }
            _ => {
                let bop = binary_of(op).expect("`=` is above");
                let p =
                    if place.is_simple() { place } else { self.pointer_temp(&ty, place).deref() };
                let at = self.body.expr(target).span;
                let value = self.arith(bop, &ty, p.clone(), v, at);
                self.push(Stmt::Assign { place: p, op: "=", value });
            }
        }
    }

    pub(super) fn pointer_temp(&mut self, ty: &Ty, place: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("p");
        self.push(Stmt::Decl { ty: format!("{c}*"), name: name.clone(), init: Some(place.addr()) });
        Expr::raw(name)
    }
}

/// The operator of `+=` and its like; `None` for `=`.
fn binary_of(op: AssignOp) -> Option<BinaryOp> {
    Some(match op {
        AssignOp::Add => BinaryOp::Add,
        AssignOp::Sub => BinaryOp::Sub,
        AssignOp::Mul => BinaryOp::Mul,
        AssignOp::Div => BinaryOp::Div,
        AssignOp::Rem => BinaryOp::Rem,
        AssignOp::BitAnd => BinaryOp::BitAnd,
        AssignOp::BitOr => BinaryOp::BitOr,
        AssignOp::BitXor => BinaryOp::BitXor,
        AssignOp::Shl => BinaryOp::Shl,
        AssignOp::Shr => BinaryOp::Shr,
        AssignOp::Assign => return None,
    })
}
