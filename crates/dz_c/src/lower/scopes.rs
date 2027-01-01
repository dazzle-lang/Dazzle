//! Blocks and what leaving one drops (spec §6.3, §6.4).

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// The statements of block `id` in a scope of their own, its value going to `dest`.
    pub(super) fn block_into(&mut self, id: BlockId, dest: Dest) {
        let stmts = self.nested(|l| {
            l.open_scope(None);
            l.block_stmts(id, dest);
            l.end_scope();
        });
        self.push(Stmt::Block(stmts));
    }

    /// Ends the innermost scope, dropping what it holds unless its end is unreachable.
    pub(super) fn end_scope(&mut self) {
        let scope = self.scopes.pop().expect("a scope to end");
        let diverged = self.ends_in_jump();
        if !diverged {
            for (place, glue) in scope.drops.iter().rev() {
                let s = self.drop_stmt(place, glue);
                self.push(s);
            }
        }
    }

    /// What dropping one entry of a scope runs: its drop function on its place, or, for a
    /// `defer`, the deferred statement (spec §10.5).
    pub(super) fn drop_stmt(&self, place: &Expr, glue: &str) -> Stmt {
        if let Some(k) = glue.strip_prefix(DEFER) {
            return Stmt::Block(self.defers[k.parse::<usize>().unwrap_or(0)].clone());
        }
        if let Some(k) = glue.strip_prefix(PARTS) {
            return Stmt::Block(self.part_drops[k.parse::<usize>().unwrap_or(0)].clone());
        }
        if let Some((flag, glue)) = glue.strip_prefix(HELD).and_then(|g| g.split_once(HELD_GLUE)) {
            return Stmt::If {
                cond: Expr::raw(flag),
                then: vec![Stmt::Expr(Expr::call(glue.to_owned(), vec![place.clone()]))],
                els: Vec::new(),
            };
        }
        Stmt::Expr(Expr::call(glue.to_owned(), vec![place.clone()]))
    }

    /// Opens a scope inside the ones there are.
    pub(super) fn open_scope(&mut self, lp: Option<LoopInfo>) {
        self.scopes.push(Scope {
            drops: Vec::new(),
            temps: self.stmt_drops.len(),
            at: self.out.len(),
            lp,
        });
    }

    /// Before a jump out of the statements being lowered, a `return`, a `break` or a
    /// `continue`: drops every scope from `depth` in and the temporaries from `from` up,
    /// without ending them. The last made goes first, as it does where the end is reached: a
    /// scope's locals before the temporaries of the statement around it, `if let &x = make()
    /// { let v = view(x); return }`, whose `v` may read what `x` is in as it is dropped
    /// (T-1091). Temporaries below the current branch's mark stay listed, since the path that
    /// does not jump still drops them where their statement ends.
    pub(super) fn drop_on_exit(&mut self, depth: usize, from: usize) {
        let kept = self.returned_local.take();
        let mut calls = Vec::new();
        let mut end = self.stmt_drops.len();
        let from = from.min(end);
        for scope in self.scopes[depth..].iter().rev() {
            // What a statement of this scope has made so far, later than all its locals.
            let at = scope.temps.clamp(from, end);
            calls.extend(self.stmt_drops[at..end].iter().rev().map(|(p, g)| self.drop_stmt(p, g)));
            end = at;
            for (place, glue) in scope.drops.iter().rev() {
                if kept.as_ref().is_some_and(|k| *k == place.text()) {
                    continue;
                }
                calls.push(self.drop_stmt(place, glue));
            }
        }
        calls.extend(self.stmt_drops[from..end].iter().rev().map(|(p, g)| self.drop_stmt(p, g)));
        for c in calls {
            self.push(c);
        }
        self.stmt_drops.truncate(self.stmt_mark.max(from).min(self.stmt_drops.len()));
    }

    /// The statements of block `id` in the current scope; a final expression's value goes
    /// to `dest`.
    pub(super) fn block_stmts(&mut self, id: BlockId, dest: Dest) {
        let marked = u32::from(self.body.unsafe_blocks.contains(&id));
        self.unsafe_depth += marked;
        self.block_stmts_in(id, dest);
        self.unsafe_depth -= marked;
    }

    fn block_stmts_in(&mut self, id: BlockId, dest: Dest) {
        if self.regions.contains(&id) {
            self.open_region(id);
        }
        if self.shared.contains(&id) {
            self.open_shared(id);
        }
        let in_turn: Vec<LocalId> =
            self.turns.iter().filter(|(b, _)| *b == id).map(|(_, l)| *l).collect();
        for l in in_turn {
            self.open_turn(l);
        }
        let block = self.body.block(id);
        let n = block.stmts.len();
        for (i, &s) in block.stmts.iter().enumerate() {
            let last = i + 1 == n;
            // A `void` function's last expression that has a value, `COUNT.add(1)`, is a
            // statement whose value is dropped, not the body's value: in a `!-> void` body's
            // out form there is no `dz_out` to write it to (T-0637).
            // A constant's or a default's body is its value, whatever `ret` says: its C returns
            // it.
            let discarded = matches!(dest, Dest::Return)
                && matches!(self.body.ret, Ty::Void)
                && !self.value_body
                && matches!(&self.body.stmt(s).kind, StmtKind::Expr(e)
                    if !matches!(self.ty(*e), Ty::Void | Ty::Never));
            if last && !matches!(dest, Dest::None) && !discarded {
                if let StmtKind::Expr(e) = &self.body.stmt(s).kind {
                    if !matches!(self.ty(*e), Ty::Never) {
                        let void = matches!(self.ty(*e), Ty::Void);
                        self.line_of(self.body.stmt(s).span);
                        if matches!(dest, Dest::Return) {
                            // A statement of this block, whose `&make()` ends with it, not with
                            // a block around it (T-1090). A block that is a value lends what
                            // its last expression makes to the statement around.
                            self.of_a_statement(|l| l.value_into(*e, Dest::Return));
                        } else {
                            self.value_into(*e, dest.clone());
                        }
                        self.flush_stmt_drops();
                        // A `void` body's last expression that does not return itself, as
                        // `f() or return` does not when `f` succeeds: the body ends here.
                        if void && matches!(dest, Dest::Return) && !self.ends_in_jump() {
                            self.end_of_body(Some(s));
                        }
                        // An enum's `switch` whose every arm returns: C sees a path past it,
                        // which only a value no variant names takes (an enum from C's).
                        let open_switch = self.out.last().and_then(|o| o.last()).is_some_and(|s| {
                            matches!(s, Stmt::Switch { default: None, closed: false, .. })
                        });
                        if !void && matches!(dest, Dest::Return) && open_switch {
                            self.push(Stmt::Expr(Expr::unreachable()));
                        }
                        return;
                    }
                }
            }
            self.stmt(s);
        }
        if matches!(dest, Dest::Return) && !self.ends_in_jump() {
            self.end_of_body(block.stmts.last().copied());
        }
    }

    /// The end of the body, reached after `last`, which lowered to no jump: a `!-> void` body
    /// succeeds there. Any other's is not reached, since the checker proved that every path
    /// returns (spec §6.8), and neither is one past a `loop` no `break` leaves or a panic: C
    /// cannot see it and is told, or it warns of a value not returned, and of a `return` in a
    /// function that never does (T-1093).
    fn end_of_body(&mut self, last: Option<StmtId>) {
        let ends = !last.is_some_and(|s| never_ends(self.body, s));
        if matches!(self.body.ret, Ty::Void) && ends {
            // Drops the temporaries of the statement this block is a branch of too: where the
            // function goes on, they end after the branches, and here it does not (T-1090).
            self.finish_return();
        } else {
            self.push(Stmt::Expr(Expr::unreachable()));
        }
    }

    pub(super) fn ends_in_jump(&self) -> bool {
        self.out.last().and_then(|o| o.last()).is_some_and(|s| {
            matches!(
                s,
                Stmt::Return(_) | Stmt::Break | Stmt::Continue | Stmt::Goto(_) | Stmt::Unreached
            )
        })
    }

    /// Whether what is lowered now is past an expression that never gives a value, whose
    /// statement was cut short there (T-1496).
    pub(super) fn unreached(&self) -> bool {
        self.out.iter().any(|o| matches!(o.last(), Some(Stmt::Unreached)))
    }

    /// Drops the temporaries the statement just lowered made.
    pub(super) fn flush_stmt_drops(&mut self) {
        let drops = self.stmt_drops.split_off(self.stmt_mark.min(self.stmt_drops.len()));
        if self.ends_in_jump() {
            return;
        }
        for (place, glue) in drops.into_iter().rev() {
            self.push(Stmt::Expr(Expr::call(glue, vec![place])));
        }
    }

    /// Whether `l`'s drop is left to its region's release (T-0118): everything it owns is
    /// in the region, which frees it all at once. In a generic body that is decided for the
    /// instance, whose types are concrete (T-0147).
    pub(super) fn skips_drop(&self, l: LocalId) -> bool {
        let Some(p) = &self.placement else { return false };
        p.skips_drop(l)
            || (p.skips_drop_per_instance(l)
                && dz_flow::release::instance_skips_drop(
                    self.g.hir,
                    self.g.table,
                    self.g.res,
                    self.body,
                    l,
                ))
    }

    /// The locals a move takes on some path (`moves`), each part with its flag: every `move`
    /// of a local, or of a field of one, whose type has a `drop` of the program's in it.
    pub(super) fn find_moves(&mut self) {
        let body = self.body;
        let mut found: Vec<(LocalId, Vec<usize>)> = Vec::new();
        for (i, x) in body.exprs.iter().enumerate() {
            // A tuple's parts, which a spread passes one by one (spec §8.7, T-0952).
            if let ExprKind::Spread { .. } = x.kind {
                let spread = ExprId(i as u32);
                let Some((l, path)) = moved_path(body, self.spread_place(spread)) else { continue };
                for (index, ty) in self.spread_parts(spread).iter().enumerate() {
                    if ty.has_params()
                        || self.g.drop_glue(ty).is_none()
                        || self.g.drop_is_std_only(ty)
                    {
                        continue;
                    }
                    let mut path = path.clone();
                    path.push(index);
                    if !found.contains(&(l, path.clone())) {
                        found.push((l, path));
                    }
                }
                continue;
            }
            let ExprKind::Move(inner) = x.kind else { continue };
            let ty = body.ty(inner);
            // A pack's elements are still parameters here, each lowered on its own.
            if ty.has_params() || self.g.drop_glue(ty).is_none() || self.g.drop_is_std_only(ty) {
                continue;
            }
            if let Some(m) = moved_path(body, inner) {
                if !found.contains(&m) {
                    found.push(m);
                }
            }
        }
        // Counted apart from `fresh`'s temporaries, so a body's other names are as they were.
        let mut n = 0;
        for (l, path) in found {
            let flag = loop {
                n += 1;
                let name = format!("live_{n}");
                if !self.local_set.contains(&name) {
                    break name;
                }
            };
            // Taken, so no temporary is ever given the same name.
            self.local_set.insert(flag.clone());
            self.moves.entry(l).or_default().push((path, flag));
        }
    }

    /// Puts the drop of local `l`, whose address is `place`, in the innermost scope. Where a
    /// move takes it, or a part of it, on some path, each such part has a flag, declared
    /// here as set and cleared by the move, and the drop runs on what is still there
    /// (spec §6.5, T-0618).
    pub(super) fn drop_local(&mut self, l: LocalId, place: Expr, glue: String) {
        let entry = match self.moves.get(&l).cloned() {
            Some(parts) => {
                for (_, flag) in &parts {
                    self.push(Stmt::Decl {
                        ty: "bool".into(),
                        name: flag.clone(),
                        init: Some(Expr::raw("true")),
                    });
                    // Read by the drop, which a path that ends in a panic never reaches.
                    self.push(Stmt::Expr(Expr::raw(format!("(void){flag}"))));
                }
                self.live_on.insert(l);
                let ty = self.body.local(l).ty.clone();
                let stmts = self.drop_parts(place.clone().deref(), &ty, &parts);
                self.part_drops.push(stmts);
                format!("{PARTS}{}", self.part_drops.len() - 1)
            }
            None => glue,
        };
        self.scopes.last_mut().unwrap().drops.push((place, entry));
    }

    /// The drop of `place`, a `ty` from which a move may have taken the parts `paths`, each
    /// with the flag that says it is still there: what is there is dropped, in the order the
    /// type's drop would (`Gen::drop_order`), and what was moved is not.
    pub(super) fn drop_parts(
        &mut self,
        place: Expr,
        ty: &Ty,
        paths: &[(Vec<usize>, String)],
    ) -> Vec<Stmt> {
        let Some(glue) = self.g.drop_glue(ty) else { return Vec::new() };
        let whole = |place: Expr| vec![Stmt::Expr(Expr::call(glue.clone(), vec![place.addr()]))];
        let (here, deeper): (Vec<_>, Vec<_>) =
            paths.iter().cloned().partition(|(p, _)| p.is_empty());
        let mut out = if deeper.is_empty() {
            whole(place)
        } else {
            match self.g.drop_order(ty) {
                Some(order) => {
                    let mut out = Vec::new();
                    for (i, name, part) in order {
                        let sub: Vec<(Vec<usize>, String)> = deeper
                            .iter()
                            .filter(|(p, _)| p[0] == i)
                            .map(|(p, f)| (p[1..].to_vec(), f.clone()))
                            .collect();
                        out.extend(self.drop_parts(place.clone().field(name), &part, &sub));
                    }
                    out
                }
                // A type whose drop does more than drop its parts has none moved out of it
                // (`DZ0440`).
                None => whole(place),
            }
        };
        for (_, flag) in here {
            out = vec![Stmt::If { cond: Expr::raw(flag), then: out, els: Vec::new() }];
        }
        out
    }

    /// The flags of the parts of `moves` at or under `target`, as paths from it: what a move
    /// may have taken from the place an assignment is about to write.
    pub(super) fn flags_under(&self, target: ExprId) -> Option<Vec<(Vec<usize>, String)>> {
        let (l, at) = moved_path(self.body, target)?;
        if !self.live_on.contains(&l) {
            return None;
        }
        let parts: Vec<(Vec<usize>, String)> = self
            .moves
            .get(&l)?
            .iter()
            .filter(|(p, _)| p.starts_with(&at))
            .map(|(p, f)| (p[at.len()..].to_vec(), f.clone()))
            .collect();
        (!parts.is_empty()).then_some(parts)
    }

    /// Clears the flag of what the move of `inner` takes, if it has one.
    pub(super) fn clear_moved_flag(&mut self, inner: ExprId) {
        let Some((l, at)) = moved_path(self.body, inner) else { return };
        self.clear_flag(l, &at);
    }

    /// [`Self::clear_moved_flag`] of the part of `l` at `at`.
    pub(super) fn clear_flag(&mut self, l: LocalId, at: &[usize]) {
        if !self.live_on.contains(&l) {
            return;
        }
        let flag = self.moves.get(&l).and_then(|m| m.iter().find(|(p, _)| p == at));
        if let Some((_, flag)) = flag.cloned() {
            self.push(Stmt::Assign { place: Expr::raw(flag), op: "=", value: Expr::raw("false") });
        }
    }

    /// The loop a `break` or `continue` with `label` leaves: its scope's depth.
    fn loop_depth(&self, label: Option<u32>) -> Option<usize> {
        self.scopes.iter().rposition(|s| match (&s.lp, label) {
            (Some(_), None) => true,
            (Some(info), Some(id)) => info.id == Some(id),
            (None, _) => false,
        })
    }

    /// `break` or `continue`: the scopes inside the loop dropped, then the jump.
    pub(super) fn jump(&mut self, label: Option<u32>, is_break: bool) {
        let Some(depth) = self.loop_depth(label) else {
            self.unsupported("`break` outside a loop");
            return;
        };
        let temps = self.scopes[depth].lp.as_ref().map_or(0, |info| info.temps);
        // The loop's own scope holds the bindings of one pass; a `continue` drops them too.
        self.drop_on_exit(depth + 1, temps);
        let innermost = self.scopes[depth + 1..].iter().all(|s| s.lp.is_none());
        let c_switches = self.c_switches;
        let info = self.scopes[depth].lp.as_mut().unwrap();
        if innermost && (!is_break || info.switches == c_switches) {
            self.out.last_mut().unwrap().push(if is_break { Stmt::Break } else { Stmt::Continue });
        } else if is_break {
            info.brk_used = true;
            let l = info.brk.clone();
            self.push(Stmt::Goto(l));
        } else {
            info.cont_used = true;
            let l = info.cont.clone();
            self.push(Stmt::Goto(l));
        }
    }
}
