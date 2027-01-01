//! Statements and `let` (spec §10).

use super::parallel::Threads;
use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    pub(super) fn stmt(&mut self, id: StmtId) {
        self.of_a_statement(|l| l.stmt_inner(id));
        self.parallel_result_taken(id);
    }

    /// Lowers what `f` does as one statement of the innermost block.
    pub(super) fn of_a_statement(&mut self, f: impl FnOnce(&mut Self)) {
        // Where this statement's own work goes, for a value a branch of it makes that lives
        // to the end of the block (`held`).
        let outer = (self.stmt_out_depth, self.stmt_scope_depth);
        self.stmt_out_depth = self.out.len();
        self.stmt_scope_depth = self.scopes.len();
        f(self);
        (self.stmt_out_depth, self.stmt_scope_depth) = outer;
    }

    /// What a `while`'s condition holds to the end of the block around it, the drops of that
    /// block from `held` on, is made again by each pass: the last pass's is dropped before the
    /// condition runs again (spec §6.5, T-0987). First of all, and not where it is made again:
    /// the condition may leave the function before it gets there (T-1396).
    fn last_pass_ends(&mut self, held: usize) {
        let Some(around) = self.scopes.len().checked_sub(2) else { return };
        let mut ends = Vec::new();
        for (place, glue) in self.scopes[around].drops[held..].iter().rev() {
            let Some((flag, _)) = glue.strip_prefix(HELD).and_then(|g| g.split_once(HELD_GLUE))
            else {
                continue;
            };
            let mut drop = self.drop_stmt(place, glue);
            if let Stmt::If { then, .. } = &mut drop {
                then.push(Stmt::Assign {
                    place: Expr::raw(flag),
                    op: "=",
                    value: Expr::raw("false"),
                });
            }
            ends.push(drop);
        }
        self.out.last_mut().expect("the loop's own statements").splice(0..0, ends);
    }

    /// Once the `let` after a `parallel` block has moved a call's result out of the local
    /// the call wrote it into, that local's drop leaves its scope: it would run on the value
    /// the move left, and a program's own `drop` would be seen to run on nothing. An `or`
    /// clause that leaves before this still drops what the later lines made.
    fn parallel_result_taken(&mut self, id: StmtId) {
        if self.parallel_results.is_empty() {
            return;
        }
        let init = match self.body.stmt(id).kind {
            StmtKind::Let { init: Some(e), .. } | StmtKind::LetTuple { init: e, .. } => e,
            _ => return,
        };
        let mut e = init;
        let read = loop {
            match &self.body.expr(e).kind {
                ExprKind::Move(inner) => e = *inner,
                ExprKind::Or { operand, .. } => e = *operand,
                ExprKind::Local(l) => break *l,
                _ => return,
            }
        };
        let Some(at) = self.parallel_results.iter().position(|r| *r == read) else { return };
        self.parallel_results.swap_remove(at);
        let place = Expr::raw(self.names[read.index()].clone()).addr().text();
        for scope in self.scopes.iter_mut().rev() {
            if let Some(i) = scope.drops.iter().position(|(p, _)| p.text() == place) {
                scope.drops.remove(i);
                return;
            }
        }
    }

    fn stmt_inner(&mut self, id: StmtId) {
        let s = self.body.stmt(id);
        if !self.never_runs(s) {
            self.line_of(s.span);
        }
        match &s.kind {
            StmtKind::Let { local, init } => self.let_stmt(*local, *init),
            StmtKind::LetTuple { locals, init } => {
                let ty = self.ty(*init).clone();
                let v = self.expr(*init);
                let t = self.temp_of(&ty, v);
                // `let (a, b) = list[i]` destructures through the reference `index` gives.
                let through = matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. });
                let parts = match ty.peeled_refs() {
                    Ty::Tuple(ts) => ts.clone(),
                    _ => Vec::new(),
                };
                for (i, l) in locals.iter().enumerate() {
                    let Some(l) = l else {
                        // `_` discards its part, which no name holds: it is dropped with the
                        // statement's temporaries (T-0560). Reached through a reference, the
                        // tuple is not this statement's to drop.
                        let glue = parts.get(i).and_then(|p| self.g.drop_glue(p));
                        if let (false, Some(glue)) = (through, glue) {
                            self.stmt_drops.push((t.clone().field(format!("v{i}")).addr(), glue));
                        }
                        continue;
                    };
                    let lt = self.body.local(*l).ty.clone();
                    let c = self.g.c_ty(&lt);
                    let name = self.names[l.index()].clone();
                    let part = if through {
                        t.clone().arrow(format!("v{i}"))
                    } else {
                        t.clone().field(format!("v{i}"))
                    };
                    // A part bound by reference where the tuple holds it by value.
                    let by_ref = matches!(lt, Ty::Ref { .. })
                        && !matches!(parts.get(i), Some(Ty::Ref { .. }))
                        && !lends_view(&lt)
                        && self.g.trait_object(&lt).is_none();
                    let init = if by_ref { part.addr() } else { part };
                    self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(init) });
                    if let Some(glue) = self.g.drop_glue(&lt).filter(|_| !self.skips_drop(*l)) {
                        self.drop_local(*l, Expr::raw(name).addr(), glue);
                    }
                }
            }
            StmtKind::Assign { target, op, value, bind } => {
                self.assign(*target, *op, *value, *bind)
            }
            StmtKind::Expr(e) => self.expr_stmt(*e),
            StmtKind::While { cond, body, label, .. } => {
                let id = label.as_ref().map(|l| l.id);
                let info = self.new_loop(id);
                let cond = *cond;
                let body = *body;
                let stmts = self.nested(|l| {
                    let held = l.scopes.last().map_or(0, |s| s.drops.len());
                    l.open_scope(Some(info));
                    let c = l.expr(cond);
                    l.last_pass_ends(held);
                    // The condition's value is kept before its temporaries are dropped:
                    // `while item.label().len() > n` reads the `String` it then drops, and
                    // `while next(n) != none` a field of the `T?` (T-1037).
                    let c = if l.stmt_drops.len() > l.stmt_mark && !matches!(c, Expr::Raw(_)) {
                        l.temp_of(&Ty::Bool, c)
                    } else {
                        c
                    };
                    l.flush_stmt_drops();
                    l.push(Stmt::If {
                        cond: Expr::Unary("!", Box::new(c)),
                        then: vec![Stmt::Break],
                        els: Vec::new(),
                    });
                    if !crate::effects::expr_effects(l.body, cond)
                        && !crate::effects::block_effects(l.body, body)
                    {
                        l.push(Stmt::Expr(Expr::call("DZ_LOOP_ALIVE", vec![])));
                    }
                    l.block_into(body, Dest::None);
                    let scope = l.scopes.pop().unwrap();
                    l.out_loop_labels = Some(scope.lp.unwrap());
                });
                let info = self.out_loop_labels.take().unwrap();
                self.push(Stmt::Loop {
                    body: stmts,
                    brk: info.brk_used.then_some(info.brk),
                    cont: info.cont_used.then_some(info.cont),
                });
            }
            StmtKind::For { bindings, subject, body, shape, label, parallel, at_most, one_of } => {
                // The loop sits in a scope of its own, which drops the temporaries its subject
                // made once the loop is over (`for x in make_list()`).
                self.open_scope(None);
                let label = label.as_ref().map(|l| l.id);
                if *parallel {
                    let threads = match one_of {
                        Some((part, of)) => Threads::OneOf(*part, *of),
                        None => Threads::AtMost(*at_most),
                    };
                    self.parallel_for(bindings, *subject, *body, *shape, label, threads);
                } else {
                    self.for_loop(bindings, *subject, *body, *shape, label);
                }
                self.end_scope();
            }
            // `defer s` runs `s` where the scope ends, however it ends, in reverse order with
            // the scope's drops (spec §10.5): lowered once, emitted at every exit.
            StmtKind::Defer(inner) => {
                let inner = *inner;
                let stmts = self.nested(|l| {
                    l.open_scope(None);
                    l.stmt(inner);
                    l.end_scope();
                });
                let k = self.defers.len();
                self.defers.push(stmts);
                self.scopes.last_mut().unwrap().drops.push((Expr::raw("0"), format!("{DEFER}{k}")));
            }
            StmtKind::Parallel { calls, results, at_most } => {
                let (calls, results, at_most) = (calls.clone(), results.clone(), *at_most);
                self.parallel(&calls, &results, at_most);
            }
            StmtKind::Item(_) | StmtKind::Error => {}
        }
        self.flush_stmt_drops();
    }

    /// A place in the program as the profiler's C holds it, not yet given its number.
    pub(super) fn profile_site(&self, label: &str, line: u32) -> String {
        format!(
            "{{\"{}\", \"{}\", {line}, 0}}",
            crate::c_string_text(label),
            crate::c_string_text(&self.file_name),
        )
    }

    pub(super) fn new_loop(&mut self, id: Option<u32>) -> LoopInfo {
        let n = self.fresh("loop");
        LoopInfo {
            id,
            brk: format!("{n}_break"),
            cont: format!("{n}_continue"),
            brk_used: false,
            cont_used: false,
            temps: self.stmt_mark,
            switches: self.c_switches,
        }
    }

    fn let_stmt(&mut self, local: Option<LocalId>, init: Option<ExprId>) {
        let Some(l) = local else {
            if let Some(e) = init {
                self.expr_stmt(e);
            }
            return;
        };
        let lt = self.body.local(l).ty.clone();
        let c = self.g.c_ty(&lt);
        let name = self.names[l.index()].clone();
        // The local this body returns is its caller's place, written, not declared.
        let nrv = self.nrv == Some(l);
        let out_place = Expr::raw(OUT_VALUE).deref();
        match init {
            Some(e) => {
                let et = self.ty(e).clone();
                if matches!(et, Ty::Never) {
                    self.expr(e);
                    return;
                }
                if !nrv {
                    if let Some(place) = self.or_in_place(e, &lt) {
                        // Nothing to drop: `or_in_place` takes no type that has.
                        self.names[l.index()] = place;
                        return;
                    }
                }
                if self.is_control(e) {
                    let target = if nrv {
                        out_place.text()
                    } else {
                        self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                        name.clone()
                    };
                    self.value_into(e, Dest::Var(target, lt.clone()));
                } else {
                    // A call in the value out form builds the value where it goes: in the
                    // local, or in this body's caller's place. A copy is made from the call's.
                    let direct = matches!(self.body.expr(e).kind, ExprKind::Call { .. })
                        && !self.body.is_clone(e)
                        && self.g.mangle(&et) == self.g.mangle(&lt);
                    if direct {
                        let slot = if nrv {
                            OutSlot::Ptr(Expr::raw(OUT_VALUE))
                        } else {
                            OutSlot::Decl(c.clone(), name.clone())
                        };
                        self.out_req = Some(OutReq { value: Some(slot), error: None });
                        self.out_used = false;
                    }
                    let v = self.expr(e);
                    self.out_req = None;
                    if std::mem::take(&mut self.out_used) {
                        self.push(Stmt::Expr(v));
                    } else {
                        let v = self.coerce(v, &et, &lt);
                        self.bind_local(nrv, c, &name, v);
                    }
                }
            }
            // `let x: T` runs the constructor with no arguments, when `T` has one
            // (spec §7.2).
            None => {
                // Built on the heap: nothing places a value made at its defaults.
                let v = self.g.default_built(&lt, None);
                self.bind_local(nrv, c, &name, v);
            }
        }
        // Never dropped here: it leaves with every `return` (`nrv_local`). A `!->` body's
        // drops it where it fails, as `*dz_out`, and keeps it where it succeeds.
        if nrv && !self.out_form {
            return;
        }
        let place = if nrv { Expr::raw(OUT_VALUE) } else { Expr::raw(name).addr() };
        if let Some(glue) = self.g.drop_glue(&lt).filter(|_| !self.skips_drop(l)) {
            self.drop_local(l, place, glue);
        }
    }

    /// Declares local `name`, of C type `c`, as `v`; or, for the local this body returns
    /// (`nrv_local`), writes `v` in its caller's place. A large struct's default is built
    /// where it goes, by its in-place form (`Gen::in_place_defaults`).
    pub(super) fn bind_local(&mut self, nrv: bool, c: String, name: &str, v: Expr) {
        if let Expr::Call(f, a) = &v {
            if a.is_empty() && self.g.in_place_defaults.contains(f) {
                let p = if nrv {
                    Expr::raw(OUT_VALUE)
                } else {
                    self.push(Stmt::Decl { ty: c, name: name.to_owned(), init: None });
                    Expr::raw(name.to_owned()).addr()
                };
                self.push(Stmt::Expr(Expr::call(format!("{f}{OUT_SUFFIX}"), vec![p])));
                return;
            }
        }
        if nrv {
            let place = Expr::raw(OUT_VALUE).deref();
            let s = self.g.put(&c, place, v);
            self.push(s);
        } else {
            self.push(Stmt::Decl { ty: c, name: name.to_owned(), init: Some(v) });
        }
    }

    /// Is `e` control flow, which writes its value into a destination rather than being one?
    pub(super) fn is_control(&self, e: ExprId) -> bool {
        self.is_flow(e) && !matches!(self.ty(e), Ty::Never)
    }

    /// Is `e` control flow, whether or not a value ever comes of it?
    fn is_flow(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            ExprKind::Block(_)
                | ExprKind::If { .. }
                | ExprKind::IfLet { .. }
                | ExprKind::Switch { .. }
                | ExprKind::Or { .. }
                | ExprKind::Formatted { .. }
        )
    }

    fn expr_stmt(&mut self, e: ExprId) {
        if self.is_flow(e) {
            self.value_into(e, Dest::None);
            return;
        }
        let ty = self.ty(e).clone();
        let v = self.expr_or_none(e);
        if matches!(ty, Ty::Never) || self.ends_in_jump() {
            if !matches!(v, Expr::Raw(ref s) if s == "0") {
                self.push(Stmt::Expr(v));
            }
            return;
        }
        match self.g.drop_glue(&ty) {
            // A value nobody keeps is dropped at once.
            Some(glue) => {
                let t = self.temp_of(&ty, v);
                self.push(Stmt::Expr(Expr::call(glue, vec![t.addr()])));
            }
            None => {
                if !v.is_simple() {
                    let v = if matches!(ty, Ty::Void) { v } else { Expr::cast("void", v) };
                    self.push(Stmt::Expr(v));
                }
            }
        }
    }
}
