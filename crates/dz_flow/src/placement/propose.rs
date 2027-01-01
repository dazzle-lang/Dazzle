//! Where each value is proposed to be built.

use super::*;

impl<'a> Cx<'a> {
    pub(super) fn walk_block(
        &mut self,
        b: BlockId,
        kind: Kind,
        parent: Option<BlockId>,
        by: Option<ExprId>,
    ) {
        self.blocks.insert(b, (kind, parent, by));
        for s in self.body.block(b).stmts.clone() {
            self.walk_stmt(s, b);
        }
    }

    fn walk_stmt(&mut self, s: StmtId, b: BlockId) {
        self.stmt_block.insert(s, b);
        let up = Up::Stmt(s);
        match &self.body.stmt(s).kind {
            hir::StmtKind::Let { init, .. } => {
                if let Some(e) = init {
                    self.walk_expr(*e, up, b);
                }
            }
            hir::StmtKind::LetTuple { init, .. } => self.walk_expr(*init, up, b),
            hir::StmtKind::Assign { target, value, .. } => {
                self.walk_expr(*value, up, b);
                self.walk_expr(*target, up, b);
            }
            hir::StmtKind::Expr(e) => self.walk_expr(*e, up, b),
            hir::StmtKind::While { cond, body, .. } => {
                self.walk_expr(*cond, up, b);
                self.walk_block(*body, Kind::Loop, Some(b), None);
            }
            hir::StmtKind::For { subject, body, parallel, one_of, .. } => {
                self.walk_expr(*subject, up, b);
                if *parallel && one_of.is_none() {
                    self.passes.insert(*body, self.body.stmt(s).span);
                }
                self.walk_block(*body, Kind::Loop, Some(b), None);
            }
            hir::StmtKind::Defer(inner) => self.walk_stmt(*inner, b),
            hir::StmtKind::Parallel { calls, .. } => {
                for c in calls.clone() {
                    self.walk_expr(c, up, b);
                }
            }
            hir::StmtKind::Item(_) | hir::StmtKind::Error => {}
        }
    }

    /// The `parallel for` whose pass the block `b` is in, if it is in one, by the loop's span.
    /// The body of the innermost `parallel for` that block `b` is in, or is, and where the
    /// loop is.
    pub(super) fn pass_block(&self, mut b: BlockId) -> Option<(BlockId, Span)> {
        loop {
            if let Some(at) = self.passes.get(&b) {
                return Some((b, *at));
            }
            b = self.blocks.get(&b)?.1?;
        }
    }

    /// The call of a `parallel` block that `e` is part of, if it is part of one.
    pub(super) fn parallel_call(&self, e: ExprId) -> Option<ExprId> {
        let mut at = e;
        loop {
            match self.up.get(&at)? {
                Up::Expr(parent) => at = *parent,
                Up::BaseInit => return None,
                Up::Stmt(s) => {
                    return matches!(self.body.stmt(*s).kind, hir::StmtKind::Parallel { .. })
                        .then_some(at);
                }
            }
        }
    }

    /// Whether the use `e` of a local, lent `&mut` to the `parallel` call `call`, leaves the
    /// site being followed alone: the tie walk, which reads the call's `kills` clause, names
    /// nothing under the local that the call's thread may grow where the site is (spec
    /// §22.12, T-0529). `age(&mut w.units)` that kills nothing, or `add_names(&mut w.names)`
    /// for a site in `w.units`. Not for a value given by value, which the call then owns,
    /// nor where the walk gave up or the site's place in the local is not known.
    pub(super) fn not_grown_by(&self, e: ExprId, call: ExprId) -> bool {
        let Some((x, used)) = self.fields_of_local(e) else { return false };
        if !self.lent_complete || self.up.get(&e) == Some(&Up::Expr(call)) {
            return false;
        }
        let following = self.following.borrow();
        let Some(Some(under)) = following.last() else { return false };
        let meets = |a: &[String], b: &[String]| a.starts_with(b) || b.starts_with(a);
        // `&mut w.names` does not reach a site in `w.units` at all.
        if !meets(&used, under) {
            return true;
        }
        let grown = self.lent.get(&x).map_or(&[][..], Vec::as_slice);
        !grown.iter().any(|(g, _)| meets(g, under))
    }

