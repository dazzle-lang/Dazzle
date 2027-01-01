//! `or` after what may fail, and the messages of a failure (spec §9.4).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// A message built only to fail with, as a cold function of its own that never returns,
    /// given its arguments by pointer: the C++ output's lambda. Inline, it made a small
    /// function too large to inline at its calls, `HashMap::checked_full` (T-0341).
    pub(super) fn cold_message(&mut self, params: &[LocalId], body: BlockId) {
        let fname = format!("{}__fail{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut decls = Vec::new();
        let mut addrs = Vec::new();
        let saved_names = self.names.clone();
        for (i, p) in params.iter().enumerate() {
            let c = self.g.c_ty(&self.body.local(*p).ty.clone());
            decls.push(format!("{c}* dz_c{i}"));
            addrs.push(match self.names[p.index()].strip_prefix(DEREF) {
                Some(ptr) => Expr::raw(ptr.to_owned()),
                None => Expr::raw(self.names[p.index()].clone()).addr(),
            });
            self.names[p.index()] = format!("{DEREF}dz_c{i}");
        }
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = std::mem::replace(&mut self.stmt_mark, 0);
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.block_into(body, Dest::None);
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;
        let params = if decls.is_empty() { "void".to_owned() } else { decls.join(", ") };
        let mut def = format!("static DZ_COLD DZ_NORETURN void {fname}({params}) {{\n");
        print_block(&stmts, 1, &mut def);
        def.push_str("}\n\n");
        self.lift_text(&def);
        self.push(Stmt::Expr(Expr::call(fname, addrs)));
    }

    /// Whether the `String` a `format!` body makes, its first `let`, is placed in memory
    /// this body frees, which a function lifted out of it could not name.
    pub(super) fn text_placed_here(&self, body: BlockId) -> bool {
        self.body.block(body).stmts.iter().any(|s| match self.body.stmt(*s).kind {
            StmtKind::Let { init: Some(init), .. } => self.placed_here(init),
            _ => false,
        })
    }

    /// An error's message as a cold function of its own, `text` written through a pointer:
    /// the failing path of a function that may fail, `expect` in a parser, otherwise held a
    /// 600-byte `Formatter` and its calls, which made it too large to inline where it is
    /// called; `json` ran 3% more instructions (T-0617). As [`Self::cold_message`], with
    /// this body's result placement passed on, where the text is built.
    pub(super) fn cold_text(&mut self, params: &[LocalId], body: BlockId, text: String) {
        let string = self.g.res.lookup(self.g.res.prelude, "String");
        let Some(string) = string.map(|s| Ty::Named { sym: s, args: Vec::new() }) else { return };
        let fname = format!("{}__message{}", self.fn_c_name, self.lifted_count);
        self.lifted_count += 1;
        let mut decls = Vec::new();
        let mut addrs = Vec::new();
        let saved_names = self.names.clone();
        for (i, p) in params.iter().enumerate() {
            let c = self.g.c_ty(&self.body.local(*p).ty.clone());
            decls.push(format!("{c}* dz_c{i}"));
            addrs.push(match self.names[p.index()].strip_prefix(DEREF) {
                Some(ptr) => Expr::raw(ptr.to_owned()),
                None => Expr::raw(self.names[p.index()].clone()).addr(),
            });
            self.names[p.index()] = format!("{DEREF}dz_c{i}");
        }
        // Where the text is built: the heap, with regions off.
        let alloc = self.g.allocator_ptr();
        decls.push(format!("{} {RESULT_PLACEMENT}", self.g.c_ty(&alloc)));
        addrs.push(if self.g.takes_result(&self.body.owner) {
            Expr::raw(RESULT_PLACEMENT)
        } else {
            self.heap_placement()
        });
        decls.push(format!("{}* dz_text", self.g.c_ty(&string)));
        addrs.push(Expr::raw(text).addr());
        let saved_scopes = std::mem::take(&mut self.scopes);
        let saved_drops = std::mem::take(&mut self.stmt_drops);
        let saved_mark = std::mem::replace(&mut self.stmt_mark, 0);
        let saved_depth = (self.stmt_out_depth, self.stmt_scope_depth);
        let saved_switches = std::mem::replace(&mut self.c_switches, 0);
        let saved_trace = std::mem::replace(&mut self.trace, false);
        let stmts = self.nested(|l| {
            l.stmt_out_depth = l.out.len();
            l.stmt_scope_depth = 0;
            l.block_into(body, Dest::Var("(*dz_text)".to_owned(), string.clone()));
        });
        self.names = saved_names;
        self.scopes = saved_scopes;
        self.stmt_drops = saved_drops;
        self.stmt_mark = saved_mark;
        (self.stmt_out_depth, self.stmt_scope_depth) = saved_depth;
        self.c_switches = saved_switches;
        self.trace = saved_trace;
        let params = decls.join(", ");
        let mut def =
            format!("static DZ_COLD void {fname}({params}) {{\n    (void){RESULT_PLACEMENT};\n");
        print_block(&stmts, 1, &mut def);
        def.push_str("}\n\n");
        self.lift_text(&def);
        self.push(Stmt::Expr(Expr::call(fname, addrs)));
    }

    pub(super) fn or_expr(&mut self, operand: ExprId, clause: &hir::OrClause, ty: &Ty, dest: Dest) {
        let oty = self.ty(operand).clone();
        // `x or ignore` has no value of its own, but `x` has one, which nothing takes: it is
        // dropped (spec §9.3, T-0951).
        let ignored = match (clause, oty.peeled_refs()) {
            (hir::OrClause::Ignore, Ty::Optional(inner) | Ty::Fallible(inner))
                if !matches!(oty, Ty::Ref { .. }) =>
            {
                Some((**inner).clone())
            }
            _ => None,
        };
        let (ty, dest) = match &ignored {
            Some(inner) => (inner, Dest::None),
            None => (ty, dest),
        };
        // A call in its out form is asked to write where the value and the error go; whether
        // it is one is only known once it is lowered, so the slots it would need are only
        // made by the call if it is.
        let plan = match &oty {
            Ty::Fallible(inner)
                if matches!(self.body.expr(operand).kind, ExprKind::Call { .. }) =>
            {
                let (plan, req) = self.out_plan(inner, clause, ty, &dest);
                self.out_req = Some(req);
                self.out_used = false;
                Some(plan)
            }
            _ => None,
        };
        let o = self.expr(operand);
        self.out_req = None;
        if let (Some(plan), true) = (plan, std::mem::take(&mut self.out_used)) {
            let good = self.nested(|l| match &plan.value {
                // Where it goes already: a `let`'s local, or this body's caller's place,
                // which only its `return` is left of.
                OutValue::InPlace => {
                    if matches!(dest, Dest::Return) {
                        l.drop_on_exit(0, 0);
                        l.push(Stmt::Return(Some(Expr::raw("true"))));
                    }
                }
                OutValue::Temp(n) => {
                    if !matches!(ty, Ty::Void) {
                        l.put(&dest, Expr::raw(n.clone()), ty);
                    }
                }
                OutValue::None => {}
            });
            let error = plan.error.clone();
            let at = self.body.expr(operand).span;
            // The error owns its message (T-0617): a clause that neither keeps it nor passes
            // it on drops it first, unless the region the call was placed in frees it whole.
            let freed = self.region_frees_error(operand);
            let rehome = self.error_elsewhere(operand);
            let bad = self.nested(|l| {
                l.error_freed = freed;
                l.error_rehome = rehome;
                if let OutError::Local(name) = &error {
                    if !freed && l.drops_error(clause) {
                        let ty = l.g.error_ty();
                        if let Some(glue) = l.g.drop_glue(&ty) {
                            let place = Expr::raw(name.clone()).addr();
                            l.push(Stmt::Expr(Expr::call(glue, vec![place])));
                        }
                    }
                }
                l.or_failure(clause, at, &dest, Some(error), true)
            });
            self.push(Stmt::If { cond: o, then: good, els: bad });
            return;
        }
        let o = if o.is_simple() { o } else { self.temp_of(&oty, o) };
        let (ok, value, error) = match &oty {
            Ty::Optional(inner) => {
                let (has, value) = opt_parts(o.clone(), self.g.niche(inner));
                (has, value, None)
            }
            // A `&T?` is read through: the checker allows it only for a copyable optional,
            // so the value is copied out (18.35).
            Ty::Ref { inner, .. } if matches!(**inner, Ty::Optional(_)) => {
                let Ty::Optional(held) = &**inner else { unreachable!() };
                let (has, value) = opt_parts(o.clone().deref(), self.g.niche(held));
                (has, value, None)
            }
            Ty::Fallible(_) => {
                (o.clone().field("ok"), o.clone().field("value"), Some(o.clone().field("error")))
            }
            // `^cstr or …`: the same pointer, once it is not null (spec §15.2).
            Ty::Ptr { .. } | Ty::OwnPtr { .. } | Ty::RawCStr => {
                let value = self.as_reference(o.clone(), &oty, ty);
                (self.non_null(o.clone(), &oty), value, None)
            }
            other => {
                let what = format!("`or` on {other:?}");
                self.unsupported(what);
                return;
            }
        };
        // `a or b` with both a `T?` is one too, and what `a` held is wrapped again.
        let held = match (oty.peeled_refs(), ty) {
            (Ty::Optional(held), Ty::Optional(whole)) if held == whole => &**held,
            _ => ty,
        };
        let good = self.nested(|l| {
            if !matches!(ty, Ty::Void) {
                l.put(&dest, value, held);
            }
        });
        let at = self.body.expr(operand).span;
        let rehome = self.error_elsewhere(operand);
        // As above: a call through a function value gives its error with its result, and that one
        // owns its message as well (T-0951).
        let freed = names_place(self.body, operand) || self.region_frees_error(operand);
        let bad = self.nested(|l| {
            l.error_freed = freed;
            l.error_rehome = rehome;
            if let Some(place) = error.clone().filter(|_| !freed && l.drops_error(clause)) {
                let ty = l.g.error_ty();
                if let Some(glue) = l.g.drop_glue(&ty) {
                    l.push(Stmt::Expr(Expr::call(glue, vec![place.addr()])));
                }
            }
            l.or_failure(clause, at, &dest, error.map(OutError::Field), false)
        });
        self.push(Stmt::If { cond: ok, then: good, els: bad });
    }

    /// `let x = f() or <leave>`, where `f` returns `x`'s type as an optional with nothing in
    /// it to drop, and the clause leaves (`return`, `break`, `continue`, a panic): `x` is
    /// the optional's value where the call's result is, named in place, as the C++ output's
    /// `let` was (T-0222). Copied out, it was read in wide loads across the stores the call
    /// had made: `raytrace`'s `let hit = self.closest(ray, 1000) or return …`. The call
    /// still goes through its by-value wrapper, when it has an out form: called straight
    /// into the temporary, gcc's `raytrace` ran 1.5% faster again but clang's 2% slower. The
    /// name `x` is to be known by, or `None`, having lowered nothing.
    pub(super) fn or_in_place(&mut self, e: ExprId, lt: &Ty) -> Option<String> {
        let ExprKind::Or { operand, clause } = &self.body.expr(e).kind else { return None };
        let (operand, clause) = (*operand, clause.clone());
        let oty = self.ty(operand).clone();
        let Ty::Optional(inner) = &oty else { return None };
        let leaves = match &clause {
            hir::OrClause::Value(v) => {
                matches!(self.ty(*v), Ty::Never)
                    || matches!(
                        self.body.expr(*v).kind,
                        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)
                    )
            }
            _ => false,
        };
        // A number is copied out in a register; named in place it only moved gcc's `frame`
        // about, 1% slower.
        let aggregate = matches!(**inner, Ty::Named { .. } | Ty::Tuple(_) | Ty::Array { .. });
        if !leaves
            || !aggregate
            || self.g.mangle(inner) != self.g.mangle(lt)
            || self.g.drop_glue(&oty).is_some()
        {
            return None;
        }
        if !matches!(self.body.expr(operand).kind, ExprKind::Call { .. }) {
            return None;
        }
        let o = self.expr(operand);
        let o = if is_lvalue(&o) && o.is_simple() { o } else { self.temp_of(&oty, o) };
        let at = self.body.expr(operand).span;
        let bad = self.nested(|l| l.or_failure(&clause, at, &Dest::None, None, false));
        self.push(Stmt::If { cond: o.clone().field("has"), then: Vec::new(), els: bad });
        Some(o.field("value").text())
    }

    /// Whether `call` was placed in memory this body frees, or may: a region or a shared one
    /// it opens, or a container's home or arena. The heap and the result placement outlive
    /// it.
    fn placed_here(&self, call: ExprId) -> bool {
        use dz_flow::placement::Placed;
        match self.placed(call).map(|(_, p)| p) {
            Some(Placed::Region(b)) => self.regions.contains(&b),
            Some(Placed::Shared(b)) => self.shared.contains(&b),
            Some(Placed::Home(..) | Placed::Arena { .. } | Placed::Turn(_)) => true,
            _ => false,
        }
    }

    /// Whether a region this body opens frees the error of a failed `call`, which needs no drop
    /// then. Not where a function value is called: it may be a closure, which builds on the heap
    /// whatever placement it is passed (T-1094).
    fn region_frees_error(&self, call: ExprId) -> bool {
        !self.calls_a_value(call)
            && (self.placement.as_deref())
                .and_then(|p| p.region_for(call))
                .is_some_and(|(_, b)| self.regions.contains(&b))
    }

    fn calls_a_value(&self, call: ExprId) -> bool {
        matches!(&self.body.expr(call).kind, ExprKind::Call { callee: hir::Callee::Value(_), .. })
    }

    /// Whether the error of a failed `call`, handed on by `or return`, is somewhere other than
    /// where this body's caller keeps it: anywhere but this body's own result placement. In
    /// memory this body frees ([`Self::placed_here`], T-0617), and on the heap too, where a
    /// call placed nowhere made it: the caller keeps errors where it placed this body's call,
    /// a region it frees whole, which never frees the heap's (T-0638). With regions off,
    /// everything is on the heap, the caller's errors too, and so it is for a body that takes
    /// no result placement, a closure's: its caller keeps what it returns on the heap. A
    /// function value's may be on the heap wherever it was placed (T-1094).
    pub(super) fn error_elsewhere(&self, call: ExprId) -> bool {
        use dz_flow::placement::Placed;
        match self.placed(call).map(|(_, p)| p) {
            Some(Placed::Result) => self.calls_a_value(call),
            Some(_) => self.placed_here(call),
            None => self.g.placements.is_some() && self.g.takes_result(&self.body.owner),
        }
    }

    /// The error at `place`, its message copied into this body's result placement, where
    /// the caller keeps the error `or return` hands it, and the one in memory this body frees
    /// dropped (spec §9.2, T-0617).
    pub(super) fn rehome_error(&mut self, place: Expr) {
        let Some(sym) = self.g.res.lookup(self.g.res.prelude, "passed_message") else { return };
        let Some(copy) = self.g.fn_name(sym, &[]) else { return };
        let string = self.g.res.lookup(self.g.res.prelude, "String");
        let Some(string) = string.map(|s| Ty::Named { sym: s, args: Vec::new() }) else { return };
        let message = place.field("message");
        // Where the caller keeps it: the placement it passed, or the heap for a body that
        // takes none.
        let to = if self.g.takes_result(&self.body.owner) {
            Expr::raw(RESULT_PLACEMENT)
        } else {
            self.heap_placement()
        };
        let copied = Expr::call(copy, vec![message.clone().addr(), to]);
        let t = self.fresh("t");
        let c = self.g.c_ty(&string);
        let mut stmts = vec![Stmt::Decl { ty: c, name: t.clone(), init: Some(copied) }];
        if let Some(glue) = self.g.drop_glue(&string) {
            stmts.push(Stmt::Expr(Expr::call(glue, vec![message.clone().addr()])));
        }
        stmts.push(Stmt::Assign { place: message, op: "=", value: Expr::raw(t) });
        self.push(Stmt::Block(stmts));
    }

    /// Where a call in its out form under `or` writes (`or_expr`), and what it is asked. The
    /// value goes straight to a `let`'s local, or to this body's own caller's place when the
    /// `or` is what it returns, where no conversion is wanted, and to a temporary otherwise.
    /// The error goes straight to this body's own caller under `or return`, to the clause's
    /// binding under `or { e -> … }`, and to a temporary otherwise.
    fn out_plan(
        &mut self,
        inner: &Ty,
        clause: &hir::OrClause,
        ty: &Ty,
        dest: &Dest,
    ) -> (OutPlan, OutReq) {
        let m = self.g.mangle(inner);
        let same = m == self.g.mangle(ty);
        let (value, value_slot) = if matches!(inner, Ty::Void) {
            (OutValue::None, None)
        } else {
            match dest {
                Dest::Var(n, t) if same && self.g.mangle(t) == m => {
                    (OutValue::InPlace, Some(OutSlot::Ptr(Expr::raw(n.clone()).addr())))
                }
                Dest::Return if same && self.out_form && self.g.mangle(&self.body.ret) == m => {
                    (OutValue::InPlace, Some(OutSlot::Ptr(Expr::raw(OUT_VALUE))))
                }
                _ => {
                    let n = self.fresh("v");
                    let c = self.g.c_ty(inner);
                    (OutValue::Temp(n.clone()), Some(OutSlot::Decl(c, n)))
                }
            }
        };
        let propagates = self.out_form
            && matches!(clause, hir::OrClause::Value(v)
                if matches!(self.body.expr(*v).kind, ExprKind::Return(None)));
        let (error, error_slot) = if propagates {
            (OutError::Passed, OutSlot::Ptr(Expr::raw(OUT_ERROR)))
        } else {
            let n = match clause {
                hir::OrClause::Block { binding: Some(b), .. } => self.names[b.index()].clone(),
                _ => self.fresh("e"),
            };
            (OutError::Local(n.clone()), OutSlot::Decl(self.g.error_c(), n))
        };
        (OutPlan { value, error }, OutReq { value: value_slot, error: Some(error_slot) })
    }

    /// What an `or`'s clause does when its operand failed, `error` being the operand's error
    /// when it has one. With `out`, the operand was a call in its out form, and the error is
    /// where `out_plan` put it.
    /// `at` is the operand's span, which `or unreachable` names when it panics.
    /// Whether `clause`, run on a failed `!->` call, leaves the error to be dropped where it
    /// starts: it neither binds it, `{ e -> … }`, nor passes it on, `or return`, nor panics.
    fn drops_error(&self, clause: &hir::OrClause) -> bool {
        match clause {
            hir::OrClause::Block { binding, .. } => binding.is_none(),
            hir::OrClause::Value(v) => {
                !(self.body.fallible && matches!(self.body.expr(*v).kind, ExprKind::Return(None)))
            }
            hir::OrClause::Ignore => true,
            hir::OrClause::Unreachable => false,
        }
    }

    fn or_failure(
        &mut self,
        clause: &hir::OrClause,
        at: dz_span::Span,
        dest: &Dest,
        error: Option<OutError>,
        out: bool,
    ) {
        match clause {
            hir::OrClause::Value(v) => {
                let v = *v;
                if matches!(self.ty(v), Ty::Never)
                    || matches!(
                        self.body.expr(v).kind,
                        ExprKind::Return(_) | ExprKind::Break(_) | ExprKind::Continue(_)
                    )
                {
                    // `or return` on a `!->` call passes its error on (spec §9.4).
                    if let (ExprKind::Return(None), Some(err)) = (&self.body.expr(v).kind, &error) {
                        if self.body.fallible {
                            if std::mem::take(&mut self.error_rehome) {
                                let place = match err {
                                    OutError::Passed => Expr::raw(OUT_ERROR).deref(),
                                    OutError::Local(e) => Expr::raw(e.clone()),
                                    OutError::Field(e) => e.clone(),
                                };
                                self.rehome_error(place);
                            }
                            match err {
                                OutError::Passed => {
                                    self.drop_on_exit(0, 0);
                                    self.push(Stmt::Return(Some(Expr::raw("false"))));
                                }
                                OutError::Local(e) => {
                                    self.return_result(Expr::raw(e.clone()), true)
                                }
                                OutError::Field(e) => self.return_result(e.clone(), true),
                            }
                            return;
                        }
                    }
                    self.value_into(v, Dest::None);
                } else {
                    self.value_into(v, dest.clone());
                }
            }
            hir::OrClause::Block { binding, body } => {
                // In the out form the call wrote the error into the binding itself.
                if let (Some(b), Some(OutError::Field(err)), false) = (binding, &error, out) {
                    let name = self.names[b.index()].clone();
                    let ty = self.g.error_c();
                    self.push(Stmt::Decl { ty, name, init: Some(err.clone()) });
                }
                // The error owns its message, and the binding owns the error: dropped as the
                // clause ends, unless it was moved (T-0617).
                let Some(b) = binding else {
                    self.block_into(*body, dest.clone());
                    return;
                };
                let (b, body) = (*b, *body);
                // Placed in a region and never written, it is freed with the region.
                let freed =
                    std::mem::take(&mut self.error_freed) && !writes_local(self.g, self.body, b);
                let stmts = self.nested(|l| {
                    l.open_scope(None);
                    let ty = l.body.local(b).ty.clone();
                    if let (false, Some(glue)) = (freed, l.g.drop_glue(&ty)) {
                        let place = Expr::raw(l.names[b.index()].clone()).addr();
                        l.drop_local(b, place, glue);
                    }
                    l.block_stmts(body, dest.clone());
                    l.end_scope();
                });
                self.push(Stmt::Block(stmts));
            }
            hir::OrClause::Ignore => {}
            // Every build panics with the location. Only inside `unsafe` may an optimised
            // build assume the success path and drop the check: a wrong assumption there is
            // undefined behaviour, which safe code never reaches (spec §9.4, D-0020, D-0094).
            hir::OrClause::Unreachable => {
                let call = if self.unsafe_depth > 0 && self.g.optimized {
                    Expr::call("DZ_UNREACHABLE", vec![])
                } else {
                    // Naming the line of what failed (spec §9.4, T-0575).
                    let loc = self.location(at).addr();
                    Expr::call("dz_panic_unreachable", vec![loc])
                };
                self.push(Stmt::Expr(call));
            }
        }
    }
}
