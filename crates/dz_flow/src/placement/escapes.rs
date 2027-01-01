//! What a body's locals and temporaries are used for, and which of them leave.

use super::*;

impl<'a> Cx<'a> {
    /// Whether `e` is the value an initialiser's body is, or a part of it held by literals
    /// and moves: its one statement, in its root block.
    pub(super) fn is_body_value(&self, mut e: ExprId) -> bool {
        loop {
            match self.up.get(&e) {
                Some(Up::Expr(p)) if holds_part(self.body, self.res, *p, e) => e = *p,
                Some(Up::Stmt(s)) => {
                    let root = self.body.block(self.body.root);
                    return root.stmts.as_slice() == [*s]
                        && matches!(self.body.stmt(*s).kind, hir::StmtKind::Expr(v) if v == e);
                }
                _ => return false,
            }
        }
    }

    /// The statement `e` is part of, within its own block.
    pub(super) fn statement_of(&self, mut e: ExprId) -> Option<StmtId> {
        loop {
            match self.up.get(&e)? {
                Up::Expr(p) => e = *p,
                Up::Stmt(s) => return Some(*s),
                Up::BaseInit => return None,
            }
        }
    }

    /// Where a value made in `block` and kept by a `let` goes, given what becomes of it:
    /// `block`'s region when it stays there, the result placement when it is returned, a
    /// container's or another local's place when it moves into one. `top` is the value.
    pub(super) fn kept_in(&self, escape: Escape, block: BlockId, top: ExprId) -> Proposal {
        if matches!(escape, Escape::Stays | Escape::Returned) {
            match self.built_and_left(top, block) {
                Some(Left::Elsewhere(found)) => return Err(found),
                Some(Left::Into(outer)) if matches!(escape, Escape::Stays) => {
                    return Ok(Target::Block(outer))
                }
                Some(Left::Into(_)) => {
                    return Err(("its elements sent into a local".to_owned(), None))
                }
                None => {}
            }
        }
        match escape {
            Escape::Stays => Ok(Target::Block(block)),
            Escape::Returned => self.result_target(block, top),
            // Held by a `let` first: stored directly only when the store is as sure as a
            // call's argument is.
            Escape::Into { container, kept, call, arg, .. } => {
                let arena = self.arena_target(container, call, arg, block, top);
                let direct = self.surely_stored(top, container);
                self.or_arena(arena, self.stored_target(container, block, direct, kept))
            }
            Escape::IntoHome { recv, input, via, .. } => {
                // A home read through a view struct is read as the value is made (T-1435).
                let direct = via.is_none() && self.surely_stored_into(top, recv);
                self.home_target(recv, input, via, direct)
            }
            Escape::Held(y) => self.held_target(y, block, top),
            Escape::Temporary(at) => self.block_value_target(at, block),
            Escape::Leaves(found) => Err(found),
        }
    }

    /// Where a value made in `block` goes when the block it is moved out of is a temporary of `at`
    /// ([`Escape::Temporary`]): `at`'s region, which each pass of a loop between would grow.
    pub(super) fn block_value_target(&self, at: BlockId, block: BlockId) -> Proposal {
        match self.loop_between(block, at) {
            Some(false) => Ok(Target::Block(at)),
            _ => Err(("the value of a block".to_owned(), None)),
        }
    }

    /// Where a value made in `block`, kept by a local and returned, goes: where the caller
    /// keeps the result, which outlives every loop of this body. So a value made on every
    /// pass of one goes there only when the pass that makes it returns it
    /// ([`returned_at_once`], [`error_returned_at_once`]), or when the local holding it grows from it
    /// ([`crate::storing::grown_by`]) and is declared outside every loop, so each pass's
    /// value is still held at the next; otherwise the passes that do not return it drop it
    /// with the caller's region still growing. The region check's rule
    /// (`Refusal::EveryPass`), asked here so the proposer offers nothing it refuses (T-0397).
    pub(super) fn result_target(&self, block: BlockId, top: ExprId) -> Proposal {
        if !self.in_loop(block)
            || returned_at_once(self.body, self.res, top)
            || error_returned_at_once(self.body, self.table, self.res, top)
        {
            return Ok(Target::Result);
        }
        let grown = crate::storing::grown_by(self.body, self.table, self.res, top)
            .and_then(|y| self.declared_in(y))
            .is_some_and(|at| !self.in_loop(at));
        if grown {
            return Ok(Target::Result);
        }
        Err(("made on every pass of a loop".to_owned(), None))
    }

