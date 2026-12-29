//! A value built where it is to stay.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn put(&mut self, dest: &Dest, v: Expr, ty: &Ty) {
        match dest {
            Dest::None => {
                if let Some(glue) = self.g.drop_glue(ty) {
                    let t = self.temp_of(ty, v);
                    self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
                } else if !v.is_simple() {
                    self.push(Stmt::Expr(v));
                }
            }
            Dest::Var(n, t) => {
                let v = self.coerce(v, ty, t);
                self.put_in(t, Expr::raw(n.clone()), v)
            }
            Dest::Return => {
                // A constant's or a default's is its value's type, where it is given none.
                let ret =
                    if self.value_body { body_value_ty(self.body) } else { self.body.ret.clone() };
                let v = self.coerce(v, ty, &ret);
                if self.body.fallible {
                    self.return_result(v, false);
                    return;
                }
                if self.out_value {
                    self.return_out_value(v);
                    return;
                }
                let x = self.held_past_drops(v);
                self.drop_on_exit(0, 0);
                self.push(Stmt::Return(Some(x)));
            }
        }
    }

    /// Lowers `e`, whose value goes to `dest`.
    pub(super) fn value_into(&mut self, e: ExprId, dest: Dest) {
        let ty = self.ty(e).clone();
        // `(a or b).clone()`: the copy goes there, made from what the `or` gives, which is
        // dropped as any temporary copied from is (T-0917). A made text's copy is the same
        // text, so a `format!` is still written where it goes.
        let copied = self.body.is_clone(e)
            && self.is_control(e)
            && !matches!(self.body.expr(e).kind, ExprKind::Formatted { .. })
            && self.g.copy_glue(&ty).is_some();
        if copied {
            let v = if matches!(dest, Dest::Return) { self.returned(e) } else { self.expr(e) };
            self.put(&dest, v, &ty);
            return;
        }
        self.made_into(e, dest);
    }

    /// Lowers `e` where it is a call whose function writes a large value where it is told
    /// ([`out_kind`]), and `dest` is where: the value of a block or of an arm, `unsafe { make() }`,
    /// went through a copy of its own (T-1540). Nothing has read a `Dest::Var` yet, no argument of
    /// the call either. Whether it was one.
    fn call_into(&mut self, e: ExprId, dest: &Dest) -> bool {
        let Dest::Var(name, to) = dest else { return false };
        let direct = matches!(self.body.expr(e).kind, ExprKind::Call { .. })
            && !self.body.is_clone(e)
            && self.g.mangle(self.ty(e)) == self.g.mangle(to);
        if !direct {
            return false;
        }
        let place = Expr::raw(OUT_VALUE);
        let place = match *name == place.clone().deref().text() {
            true => place,
            false => Expr::raw(name.clone()).addr(),
        };
        self.out_req = Some(OutReq { value: Some(OutSlot::Ptr(place)), error: None });
        self.out_used = false;
        let v = self.expr(e);
        self.out_req = None;
        if std::mem::take(&mut self.out_used) {
            self.push(Stmt::Expr(v));
        } else {
            let ty = self.ty(e).clone();
            self.put(dest, v, &ty);
        }
        true
    }

    /// `value_into`, of `e` itself where it is copied too.
    pub(super) fn made_into(&mut self, e: ExprId, dest: Dest) {
        let ty = self.ty(e).clone();
        match &self.body.expr(e).kind {
            ExprKind::Block(b) => self.block_into(*b, dest),
            ExprKind::If { cond, then, else_branch } => {
                let (cond, then, else_branch) = (*cond, *then, *else_branch);
                // A condition made of compile-time queries alone, decided for this instance:
                // only the branch it takes is emitted. Both were checked (spec §8.3, T-0630).
                if let Some(taken) = self.folded_cond(cond) {
                    let live = if taken { Some(then) } else { else_branch };
                    if let Some(b) = live {
                        let stmts = self.nested(|l| l.block_into(b, dest.clone()));
                        self.push(Stmt::Block(stmts));
                    }
                    return;
                }
                let c = self.expr(cond);
                let t = self.nested(|l| l.block_into(then, dest.clone()));
                let f = match else_branch {
                    Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                    None => Vec::new(),
                };
                self.push(Stmt::If { cond: c, then: t, els: f });
            }
            ExprKind::IfLet { binding, operand, then, else_branch } => {
                let (binding, operand, then, else_branch) =
                    (*binding, *operand, *then, *else_branch);
                // A handle's guard lives as long as the `if let`: the two get a scope of their
                // own, which drops the guard where the `if let` ends (spec §14.5).
                if matches!(self.body.expr(operand).kind, ExprKind::Guarded { .. })
                    && !self.in_guard_scope
                {
                    let stmts = self.nested(|l| {
                        l.open_scope(None);
                        l.in_guard_scope = true;
                        l.value_into(e, dest.clone());
                        l.in_guard_scope = false;
                        l.end_scope();
                    });
                    self.push(Stmt::Block(stmts));
                    return;
                }
                self.in_guard_scope = false;
                let oty = self.ty(operand).clone();
                let o = self.expr(operand);
                // An optional made here, not a place's, is the `if let`'s own: a binding by
                // value takes what it holds, and drops it where the `if let` ends. Asked of the
                // Dazzle expression too: `if let s = striker` moves `striker` out, into a
                // temporary whose C is a bare name, as a place's is (T-0640).
                let made = !is_lvalue(&o) || !names_place(self.body, operand);
                // A place is held by its address, so a binding by reference refers into it
                // rather than into a copy: `if let &mut kept = STATIC`.
                let o = if o.is_simple() {
                    o
                } else if !made {
                    self.pointer_temp(&oty, o).deref()
                } else {
                    self.temp_of(&oty, o)
                };
                let (test, value) = match &oty {
                    // `if let &x = opt`: the binding points at the value where the optional
                    // holds it.
                    Ty::Optional(inner) => {
                        let bt = self.body.local(binding).ty.clone();
                        let (has, v) = opt_parts(o.clone(), self.g.niche(inner));
                        let points = self.binds_address(&bt, inner);
                        (has, if points { v.addr() } else { v })
                    }
                    // A pointer, or a handle's target: a binding that is not a reference
                    // copies what it points at (`if let v = rc_of_i32`).
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } => {
                        let bt = self.body.local(binding).ty.clone();
                        let copies =
                            !matches!(bt, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. })
                                && self.g.trait_object(&oty).is_none();
                        let v = if copies {
                            o.clone().deref()
                        } else {
                            self.as_reference(o.clone(), &oty, &bt)
                        };
                        (self.non_null(o.clone(), &oty), v)
                    }
                    // Through a reference: the binding is the value's address when it is a
                    // reference itself, the value otherwise.
                    Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                        let Ty::Optional(held) = &**inner else { unreachable!() };
                        let (has, v) = opt_parts(o.clone().deref(), self.g.niche(held));
                        let points = self.binds_address(&self.body.local(binding).ty, held);
                        (has, if points { v.addr() } else { v })
                    }
                    other => {
                        let what = format!("`if let` on {other:?}");
                        self.unsupported(what);
                        return;
                    }
                };
                let bt = self.body.local(binding).ty.clone();
                let bc = self.g.c_ty(&bt);
                let name = self.names[binding.index()].clone();
                let drop = match (&oty, &bt) {
                    // Bound by reference, what the optional holds stays in it, and goes with
                    // it as the statement ends.
                    (Ty::Optional(_), Ty::Ref { .. }) => {
                        if let Some(glue) = self.g.drop_glue(&oty).filter(|_| made) {
                            self.stmt_drops.push((o.clone().addr(), glue));
                        }
                        None
                    }
                    (Ty::Optional(_), _) if made => self.g.drop_glue(&bt),
                    _ => None,
                };
                let t = self.nested(|l| {
                    l.open_scope(None);
                    l.push(Stmt::Decl { ty: bc, name: name.clone(), init: Some(value) });
                    if let Some(glue) = drop {
                        l.drop_local(binding, Expr::raw(name).addr(), glue);
                    }
                    l.block_into(then, dest.clone());
                    l.end_scope();
                });
                let f = match else_branch {
                    Some(b) => self.nested(|l| l.block_into(b, dest.clone())),
                    None => Vec::new(),
                };
                self.push(Stmt::If { cond: test, then: t, els: f });
            }
            ExprKind::Switch { subject, arms, default } => {
                let at = self.body.expr(e).span;
                self.switch(*subject, arms, *default, dest, at)
            }
            ExprKind::Or { operand, clause } => self.or_expr(*operand, clause, &ty, dest),
            ExprKind::Formatted { args, params, body } => {
                let (args, params, body) = (args.clone(), params.clone(), *body);
                self.copy_formatted(&args);
                let vals = self.args_in_order(&args);
                for (p, v) in params.iter().zip(vals) {
                    let pt = self.body.local(*p).ty.clone();
                    let c = self.g.c_ty(&pt);
                    let name = self.names[p.index()].clone();
                    self.push(Stmt::Decl { ty: c, name, init: Some(v) });
                }
                if matches!(ty, Ty::Never) && self.self_contained(body, &params) {
                    self.cold_message(&params, body);
                    return;
                }
                if let (true, Dest::Var(text, _)) = (std::mem::take(&mut self.in_error), &dest) {
                    if self.self_contained(body, &params) && !self.text_placed_here(body) {
                        self.cold_text(&params, body, text.clone());
                        return;
                    }
                }
                self.block_into(body, dest);
            }
            _ => {
                if self.call_into(e, &dest) {
                    return;
                }
                let v = match (&dest, &ty) {
                    (_, Ty::Never) => self.expr_or_none(e),
                    (Dest::Return, _) => self.returned(e),
                    _ => self.expr(e),
                };
                if matches!(ty, Ty::Never | Ty::Void) {
                    if !v.is_simple() {
                        self.push(Stmt::Expr(v));
                    }
                    if matches!(dest, Dest::Return) && matches!(ty, Ty::Void) {
                        // Where a value is promised, this is past a `return` that gave it.
                        let gives = matches!(self.body.ret, Ty::Void) || self.value_body;
                        if gives || self.ctor_ret.is_some() {
                            self.finish_return();
                        } else {
                            self.push(Stmt::Expr(Expr::unreachable()));
                        }
                    }
                    return;
                }
                self.put(&dest, v, &ty);
            }
        }
    }
}