    /// The local `e` reads and the fields it goes through, `w.units`, by value: not through
    /// a reference or pointer, nor a tuple's element, which a path of fields cannot name.
    fn fields_of_local(&self, e: ExprId) -> Option<(LocalId, Vec<String>)> {
        let mut fields = Vec::new();
        let mut at = e;
        loop {
            match self.body.expr(at).kind {
                hir::ExprKind::Field { base, index } => {
                    let Ty::Named { sym, .. } = self.body.ty(base) else { return None };
                    fields.push(self.table.struct_sig(*sym)?.fields.get(index)?.name.clone());
                    at = base;
                }
                hir::ExprKind::Local(x) => {
                    fields.reverse();
                    return Some((x, fields));
                }
                _ => return None,
            }
        }
    }

    /// Whether the use `e` of a local, in the `parallel` call `call`, only lends it as `&`:
    /// `&x` or `&x.field`, an argument of the call itself. Another thread then reads it and
    /// builds nothing in it (spec §22.6).
    pub(super) fn lent_shared_to(&self, e: ExprId, call: ExprId) -> bool {
        let mut at = e;
        loop {
            let Some(Up::Expr(parent)) = self.up.get(&at) else { return false };
            match self.body.expr(*parent).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. }
                    if base == at =>
                {
                    at = *parent
                }
                hir::ExprKind::Ref { mutable: false, .. } => {
                    return self.up.get(parent) == Some(&Up::Expr(call));
                }
                _ => return false,
            }
        }
    }

    /// Whether `e` is in `: Base(…)`, in a block of it or not.
    fn in_base_init(&self, mut e: ExprId) -> bool {
        loop {
            let block = match self.up.get(&e) {
                Some(Up::BaseInit) => return true,
                Some(Up::Expr(p)) => {
                    e = *p;
                    continue;
                }
                Some(Up::Stmt(s)) => self.stmt_block.get(s),
                None => None,
            };
            let mut at = block.and_then(|b| self.blocks.get(b));
            e = loop {
                match at {
                    Some((_, _, Some(by))) => break *by,
                    Some((_, Some(parent), None)) => at = self.blocks.get(parent),
                    _ => return false,
                }
            };
        }
    }

    pub(super) fn walk_expr(&mut self, e: ExprId, up: Up, b: BlockId) {
        self.up.insert(e, up);
        self.expr_block.insert(e, b);
        let here = Up::Expr(e);
        let kind = self.body.expr(e).kind.clone();
        let sub = |cx: &mut Self, x: ExprId| cx.walk_expr(x, here, b);
        match kind {
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Len(base)
            | hir::ExprKind::DataPtr(base)
            | hir::ExprKind::Deref(base)
            | hir::ExprKind::Move(base)
            | hir::ExprKind::Spread { base, .. }
            | hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Unary { operand: base, .. }
            | hir::ExprKind::Cast { operand: base, .. } => sub(self, base),
            hir::ExprKind::Index { base, index } => {
                sub(self, base);
                sub(self, index);
            }
            hir::ExprKind::SliceRange { base, start, end } => {
                sub(self, base);
                for x in [start, end].into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::Binary { lhs, rhs, .. } => {
                sub(self, lhs);
                sub(self, rhs);
            }
            hir::ExprKind::Range { start, end, .. } => {
                for x in [start, end].into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::StructLit { fields, .. }
            | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                for x in fields.into_iter().flatten() {
                    sub(self, x);
                }
            }
            hir::ExprKind::Expand { over, pattern, .. } => {
                for o in over {
                    sub(self, o);
                }
                sub(self, pattern);
            }
            hir::ExprKind::Tuple(parts)
            | hir::ExprKind::ArrayLit(parts)
            | hir::ExprKind::Expanded(parts)
            | hir::ExprKind::Closure { env: parts, .. }
            | hir::ExprKind::Builtin { args: parts, .. }
            | hir::ExprKind::Intrinsic { args: parts, .. } => {
                for x in parts {
                    sub(self, x);
                }
            }
            hir::ExprKind::Call { callee, args } => {
                match callee {
                    Callee::Method { recv, .. } | Callee::BaseMethod { recv, .. } => {
                        sub(self, recv)
                    }
                    Callee::Value(v) => sub(self, v),
                    _ => {}
                }
                for x in args {
                    sub(self, x);
                }
            }
            hir::ExprKind::Block(block) => self.walk_block(block, Kind::Plain, Some(b), Some(e)),
            hir::ExprKind::If { cond, then, else_branch } => {
                sub(self, cond);
                self.walk_block(then, Kind::If, Some(b), Some(e));
                if let Some(other) = else_branch {
                    self.walk_block(other, Kind::If, Some(b), Some(e));
                }
            }
            hir::ExprKind::IfLet { operand, then, else_branch, .. } => {
                sub(self, operand);
                self.walk_block(then, Kind::If, Some(b), Some(e));
                if let Some(other) = else_branch {
                    self.walk_block(other, Kind::If, Some(b), Some(e));
                }
            }
            hir::ExprKind::Switch { subject, arms, default } => {
                sub(self, subject);
                for arm in arms {
                    for v in arm.values {
                        sub(self, v);
                    }
                    self.walk_block(arm.body, Kind::Case, Some(b), Some(e));
                }
                if let Some(d) = default {
                    self.walk_block(d, Kind::Case, Some(b), Some(e));
                }
            }
            hir::ExprKind::Guarded { init, value, .. } => {
                sub(self, init);
                sub(self, value);
            }
            hir::ExprKind::Formatted { args, body, .. } => {
                for x in args {
                    sub(self, x);
                }
                self.walk_block(body, Kind::Lambda, Some(b), Some(e));
            }
            hir::ExprKind::Or { operand, clause } => {
                sub(self, operand);
                match clause {
                    hir::OrClause::Value(v) => sub(self, v),
                    hir::OrClause::Block { body, .. } => {
                        self.walk_block(body, Kind::Or, Some(b), Some(e))
                    }
                    hir::OrClause::Ignore | hir::OrClause::Unreachable => {}
                }
            }
            hir::ExprKind::Return(Some(v)) => sub(self, v),
            _ => {}
        }
    }

    /// Where `e` is proposed to go — a block's region, or the body's result placement when
    /// it is returned — or why it keeps the heap.
    ///
    /// What a pass of a `parallel for` makes runs on a worker, which grows only its own
    /// regions: those of the blocks inside the pass, opened by the worker for each pass and
    /// freed as it ends (spec §22.6, T-0624). Anything kept further out, in a region of the
    /// thread that started the loop or of an outer pass's worker, in the function's result
    /// or in a container's home, keeps the heap.
    pub(super) fn propose(&self, e: ExprId, c: &Callable, proposer: Proposer) -> Proposal {
        let proposal = match self.propose_anywhere(e, c, proposer) {
            // `: Base(…)` runs before the body's block, and so before its region.
            Ok(Target::Block(b)) if b == self.body.root && self.in_base_init(e) => {
                Err(("given to the base's constructor, before the body".to_owned(), None))
            }
            other => other,
        };
        let Some(&block) = self.expr_block.get(&e) else { return proposal };
        let Some((pass, at)) = self.pass_block(block) else { return proposal };
        match proposal {
            Ok(Target::Block(b)) if self.pass_block(b).map(|(p, _)| p) == Some(pass) => {
                Ok(Target::Block(b))
            }
            Ok(Target::Turn(y, b)) if self.pass_block(b).map(|(p, _)| p) == Some(pass) => {
                Ok(Target::Turn(y, b))
            }
            Ok(_) => Err(("kept outside a pass of `parallel for`".to_owned(), Some(at))),
            Err(why) => Err(why),
        }
    }

    fn propose_anywhere(&self, e: ExprId, c: &Callable, proposer: Proposer) -> Proposal {
        if !c.std && !c.result {
            return Err((format!("made inside `{}`", c.name), None));
        }
        if c.rc {
            return Err(("a `Weak` can outlive the scope".to_owned(), None));
        }
        let what = match &self.body.owner {
            BodyOwner::Const(_) | BodyOwner::AssocConst { .. } => Some("a constant's value"),
            BodyOwner::Static(_) => Some("a static's value"),
            // A field's default is built where the struct it is a field of is, which is
            // where that struct's constructor or default was placed (T-0398): the default is
            // the field's value, made once for each struct.
            BodyOwner::FieldDefault { .. } if self.returns_result && self.is_body_value(e) => {
                return Ok(Target::Result)
            }
            BodyOwner::FieldDefault { .. } | BodyOwner::PayloadDefault { .. } => {
                Some("a field's default")
            }
            _ => None,
        };
        if let Some(what) = what {
            return Err((what.to_owned(), None));
        }
        let Some(&block) = self.expr_block.get(&e) else {
            // A parameter's default or a base constructor's argument: evaluated by a
            // caller, or before the body.
            return Err(("not inside the body's blocks".to_owned(), None));
        };
        // Made for a call that runs on another thread (spec §22.6).
        if let Some(call) = self.parallel_call(e) {
            let at = Some(self.body.expr(call).span);
            return Err(("given to a call in `parallel`".to_owned(), at));
        }
        // `format!`'s text is the macro's value, so it goes where that value goes. The
        // lambda C++ gets captures by reference, so it reaches the region outside it.
        let formatted = self.formatted_text(e, block);
        let (e, block) = formatted.unwrap_or((e, block));
        if self.blocks.get(&block).is_some_and(|(k, _, _)| *k == Kind::Lambda) {
            return Err(("inside a formatting macro".to_owned(), None));
        }
        if proposer == Proposer::Everything {
            return Ok(Target::Block(block));
        }
        // A fallible call whose value owns nothing builds only its `Error` (T-0617).
        if let Some((error, binding)) = self.error_fate(e) {
            return match error {
                Escape::Returned => self.result_target(block, e),
                // Stored by the clause's first statements, as surely as an error is made.
                Escape::Into { container, kept, call, arg, .. } => {
                    let direct = binding.is_some_and(|(b, clause)| {
                        crate::storing::stored_in_order(
                            self.body,
                            b,
                            &self.body.block(clause).stmts,
                        )
                        .is_some_and(|(c, _)| c == call)
                    });
                    let arena = self.arena_target(container, call, arg, block, e);
                    self.or_arena(arena, self.stored_target(container, block, direct, kept))
                }
                other => self.kept_in(other, block, e),
            };
        }
        // What holds the site's value — `make() or …`, `Store{ names: List() }`,
        // `Box(Node{ … })` — places it: a value's owned parts live where it lives. So does
        // the `switch` or `if` it is the value of (T-0334).
        let held = self.holder(e);
        let (top, block) = self.valued_by(held, block);
        // An arm's value is made on that arm's path only, so it is never stored as surely
        // as an argument is.
        let arm = top != held;
        match self.up.get(&top) {
            Some(Up::Stmt(s)) => match &self.body.stmt(*s).kind {
                hir::StmtKind::Let { local: Some(x), init: Some(init) } if *init == top => {
                    let local = self.body.local(*x);
                    if local.ty != *self.body.ty(top) {
                        let ty = dz_check::type_name(self.res, &local.ty);
                        return Err((format!("kept as `{ty}`"), Some(local.span)));
                    }
                    let block = self.stmt_block.get(s).copied().unwrap_or(block);
                    // Where in `x` the site is, so only what is lent there sends it on
                    // (T-0529). An arm's value is the whole of what `top` gives.
                    *self.site_under.borrow_mut() = Some(self.fields_within(e, held));
                    self.kept_in(self.escape_of(*x, 0), block, top)
                }
                hir::StmtKind::Let { .. } => Err(("not kept by `let`".to_owned(), None)),
                // `let (name, tree) = parser.statement() or …`: each part is a `let` of its
                // own, and the tuple goes where they all do (T-0146).
                hir::StmtKind::LetTuple { locals, init } if *init == top => {
                    let block = self.stmt_block.get(s).copied().unwrap_or(block);
                    let locals: Vec<LocalId> = locals.iter().flatten().copied().collect();
                    self.kept_in(self.escape_of_all(&locals, 0), block, top)
                }
                hir::StmtKind::Assign { target, value, op, .. } if *value == top => {
                    // A constructor or a `copy` building a field of the value it makes:
                    // where that value is placed (round 3, T-0140).
                    let ctor =
                        matches!(self.body.owner, BodyOwner::Ctor { .. } | BodyOwner::Copy(_));
                    if ctor
                        && self.returns_result
                        && *op == hir::AssignOp::Assign
                        && self_field(self.body, *target)
                    {
                        return Ok(Target::Result);
                    }
                    let name = place_name(self.res, self.body, Some(self.table), *target);
                    // A whole local of the body: the value lives where the local does, as
                    // a `let`'s would. On every pass of a loop the local outlives only when
                    // the local grows from itself, so nothing a pass makes dies (T-0146).
                    if let (Some(y), hir::AssignOp::Assign) = (self.assigned_local(*target), op) {
                        let outer = self.declared_in(y).unwrap_or(self.body.root);
                        let grows = crate::storing::grown_by(self.body, self.table, self.res, top)
                            == Some(y);
                        if grows || self.loop_between(block, outer) == Some(false) {
                            return match self.escape_of(y, 1) {
                                Escape::Stays => Ok(Target::Block(outer)),
                                other => self.kept_in(other, block, top),
                            };
                        }
                        if matches!(self.escape_of(y, 1), Escape::Stays) {
                            if let Some(target) = self.in_turn(y) {
                                return Ok(target);
                            }
                        }
                    }
                    // A field of a local of the body, reached through fields and parts by
                    // value: the value lives where the local does, under the same rule.
                    // Outside a loop the local outlives, it is assigned at most once in
                    // the local's life, so what it replaces stays only that long.
                    if let (Some(y), hir::AssignOp::Assign) = (self.field_root(*target), op) {
                        let outer = self.declared_in(y).unwrap_or(self.body.root);
                        if self.loop_between(block, outer) == Some(false) {
                            return match self.escape_of(y, 1) {
                                Escape::Stays => Ok(Target::Block(outer)),
                                other => self.kept_in(other, block, top),
                            };
                        }
                    }
                    let why = if self.in_loop(block) {
                        format!("assigned to `{name}` on every pass of a loop")
                    } else {
                        format!("assigned to `{name}`, which is not a local of this body nor a field of one")
                    };
                    Err((why, Some(self.body.stmt(*s).span)))
                }
                _ => self.temporary(top, block, arm),
            },
            _ => self.temporary(top, block, arm),
        }
    }

    /// Whether the copy `e` makes is taken by value where the proposer and the region
    /// check both follow a value (T-0140): a `let`'s value, an argument, a part of a struct
    /// or union literal, a tuple or an array, what is returned (a local returned is moved,
    /// never copied), or, in a `copy`, what is assigned to a field of `self`.
    pub(super) fn copied_by_value(&self, e: ExprId) -> bool {
        // The value of a block, `default { name.clone() }`, is taken where the `switch` or
        // `if` it is the value of is (T-0334).
        let (top, _) =
            self.valued_by(e, self.expr_block.get(&e).copied().unwrap_or(self.body.root));
        if top != e {
            return self.copied_by_value(top);
        }
        match self.up.get(&e) {
            Some(Up::Stmt(s)) => match self.body.stmt(*s).kind {
                hir::StmtKind::Let { init: Some(init), .. } => init == e,
                // `kept = other.clone()`: a value assigned to a local lives where the local
                // lives, a copy as much as a call's result (spec §14.6, T-0604).
                hir::StmtKind::Assign { target, value, op: hir::AssignOp::Assign, .. } => {
                    value == e
                        && (matches!(self.body.expr(target).kind, hir::ExprKind::Local(_))
                            || matches!(self.body.owner, BodyOwner::Copy(_))
                                && self_field(self.body, target))
                }
                _ => false,
            },
            Some(Up::Expr(p)) => match &self.body.expr(*p).kind {
                hir::ExprKind::StructLit { .. }
                | hir::ExprKind::UnionVariant { .. }
                | hir::ExprKind::Tuple(_)
                | hir::ExprKind::ArrayLit(_) => true,
                hir::ExprKind::Call { args, .. } => args.contains(&e),
                // `return x` moves `x`; `return x.clone()` copies it (T-0895).
                hir::ExprKind::Return(Some(_)) => {
                    self.body.is_clone(e)
                        || !matches!(self.body.expr(e).kind, hir::ExprKind::Local(_))
                }
                _ => false,
            },
            Some(Up::BaseInit) | None => false,
        }
    }

    /// When `e` is the text a `format!` builds, the macro's own expression and the block it
    /// sits in, which place the text as they would any value ([`formatted_by`]).
    fn formatted_text(&self, e: ExprId, block: BlockId) -> Option<(ExprId, BlockId)> {
        let (Kind::Lambda, _, Some(by)) = *self.blocks.get(&block)? else { return None };
        (formatted_by(self.body, e)? == by).then_some((by, *self.expr_block.get(&by)?))
    }

    /// The block value `top`, made in `block`, is: the `switch`, `if`, `or` or plain block
    /// whose last statement it is, and the block that one is in, followed out through as
    /// many as are nested and through what holds each ([`Self::holder`]). The value is
    /// moved out of its block whole, so it lives where the expression it is the value of
    /// does (T-0334). A formatting macro's body is not followed: [`Self::formatted_text`]
    /// places its text.
    pub(super) fn valued_by(&self, mut top: ExprId, mut block: BlockId) -> (ExprId, BlockId) {
        while let Some(Up::Stmt(s)) = self.up.get(&top) {
            if !matches!(self.body.stmt(*s).kind, hir::StmtKind::Expr(x) if x == top)
                || !self.is_tail_value(*s)
            {
                break;
            }
            let Some(b) = self.stmt_block.get(s) else { break };
            let Some(&(kind, _, Some(by))) = self.blocks.get(b) else { break };
            let Some(&outer) = self.expr_block.get(&by) else { break };
            if kind == Kind::Lambda {
                break;
            }
            (top, block) = (self.holder(by), outer);
        }
        (top, block)
    }

    /// A value no `let` keeps: placed when it is what the body returns, or what a method
    /// stores into a container (T-0145). `block` is where it is made. `format!`'s text
    /// comes here as the macro's value, which is the text itself, moved out of the macro:
    /// stored at once, it is stored directly (T-0149).
    ///
    /// One that only stays — a receiver, an argument a callee does not keep, a value the
    /// statement drops — goes in the region of `block`, which holds it until the block ends
    /// rather than the statement (T-0334): in a loop, that is a pass's region, so a pass's
    /// temporaries die with it. A `while` condition runs on every pass but outside the
    /// pass's block, so what it makes keeps the heap. `arm` when `e` is the value of a
    /// `switch` or `if` that an arm's value was followed out to ([`Self::valued_by`]).
    pub(super) fn temporary(&self, e: ExprId, block: BlockId, arm: bool) -> Proposal {
        // The value `e` makes, a copy site's included.
        match self.fate_as(e, 0, false) {
            Escape::Returned => Ok(Target::Result),
            Escape::Into { container, direct, kept, call, arg } => {
                let arena = self.arena_target(container, call, arg, block, e);
                self.or_arena(arena, self.stored_target(container, block, direct && !arm, kept))
            }
            Escape::IntoHome { recv, input, via, direct } => {
                self.home_target(recv, input, via, direct && !arm)
            }
            Escape::Held(y) => self.held_target(y, block, e),
            Escape::Temporary(at) => self.block_value_target(at, block),
            Escape::Leaves(found) => Err(found),
            Escape::Stays => match self.statement_of(e) {
                Some(s) if matches!(self.body.stmt(s).kind, hir::StmtKind::While { .. }) => {
                    let at = Some(self.body.stmt(s).span);
                    Err(("made by a `while` condition, on every pass".to_owned(), at))
                }
                _ if self.lent_in_statement(e) => self.lent_from_branch(e, block),
                _ => Ok(Target::Block(block)),
            },
        }
    }

    /// Whether `e`, or what a call makes of it, is lent with a written `&` or as a slice before its
    /// statement ends: it then lives to the end of the block that statement is in (spec §6.5).
    fn lent_in_statement(&self, mut e: ExprId) -> bool {
        while let Some(Up::Expr(p)) = self.up.get(&e) {
            if matches!(
                self.body.expr(*p).kind,
                hir::ExprKind::Ref { temporary: false, .. } | hir::ExprKind::SliceRange { .. }
            ) {
                return true;
            }
            e = *p;
        }
        false
    }

    /// Where a lent value made in `block` goes. The last line of a block whose value is used is no
    /// statement of its own, but part of the one the block is in, so in
    /// `let v = if c { look(&make()) } else { 0 }` what is lent outlives the branch, and its region
    /// is of the block the `let` is in (T-0986).
    fn lent_from_branch(&self, mut e: ExprId, mut block: BlockId) -> Proposal {
        while let Some(s) = self.statement_of(e) {
            if matches!(self.body.stmt(s).kind, hir::StmtKind::While { .. }) {
                let at = Some(self.body.stmt(s).span);
                return Err(("made by a `while` condition, on every pass".to_owned(), at));
            }
            if !self.is_tail_value(s) {
                break;
            }
            let Some(&(_, _, Some(by))) = self.stmt_block.get(&s).and_then(|b| self.blocks.get(b))
            else {
                break;
            };
            let Some(&outer) = self.expr_block.get(&by) else { break };
            (e, block) = (by, outer);
        }
        Ok(Target::Block(block))
    }
}