    /// Where a value made in `block` goes when it ends up assigned to the local `y`
    /// (T-0146): the region of `y`'s block, or of `block` when that one is further out. On
    /// every pass of a loop `y` outlives, only when `y` grows from itself, holding each
    /// pass's value in its next ([`crate::storing::grown_by`]); otherwise the value it
    /// replaces would die with the region still growing.
    pub(super) fn held_target(&self, y: LocalId, block: BlockId, top: ExprId) -> Proposal {
        let name = self.body.local(y).name.clone();
        let Some(at) = self.declared_in(y) else {
            return Err((format!("stored in `{name}`, which is not a `let` of this body"), None));
        };
        let region = if self.loop_between(block, at).is_some() {
            at
        } else if self.loop_between(at, block).is_some() {
            block
        } else {
            return Err((format!("moved to `{name}`"), None));
        };
        if self.loop_between(block, region) == Some(true)
            && crate::storing::grown_by(self.body, self.table, self.res, top) != Some(y)
        {
            let turn = self.in_turn(y).filter(|_| region == at);
            return turn
                .ok_or_else(|| (format!("moved to `{name}` on every pass of a loop"), None));
        }
        Ok(Target::Block(region))
    }

    /// The two regions a local assigned whole on every pass of a loop has its values in, in turn
    /// (spec §14.6, T-0398): each value is built in the one the last is not in, which is emptied
    /// once the last is dropped. None where an assignment to the local is not one of this body's own
    /// statements: in a formatting macro, which C++ had as a function of its own, or in a pass
    /// of a `parallel for` the local is outside of, whose thread is not the local's.
    pub(super) fn in_turn(&self, y: LocalId) -> Option<Target> {
        let at = self.declared_in(y)?;
        let pass = |b| self.pass_block(b).map(|(p, _)| p);
        let own = (0..self.body.stmts.len() as u32).map(StmtId).all(|s| {
            let hir::StmtKind::Assign { target, .. } = self.body.stmt(s).kind else { return true };
            if !matches!(self.body.expr(target).kind, hir::ExprKind::Local(l) if l == y) {
                return true;
            }
            let Some(&block) = self.stmt_block.get(&s) else { return false };
            let mut b = block;
            while b != at {
                match self.blocks.get(&b) {
                    Some((kind, Some(around), _)) if *kind != Kind::Lambda => b = *around,
                    _ => return false,
                }
            }
            pass(block) == pass(at)
        });
        own.then_some(Target::Turn(y, at))
    }

    pub(super) fn in_loop(&self, mut block: BlockId) -> bool {
        loop {
            match self.blocks.get(&block) {
                Some((Kind::Loop, _, _)) => return true,
                Some((_, Some(parent), _)) => block = *parent,
                _ => return false,
            }
        }
    }

    /// What the uses of `x` do with it: the first that takes it from where it is, in source
    /// order; else whether one returns it. `depth` bounds following one local into the
    /// next.
    pub(super) fn escape_of(&self, x: LocalId, depth: u32) -> Escape {
        self.escape_of_all(&[x], depth)
    }

    /// [`Self::escape_of`] for the locals a tuple `let` binds, which together hold the
    /// tuple: where the first that leaves takes it, or else where they all go.
    pub(super) fn escape_of_all(&self, xs: &[LocalId], depth: u32) -> Escape {
        // Lent to another thread, through a `parallel` block or a function that `lends` it,
        // however it got there: two threads may grow it at once (spec §22.12). Only where it
        // is under what that thread may grow, when the `let` that bound it said where it is
        // in the local: `w.units` stays when only `w.names` is grown there (T-0529).
        let under = self.site_under.borrow_mut().take();
        let meets = |grown: &Vec<String>| match &under {
            Some(at) => at.starts_with(grown) || grown.starts_with(at),
            None => true,
        };
        let lent = xs.iter().find_map(|x| {
            self.lent.get(x)?.iter().find(|(grown, _)| meets(grown)).map(|(_, at)| *at)
        });
        if let Some(at) = lent {
            if !self.proposing.get() {
                return Escape::Leaves(("lent to another thread".to_owned(), Some(at)));
            }
            self.lent_seen.set(Some(at));
        }
        self.following.borrow_mut().push(under);
        let fate = self.escape_of_uses(xs, depth);
        self.following.borrow_mut().pop();
        fate
    }

