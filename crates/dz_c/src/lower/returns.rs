//! `return`, and what a call hands back (spec §9).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn return_value(&mut self, value: Option<ExprId>) {
        match value {
            Some(v) if !matches!(self.ty(v), Ty::Void) => {
                let vty = self.ty(v).clone();
                // `return g() or return` in the out form: `g` writes its value where this
                // body's caller wants it (`or_expr`).
                if self.out_form
                    && matches!(self.body.expr(v).kind, ExprKind::Or { .. })
                    && self.g.mangle(&vty) == self.g.mangle(&self.body.ret)
                {
                    self.value_into(v, Dest::Return);
                    return;
                }
                // `return g()` in the value out form: `g` writes where this body's does.
                if self.out_value
                    && matches!(self.body.expr(v).kind, ExprKind::Call { .. })
                    && !self.body.is_clone(v)
                    && self.g.mangle(&vty) == self.g.mangle(&self.body.ret)
                {
                    let slot = OutSlot::Ptr(Expr::raw(OUT_VALUE));
                    self.out_req = Some(OutReq { value: Some(slot), error: None });
                    self.out_used = false;
                    let x = self.expr(v);
                    self.out_req = None;
                    if std::mem::take(&mut self.out_used) {
                        self.push(Stmt::Expr(x));
                        self.return_out_value(Expr::raw(OUT_VALUE).deref());
                    } else {
                        self.return_out_value(x);
                    }
                    return;
                }
                let x = if self.is_control(v)
                    && self.out_value
                    && self.g.mangle(&vty) == self.g.mangle(&self.body.ret)
                {
                    let place = Expr::raw(OUT_VALUE).deref();
                    self.value_into(v, Dest::Var(place.text(), vty.clone()));
                    place
                } else if self.is_control(v) {
                    let c = self.g.c_ty(&vty);
                    let name = self.fresh("r");
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                    self.value_into(v, Dest::Var(name.clone(), vty.clone()));
                    Expr::raw(name)
                } else {
                    self.returned(v)
                };
                // `return g()`, `g` fallible, in a body that is too: `g`'s failure is this
                // body's, and its value this body's success (spec §9.5). The checker allows it
                // only here.
                if self.body.fallible
                    && matches!(&vty, Ty::Fallible(i) if !matches!(**i, Ty::Never))
                {
                    self.return_passed(v, x, &vty);
                    return;
                }
                let ret = self.body.ret.clone();
                let is_error = matches!(&vty, Ty::Fallible(i) if matches!(**i, Ty::Never));
                let x = if is_error { x } else { self.coerce(x, &vty, &ret) };
                if self.body.fallible {
                    // `return error(…)` is the error.
                    self.return_result(x, is_error);
                    return;
                }
                if self.out_value {
                    self.return_out_value(x);
                    return;
                }
                let x = self.held_past_drops(x);
                self.drop_on_exit(0, 0);
                self.push(Stmt::Return(Some(x)));
            }
            Some(v) => {
                let e = self.expr(v);
                if !e.is_simple() {
                    self.push(Stmt::Expr(e));
                }
                self.finish_return();
            }
            // A bare `return` in a body whose result is optional is `or return` passing a
            // failure up: it returns `none` (spec §9.5). The checker allows no other.
            None if !self.body.fallible
                && self.ctor_ret.is_none()
                && matches!(self.body.ret, Ty::Optional(_)) =>
            {
                let c = self.g.c_ty(&self.body.ret.clone());
                let none = Expr::call(format!("dz_none__{c}"), vec![]);
                if self.out_value {
                    self.return_out_value(none);
                    return;
                }
                self.drop_on_exit(0, 0);
                self.push(Stmt::Return(Some(none)));
            }
            None => self.finish_return(),
        }
    }

    /// The value a `return` hands back, read into a temporary of its own when drops run
    /// before the `return`: what is returned is the value as the `return` found it (spec
    /// §6.4). Even a plain place can change: `return r.n` reads a parameter its drop is about
    /// to destroy, and a `defer` may write to a local named. Only the local the `return`
    /// hands back as it is stays named, since its drop is left out (`returned_local`), and only
    /// where no `defer` runs.
    pub(super) fn held_past_drops(&mut self, x: Expr) -> Expr {
        let has_drops =
            !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
        let kept = self.returned_local.as_ref().is_some_and(|k| *k == x.clone().addr().text())
            && !defers(self.body);
        if !has_drops || kept || is_constant(&x) {
            return x;
        }
        let rc = self.ret_c.clone();
        let name = self.fresh("r");
        self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(x) });
        Expr::raw(name)
    }

    /// Returns what the fallible `call`, lowered to `x` and of type `ty`, gave: its error as this
    /// body's, where this body's caller keeps it, or its value as this body's success.
    fn return_passed(&mut self, call: ExprId, x: Expr, ty: &Ty) {
        let r = self.temp_of(ty, x);
        let Ty::Fallible(given) = ty else { unreachable!("a call that may fail") };
        let void = matches!(**given, Ty::Void);
        let ret = self.body.ret.clone();
        let good = self.nested(|l| {
            if void {
                l.finish_return();
            } else {
                let v = l.coerce(r.clone().field("value"), given, &ret);
                l.return_result(v, false);
            }
        });
        let rehome = self.error_elsewhere(call);
        let bad = self.nested(|l| {
            let error = r.clone().field("error");
            if rehome {
                l.rehome_error(error.clone());
            }
            l.return_result(error, true)
        });
        self.push(Stmt::If { cond: r.field("ok"), then: good, els: bad });
    }

    pub(super) fn finish_return(&mut self) {
        self.drop_on_exit(0, 0);
        if let Some(v) = self.ctor_ret.clone() {
            self.push(Stmt::Return(Some(v)));
        } else if self.body.fallible {
            let ok = self.ok_result();
            self.push(Stmt::Return(Some(ok)));
        } else {
            self.push(Stmt::Return(None));
        }
    }

    /// Returns `x` from a body in its value out form: written through `dz_out` first, so
    /// nothing holds it while the drops run, unless it is that place already (`nrv_local`).
    pub(super) fn return_out_value(&mut self, x: Expr) {
        let place = Expr::raw(OUT_VALUE).deref();
        if x.text() != place.text() {
            let ret = self.body.ret.clone();
            self.put_in(&ret, place, x);
        }
        self.drop_on_exit(0, 0);
        self.push(Stmt::Return(None));
    }

    /// What a `!->` body with no value returns on success.
    pub(super) fn ok_result(&self) -> Expr {
        if self.out_form {
            Expr::raw("true")
        } else {
            Expr::Compound(self.ret_c.clone(), vec![Expr::init(".ok", Expr::raw("true"))])
        }
    }

    /// Returns `x` from a `!->` body, as its value or, with `is_error`, as its error, after
    /// dropping what is in scope: in the out form `x` is written where the caller said first,
    /// so nothing holds it while the drops run.
    pub(super) fn return_result(&mut self, x: Expr, is_error: bool) {
        if self.out_form {
            let p = if is_error { OUT_ERROR } else { OUT_VALUE };
            let place = Expr::raw(p).deref();
            if !is_error && self.nrv.is_some() && x.text() == place.text() {
                // The local returned is `*dz_out` already (`nrv_local`), and leaves with the
                // `return`: its drop is not run.
                self.returned_local = Some(OUT_VALUE.to_owned());
            } else if is_error {
                self.push(Stmt::Assign { place, op: "=", value: x });
            } else {
                let ret = self.body.ret.clone();
                self.put_in(&ret, place, x);
            }
            self.drop_on_exit(0, 0);
            self.push(Stmt::Return(Some(Expr::raw(if is_error { "false" } else { "true" }))));
            return;
        }
        let field = if is_error { "error" } else { "value" };
        let x = Expr::Compound(
            self.ret_c.clone(),
            vec![
                Expr::init(format!(".{field}"), x),
                Expr::init(".ok", Expr::raw(if is_error { "false" } else { "true" })),
            ],
        );
        let has_drops =
            !self.stmt_drops.is_empty() || self.scopes.iter().any(|s| !s.drops.is_empty());
        let x = if has_drops {
            let rc = self.ret_c.clone();
            let name = self.fresh("r");
            self.push(Stmt::Decl { ty: rc, name: name.clone(), init: Some(x) });
            Expr::raw(name)
        } else {
            x
        };
        self.drop_on_exit(0, 0);
        self.push(Stmt::Return(Some(x)));
    }

    /// A call through a `view fn` (spec §7.8): a closure's function takes the captures'
    /// address first, a plain function converted to one takes only its parameters, and a
    /// null `env` says which. `vals` are the C arguments, the result's placement included.
    pub(super) fn call_view_fn(
        &mut self,
        fv: Expr,
        params: &[Ty],
        ret: &Ty,
        vals: Vec<Expr>,
    ) -> Expr {
        let fv = if fv.is_simple() {
            fv
        } else {
            let ty = Ty::Fn {
                params: params.to_vec(),
                ret: std::sync::Arc::new(ret.clone()),
                kills: dz_hir::ty::FnKills::Unknown,
                main_thread: dz_hir::ty::MainThread(false),
                is_unsafe: dz_hir::ty::Unsafe(false),
                view: true,
            };
            self.temp_of(&ty, fv)
        };
        let r = self.g.c_ty(ret);
        let mut list: Vec<String> = params.iter().map(|p| self.g.c_ty(p)).collect();
        if self.g.passes_result(ret) {
            let a = self.g.allocator_ptr();
            list.push(self.g.c_ty(&a));
        }
        let plain = if list.is_empty() { "void".to_owned() } else { list.join(", ") };
        let with_env = std::iter::once("void*".to_owned()).chain(list).collect::<Vec<_>>();
        let code = fv.clone().field("code");
        let env = fv.field("env");
        let mut env_args = vec![env.clone()];
        env_args.extend(vals.iter().cloned());
        let closure = Expr::CallPtr(
            Box::new(Expr::cast(format!("{r} (*)({})", with_env.join(", ")), code.clone())),
            env_args,
        );
        let function = Expr::CallPtr(Box::new(Expr::cast(format!("{r} (*)({plain})"), code)), vals);
        Expr::Cond(Box::new(env), Box::new(closure), Box::new(function))
    }
}