    /// Where the uses of `xs` take the value they hold, for [`Self::escape_of_all`].
    fn escape_of_uses(&self, xs: &[LocalId], depth: u32) -> Escape {
        let mut uses: Vec<ExprId> = self.uses_of_all(xs);
        uses.sort_by_key(|e| (self.body.expr(*e).span.start, e.0));
        let mut returned = false;
        let mut into = None;
        for u in uses {
            // Moved into the local's own next value, `lhs = Binary{ lhs: Box(move(lhs)), … }`:
            // it stays where the local is (T-0146).
            if self.held_by_itself(u) {
                continue;
            }
            match self.fate(u, depth) {
                Escape::Stays => {}
                Escape::Returned => returned = true,
                Escape::Into { container, direct, kept, call, arg } => match into {
                    // Stored into two containers, or into one twice: on different paths, or
                    // one a copy. Neither is followed.
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::Into { container, direct, kept, call, arg }),
                },
                Escape::IntoHome { recv, input, via, direct } => match into {
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::IntoHome { recv, input, via, direct }),
                },
                Escape::Held(y) => match into {
                    Some(Escape::Held(z)) if z == y => {}
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::Held(y)),
                },
                Escape::Temporary(at) => match into {
                    Some(Escape::Temporary(b)) if b == at => {}
                    Some(_) => {
                        let span = Some(self.body.expr(u).span);
                        return Escape::Leaves(("stored in two places".to_owned(), span));
                    }
                    None => into = Some(Escape::Temporary(at)),
                },
                Escape::Leaves(found) => return Escape::Leaves(found),
            }
        }
        match (returned, into) {
            // Kept by a local on one path and returned on another: the result placement
            // outlives the local.
            (true, Some(Escape::Held(_) | Escape::Temporary(_))) => Escape::Returned,
            (true, Some(_)) => Escape::Leaves(("returned and stored".to_owned(), None)),
            (true, None) => Escape::Returned,
            (false, Some(into)) => into,
            (false, None) => Escape::Stays,
        }
    }

    /// The expressions that read any of `xs`, in id order.
    fn uses_of_all(&self, xs: &[LocalId]) -> Vec<ExprId> {
        let mut uses: Vec<ExprId> = xs.iter().flat_map(|x| self.uses_of(*x)).copied().collect();
        uses.sort_by_key(|e| e.0);
        uses.dedup();
        uses
    }

    /// [`crate::storing::keeps`] of the local `container`.
    pub(super) fn keeps(&self, container: LocalId) -> bool {
        let walk = self.walk.get_or_init(|| crate::storing::Walk::new(self.body));
        crate::storing::keeps_in(walk, self.table, self.res, container)
    }

    /// The expressions that read `x`, in id order.
    fn uses_of(&self, x: LocalId) -> &[ExprId] {
        self.uses.get(&x).map_or(&[], Vec::as_slice)
    }

    /// Whether the use `u` of a local is held by the value assigned to that same local.
    fn held_by_itself(&self, u: ExprId) -> bool {
        let hir::ExprKind::Local(x) = self.body.expr(u).kind else { return false };
        let top = self.holder(u);
        let Some(Up::Stmt(s)) = self.up.get(&top) else { return false };
        matches!(self.body.stmt(*s).kind,
            hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. }
            if value == top && matches!(self.body.expr(target).kind, hir::ExprKind::Local(l) if l == x))
    }

    /// Where the container a `let` keeps as `top`, in `block`, must be (D-0097), when a
    /// function of the program's own it is lent `&mut` may build into its home, which is then
    /// where its elements are, and one leaves: taken out by a call whose result is `in` its
    /// home and moved on, or handed on by a callee's `sends`. When every element leaves by a
    /// `sends` into locals of blocks around `block`, with no loop between, it may be in the
    /// region of the outermost of them, which they die with ([`Left::Into`]); otherwise it
    /// outlives this body's regions ([`Left::Elsewhere`]).
    ///
    /// Lent to any function, `std`'s too, that hands it back `in` its home, `take(&mut x)`,
    /// with the result moved on, it outlives them as well (T-0392).
    fn built_and_left(&self, top: ExprId, block: BlockId) -> Option<Left> {
        let Some(Up::Stmt(s)) = self.up.get(&top) else { return None };
        let hir::StmtKind::Let { local: Some(x), .. } = self.body.stmt(*s).kind else {
            return None;
        };
        let mut built: Option<String> = None;
        let mut left: Option<(String, Option<Span>)> = None;
        let mut taken_out: Option<(String, Option<Span>)> = None;
        let mut into_blocks: Vec<BlockId> = Vec::new();
        for i in 0..self.body.exprs.len() as u32 {
            let call = ExprId(i);
            let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
                continue;
            };
            let recv = match callee {
                Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => Some(*recv),
                _ => None,
            };
            let on_x = |e: ExprId| {
                let e = match self.body.expr(e).kind {
                    hir::ExprKind::Ref { mutable: true, place, .. } => place,
                    _ => e,
                };
                self.receiver_local(e) == Some(x) || self.reference_to(e) == Some(x)
            };
            let lent: Vec<Option<String>> = recv
                .into_iter()
                .map(|r| on_x(r).then(|| "self".to_owned()))
                .chain(args.iter().enumerate().map(|(i, a)| on_x(*a).then(|| i.to_string())))
                .collect();
            // An argument's value handed back `in` its home and moved on, `take(&mut tmp)`:
            // the result is what `x` held, and it leaves with what was placed for it, whoever
            // wrote the callee, so its signature says so, not its body (T-0392).
            if self.taken_args(call).into_iter().any(|a| self.lent_root(a, 0) == Some(x)) {
                taken_out.get_or_insert((
                    format!("taken out by {} and moved on", self.call_quoted(call)),
                    Some(self.body.expr(call).span),
                ));
            }
            if lent.iter().all(Option::is_none) {
                continue;
            }
            // A call through a function value reads the type's clauses, and may be any
            // function of the program's own (T-0202).
            let value_sig;
            let (sig, program) = match callee {
                Callee::Value(v) => {
                    let Ty::Fn { params, ret, kills, .. } = self.body.ty(*v) else { continue };
                    value_sig = dz_check::ties::fn_type_sig(params, ret, kills);
                    (&value_sig, true)
                }
                _ => {
                    let Some((owner_sym, _)) = callee_owner(self.res, callee) else { continue };
                    let Some(sig) = self.callee_sig(callee) else { continue };
                    (sig, self.res.symbol(owner_sym).module != self.res.prelude)
                }
            };
            let names: Vec<String> = lent
                .iter()
                .flatten()
                .map(|k| match k.as_str() {
                    "self" => "self".to_owned(),
                    i => sig.params[i.parse::<usize>().unwrap_or(0)].name.clone(),
                })
                .collect();
            let mutates_self = recv.is_some_and(on_x) && sig.takes_self == Some(true);
            if program && (mutates_self || args.iter().any(|a| on_x(*a))) {
                built.get_or_insert_with(|| self.call_quoted(call));
            }
            let span = Some(self.body.expr(call).span);
            for send in sig.sends.iter().filter(|s| names.contains(&s.what.root.name)) {
                // Into a local container, which keeps them as long as it lives: its block.
                let to = if send.to.root.name == "self" {
                    recv
                } else {
                    sig.params
                        .iter()
                        .position(|p| p.name == send.to.root.name)
                        .and_then(|i| args.get(i).copied())
                };
                let to = to.map(|e| match self.body.expr(e).kind {
                    hir::ExprKind::Ref { place, .. } => place,
                    _ => e,
                });
                let into = to
                    .and_then(|e| self.receiver_local(e))
                    .and_then(|d| self.declared_in(d))
                    .filter(|b| self.loop_between(block, *b) == Some(false));
                match into {
                    Some(b) => into_blocks.push(b),
                    None => {
                        let why = format!("its elements sent on by {}", self.call_quoted(call));
                        left.get_or_insert((why, span));
                    }
                }
            }
            if sig.ret_home.iter().any(|p| names.contains(&p.root.name))
                && !matches!(self.fate(call, 1), Escape::Stays)
            {
                left.get_or_insert((
                    format!("taken out by {} and moved on", self.call_quoted(call)),
                    span,
                ));
            }
        }
        let Some(built) = built else {
            return taken_out.or(left.filter(|_| self.came_filled(top))).map(Left::Elsewhere);
        };
        if let Some((why, at)) = left.or(taken_out) {
            return Some(Left::Elsewhere((
                format!("lent to {built}, which may build in it, and {why}"),
                at,
            )));
        }
        // The outermost block any element goes into: the others are inside it.
        into_blocks.into_iter().min_by_key(|b| self.depth_of(*b)).map(Left::Into)
    }

    /// Whether `top` is given by a function of the program's own that was handed what it gives,
    /// `fill(List<String>())`, and so may have built into it (T-1577).
    fn came_filled(&self, top: ExprId) -> bool {
        match &self.body.expr(top).kind {
            hir::ExprKind::Or { operand, .. } => self.came_filled(*operand),
            hir::ExprKind::Call { callee, .. } => {
                callee_owner(self.res, callee)
                    .is_none_or(|(owner, _)| self.res.symbol(owner).module != self.res.prelude)
                    && self.callee_sig(callee).is_none_or(|sig| !sig.ret_home.is_empty())
            }
            _ => false,
        }
    }

    /// Whether what is stored into `container` can leave it for somewhere a region cannot
    /// follow (T-0145): the container lent as `&mut`, or an element taken back out (a
    /// `&mut self` method returning something that owns memory: `pop`, `remove`) and then
    /// not kept here, or by a function handing an element it is lent back `in` its home,
    /// `take(&mut xs[0])` (T-0392). Why, as "…" before the container's name, and where.
    pub(super) fn lets_go(&self, container: LocalId) -> Option<(String, Option<Span>)> {
        for i in 0..self.body.exprs.len() as u32 {
            let call = ExprId(i);
            if self.taken_args(call).into_iter().any(|a| self.element_root(a, 0) == Some(container))
            {
                let name = self.call_quoted(call);
                return Some((
                    format!("taken out by {name} from"),
                    Some(self.body.expr(call).span),
                ));
            }
        }
        for &u in self.uses_of(container) {
            let mut top = u;
            while let Some(Up::Expr(p)) = self.up.get(&top) {
                let place = matches!(self.body.expr(*p).kind,
                    hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. }
                    if base == top);
                if !place {
                    break;
                }
                top = *p;
            }
            let Some(Up::Expr(p)) = self.up.get(&top) else { continue };
            let span = Some(self.body.expr(*p).span);
            match &self.body.expr(*p).kind {
                hir::ExprKind::Ref { mutable: true, .. } => {
                    // Lent to a call whose clauses say all that leaves keeps it, unless they
                    // say something does (D-0097).
                    let mut kept = false;
                    if let Some(Up::Expr(call)) = self.up.get(p) {
                        if let hir::ExprKind::Call { callee, args } = &self.body.expr(*call).kind {
                            if let Some(i) = args.iter().position(|a| a == p) {
                                if crate::ties::lend_keeps(
                                    self.body, self.table, self.res, *call, i,
                                ) {
                                    let param = self
                                        .callee_sig(callee)
                                        .and_then(|s| s.params.get(i).map(|p| p.name.clone()));
                                    let leaves = self.callee_sig(callee).is_some_and(|s| {
                                        s.sends
                                            .iter()
                                            .any(|x| Some(&x.what.root.name) == param.as_ref())
                                            || s.ret_home
                                                .iter()
                                                .any(|x| Some(&x.root.name) == param.as_ref())
                                    });
                                    if leaves {
                                        let name = self.call_quoted(*call);
                                        return Some((format!("handed on by {name} from"), span));
                                    }
                                    kept = true;
                                }
                            }
                        }
                    }
                    if !kept {
                        return Some(("lent as `&mut` with".to_owned(), span));
                    }
                }
                hir::ExprKind::Call {
                    callee: Callee::Method { recv, owner, name, .. }, ..
                } if *recv == top => {
                    let mutates = self
                        .table
                        .methods_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|sig| sig.takes_self == Some(true));
                    if !mutates || !crate::storing::owns(self.table, self.body.ty(*p)) {
                        continue;
                    }
                    match self.fate(*p, 1) {
                        Escape::Stays => {}
                        Escape::Leaves((why, at)) => {
                            return Some((format!("{why}, once taken out of"), at))
                        }
                        Escape::IntoHome { recv, .. } => {
                            let to = place_name(self.res, self.body, Some(self.table), recv);
                            return Some((format!("given to `{to}`, once taken out of"), span));
                        }
                        Escape::Returned
                        | Escape::Into { .. }
                        | Escape::Held(_)
                        | Escape::Temporary(_) => {
                            return Some(("moved on, once taken out of".to_owned(), span))
                        }
                    }
                }
                _ => {}
            }
        }
        None
    }

    /// What becomes of the receiver `e` of `call`. What a local holds stays in it, and [`Self::lets_go`]
    /// says what is taken out of it. What none holds, `make().pop()`, goes where what the method takes
    /// out of it goes (T-1575).
    fn taken_from_unheld(&self, e: ExprId, call: ExprId, callee: &Callee, depth: u32) -> Escape {
        let mut root = e;
        while let hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } =
            self.body.expr(root).kind
        {
            root = base;
        }
        let held = matches!(
            self.body.expr(root).kind,
            hir::ExprKind::Local(_)
                | hir::ExprKind::Static(_)
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        );
        let refers = matches!(self.body.ty(e), Ty::Ref { .. } | Ty::Ptr { .. });
        if held || refers || depth >= 8 {
            return Escape::Stays;
        }
        let Some(sig) = self.callee_sig(callee) else { return Escape::Stays };
        let at = Some(self.body.expr(call).span);
        if sig.sends.iter().any(|s| s.what.root.name == "self") {
            let by = self.call_quoted(call);
            return Escape::Leaves((format!("handed on by {by}, which takes it out"), at));
        }
        let out = sig.ret_home.iter().any(|t| t.root.name == "self");
        if !out || !crate::storing::owns(self.table, self.body.ty(call)) {
            return Escape::Stays;
        }
        match self.fate(call, depth + 1) {
            Escape::Stays => Escape::Stays,
            Escape::Leaves(why) => Escape::Leaves(why),
            _ => Escape::Leaves(("moved on, once taken out of it".to_owned(), at)),
        }
    }

    /// Where the value `e` of a block goes when `top`, what the block's value is part of, is a
    /// temporary.
    fn value_left_in(&self, top: ExprId, e: ExprId) -> Escape {
        let made = self.expr_block.get(&top).map(|b| self.temporary(top, *b, true));
        match made {
            Some(Ok(Target::Block(b))) => Escape::Temporary(b),
            Some(Err(why)) => Escape::Leaves(why),
            _ => {
                let at = Some(self.body.expr(e).span);
                Escape::Leaves(("the value of a block".to_owned(), at))
            }
        }
    }

    pub(super) fn fate(&self, e: ExprId, depth: u32) -> Escape {
        self.fate_as(e, depth, self.is_copy(e))
    }

    /// [`Self::fate`], with `copy` saying whether `e` is read as a copy, which leaves the
    /// place it reads where it is. A copy site's own value is not one: it is followed as a
    /// value of its own (T-0140).
    pub(super) fn fate_as(&self, e: ExprId, depth: u32, copy: bool) -> Escape {
        let span = |x: ExprId| Some(self.body.expr(x).span);
        let leaves = |why: String, at: Option<Span>| {
            if copy {
                Escape::Stays
            } else {
                Escape::Leaves((why, at))
            }
        };
        let Some(up) = self.up.get(&e) else {
            return Escape::Leaves(("used where this cannot follow it".to_owned(), span(e)));
        };
        // Lent `&mut` or given by value to a call that runs on another thread, which may
        // grow it while another thread grows this body's region (spec §22.6): the heap, as
        // for code the compiler cannot see. Lent as `&`, it is only read.
        // A copy given by value is a value of its own, and the place it was read from stays.
        // Lent `&mut`, it may be in the shared region of the block it would be in
        // (spec §22.12, D-0161): a site being proposed notes it and follows it on.
        if let Some(call) = self.parallel_call(e) {
            if !self.lent_shared_to(e, call) && !self.not_grown_by(e, call) {
                let why = ("given to a call in `parallel`".to_owned(), span(call));
                let by_value = *up == Up::Expr(call);
                if by_value && copy {
                    return Escape::Stays;
                }
                if by_value || !self.proposing.get() {
                    return Escape::Leaves(why);
                }
                self.lent_seen.set(span(call));
            }
        }
        match *up {
            // Moved into the fields the base declares, of the value this body returns.
            Up::BaseInit if self.returns_result && !copy => Escape::Returned,
            Up::BaseInit => leaves("kept by the base".to_owned(), span(e)),
            Up::Stmt(s) => {
                let stmt = self.body.stmt(s);
                match &stmt.kind {
                    hir::StmtKind::Let { local: Some(y), init: Some(init) }
                        if *init == e && !copy && depth < 8 =>
                    {
                        // Moved into another local, which holds it from here on, under the
                        // fields of the literals it came up through (T-0529).
                        *self.site_under.borrow_mut() = Some(self.fields_to(e));
                        self.escape_of(*y, depth + 1)
                    }
                    hir::StmtKind::Let { local, .. } => {
                        let name =
                            local.map_or("_".to_owned(), |l| self.body.local(l).name.clone());
                        leaves(format!("moved to `{name}`"), Some(stmt.span))
                    }
                    // Each part goes to its own local, which holds it from here on (T-0146).
                    hir::StmtKind::LetTuple { locals, init }
                        if *init == e && !copy && depth < 8 =>
                    {
                        let locals: Vec<LocalId> = locals.iter().flatten().copied().collect();
                        self.escape_of_all(&locals, depth + 1)
                    }
                    hir::StmtKind::LetTuple { .. } => {
                        leaves("moved into a tuple".to_owned(), Some(stmt.span))
                    }
                    hir::StmtKind::Assign { target, .. } if *target == e => Escape::Stays,
                    // Assigned to a local of the body, which holds it from here on as a
                    // `let`'s would (T-0146).
                    hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. }
                        if *value == e && !copy && depth < 8 =>
                    {
                        match self.assigned_local(*target) {
                            Some(y) => match self.escape_of(y, depth + 1) {
                                Escape::Stays => Escape::Held(y),
                                other => other,
                            },
                            None => {
                                let name =
                                    place_name(self.res, self.body, Some(self.table), *target);
                                leaves(format!("stored in `{name}`"), Some(stmt.span))
                            }
                        }
                    }
                    hir::StmtKind::Assign { target, .. } => {
                        let name = place_name(self.res, self.body, Some(self.table), *target);
                        leaves(format!("stored in `{name}`"), Some(stmt.span))
                    }
                    // A plain part read as a block's value, `if a > b { x.score } else { 0 }`,
                    // owns nothing, so a copy and a move of it are the same bytes and it takes
                    // nothing from the place it was read from (T-0669).
                    hir::StmtKind::Expr(_)
                        if self.is_tail_value(s) && copy && self.table.plain(self.body.ty(e)) =>
                    {
                        Escape::Stays
                    }
                    // Moved out as a block's value, it goes where that value goes: the
                    // `switch`, `if` or block it is the value of, followed out as T-0334
                    // follows a site (T-0670). An arm's value is made on that arm's path
                    // only, so it is never stored as surely as an argument is.
                    hir::StmtKind::Expr(_) if self.is_tail_value(s) && !copy && depth < 8 => {
                        let block = self.stmt_block.get(&s).copied().unwrap_or(self.body.root);
                        let (top, _) = self.valued_by(e, block);
                        if top == e {
                            return Escape::Leaves(("the value of a block".to_owned(), span(e)));
                        }
                        match self.fate(top, depth + 1) {
                            Escape::Into { container, kept, call, arg, .. } => {
                                Escape::Into { container, direct: false, kept, call, arg }
                            }
                            Escape::IntoHome { recv, input, via, .. } => {
                                Escape::IntoHome { recv, input, via, direct: false }
                            }
                            // Staying means staying where it was made, which for a value
                            // moved out of its block is too short: it lives where the `let`
                            // keeping the block's value does, or with the block's value where
                            // that is a temporary (T-1574).
                            Escape::Stays => match self.up.get(&top) {
                                Some(Up::Stmt(t)) => match self.body.stmt(*t).kind {
                                    hir::StmtKind::Let { local: Some(y), init: Some(i) }
                                        if i == top =>
                                    {
                                        Escape::Held(y)
                                    }
                                    _ => self.value_left_in(top, e),
                                },
                                _ => self.value_left_in(top, e),
                            },
                            other => other,
                        }
                    }
                    hir::StmtKind::Expr(_) if self.is_tail_value(s) => {
                        Escape::Leaves(("the value of a block".to_owned(), span(e)))
                    }
                    hir::StmtKind::For { shape: hir::ForShape::Consuming, .. } => {
                        Escape::Leaves(("consumed by a `for`".to_owned(), Some(stmt.span)))
                    }
                    _ => Escape::Stays,
                }
            }
            Up::Expr(p) => {
                // `move(x)` takes `x` whole, copyable or not; anything else that holds a
                // copy holds a copy, which leaves `x` where it is.
                let moved = matches!(self.body.expr(p).kind, hir::ExprKind::Move(_));
                if (moved || !copy) && self.holds(p, e) {
                    let field = self.literal_field(p, e);
                    if let Some(f) = &field {
                        self.fields_up.borrow_mut().push((f.clone(), e, p));
                    }
                    let value = self.fate(p, depth);
                    if field.is_some() {
                        self.fields_up.borrow_mut().pop();
                    }
                    // The error a failed call gives `{ e -> … }` is built where the call's
                    // result goes, so the result goes where `e` does too (T-0617).
                    if let hir::ExprKind::Or {
                        operand,
                        clause: hir::OrClause::Block { binding: Some(b), .. },
                    } = &self.body.expr(p).kind
                    {
                        if *operand == e && depth < 8 {
                            return both(value, self.escape_of(*b, depth + 1), span(p));
                        }
                    }
                    return value;
                }
                let parent = self.body.expr(p);
                match &parent.kind {
                    hir::ExprKind::Ref { .. }
                    | hir::ExprKind::Len(_)
                    | hir::ExprKind::DataPtr(_)
                    | hir::ExprKind::Deref(_)
                    | hir::ExprKind::Switch { .. }
                    | hir::ExprKind::If { .. } => Escape::Stays,
                    hir::ExprKind::Index { base, .. } | hir::ExprKind::SliceRange { base, .. }
                        if *base == e =>
                    {
                        Escape::Stays
                    }
                    // A field read follows the field: a copy of it leaves the value alone. A
                    // part moved out of a value nothing holds, `xs.push(two().a)`, takes the
                    // region with it, but what is beside the part is dropped and its memory
                    // not kept by anything: not stored as surely as the whole would be
                    // (T-0785).
                    hir::ExprKind::Field { .. } | hir::ExprKind::TupleIndex { .. } => {
                        match self.fate(p, depth) {
                            Escape::Into { container, kept, call, arg, .. } => {
                                Escape::Into { container, direct: false, kept, call, arg }
                            }
                            Escape::IntoHome { recv, input, via, .. } => {
                                Escape::IntoHome { recv, input, via, direct: false }
                            }
                            other => other,
                        }
                    }
                    hir::ExprKind::Call { callee, args } => match callee {
                        // Every Dazzle method borrows its receiver (spec §7.3).
                        Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. }
                            if *recv == e =>
                        {
                            self.taken_from_unheld(e, p, callee, depth)
                        }
                        _ if args.iter().position(|a| *a == e).is_some_and(|i| {
                            self.staying.stays(
                                self.table,
                                self.res,
                                self.body,
                                self.module,
                                callee,
                                args,
                                i,
                            )
                        }) =>
                        {
                            Escape::Stays
                        }
                        // Not stored directly: the callee may keep another argument instead,
                        // and drop this one.
                        _ if !copy && self.result_in(callee, args, e) => self.fate(p, depth + 1),
                        _ => match self.stored_by(p, callee, args, e, depth) {
                            Some(into) if !copy => into,
                            _ => leaves(format!("passed to {}", self.call_quoted(p)), span(p)),
                        },
                    },
                    hir::ExprKind::Return(_) => {
                        // A local returned is moved, so that is never a copy, but for one
                        // returned as `x.clone()` (T-0895).
                        let moved = matches!(self.body.expr(e).kind, hir::ExprKind::Local(_))
                            && !self.body.is_clone(e);
                        if copy && !moved {
                            Escape::Stays
                        } else if self.returns_result {
                            Escape::Returned
                        } else {
                            Escape::Leaves(("returned".to_owned(), span(p)))
                        }
                    }
                    hir::ExprKind::IfLet { binding, .. } => {
                        if matches!(self.body.local(*binding).ty, Ty::Ref { .. }) {
                            Escape::Stays
                        } else {
                            leaves("taken out by `if let`".to_owned(), span(p))
                        }
                    }
                    hir::ExprKind::Or { .. } => leaves("taken out by `or`".to_owned(), span(p)),
                    hir::ExprKind::Formatted { .. } => {
                        leaves("passed to a formatting macro".to_owned(), span(p))
                    }
                    hir::ExprKind::Builtin { name, args }
                    | hir::ExprKind::Intrinsic { name, args } => {
                        let in_place = args.first() == Some(&e)
                            && matches!(name.as_str(), "construct" | "destroy" | "move_out");
                        if in_place {
                            Escape::Stays
                        } else {
                            leaves(format!("passed to `{name}`"), span(p))
                        }
                    }
                    _ => leaves("used by an operator".to_owned(), span(p)),
                }
            }
        }
    }
}
