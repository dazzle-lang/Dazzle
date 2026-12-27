//! A call's arguments: their order, what each may write, and what is held until the call.

use super::*;

impl<'g, 'a> Lower<'g, 'a> {
    /// The arguments of a call, in order: each evaluated before the next lifts anything.
    pub(super) fn args_in_order(&mut self, args: &[ExprId]) -> Vec<Expr> {
        self.args_before(args, false)
    }

    /// [`Self::args_in_order`], where `calls_follow` says that what the caller puts after them
    /// calls something, a default left out: each argument is then complete before it (spec
    /// §7.2, T-0948).
    pub(super) fn args_before(&mut self, args: &[ExprId], calls_follow: bool) -> Vec<Expr> {
        // A call that passes some by name runs them as they are written, and passes them in
        // the order of its parameters (spec §7.2).
        if let Some(order) = self.run_order(args) {
            let ran: Vec<ExprId> = order.iter().map(|&k| args[k as usize]).collect();
            let vals = self.args_as_listed(&ran, calls_follow);
            let mut out: Vec<Option<Expr>> = vec![None; args.len()];
            for (&k, v) in order.iter().zip(vals) {
                out[k as usize] = Some(v);
            }
            return out.into_iter().map(|v| v.unwrap_or(Expr::raw("0"))).collect();
        }
        self.args_as_listed(args, calls_follow)
    }

    /// The order a call's arguments `args`, or the values given in a literal, run in, where it
    /// is not the order they are held in ([`hir::Body::arg_orders`]): found by the call or the
    /// literal made of exactly these.
    pub(super) fn run_order(&self, args: &[ExprId]) -> Option<Vec<u32>> {
        if args.is_empty() {
            return None;
        }
        let (_, order) =
            self.body.arg_orders.iter().find(|(c, _)| match &self.body.expr(*c).kind {
                ExprKind::Call { args: a, .. } => a == args,
                ExprKind::StructLit { fields, .. }
                | ExprKind::UnionVariant { payload: fields, .. } => {
                    fields.iter().flatten().eq(args)
                }
                _ => false,
            })?;
        (order.len() == args.len()).then(|| order.clone())
    }

    /// `args` evaluated in the order they are listed.
    fn args_as_listed(&mut self, args: &[ExprId], calls_follow: bool) -> Vec<Expr> {
        // A pack's spread and copies are entries of their own (spec §8.7).
        let items = self.flat_items(args);
        let tys: Vec<Ty> = items.iter().map(|it| self.item_ty(it)).collect();
        // The last entry that may leave, `make(2) or return`, itself or within a call of its
        // own: a value an earlier one makes, or moved out of its place, is not yet anyone's,
        // so the way out must drop it (spec §6.4).
        let last_leaving = items
            .iter()
            .rposition(|it| matches!(*it, ArgItem::Expr(a) if may_leave(self.body, a)))
            .unwrap_or(0);
        let mut held_for_exit: Vec<String> = Vec::new();
        let mut spread_bases: HashMap<ExprId, (Expr, bool)> = HashMap::new();
        let mut vals: Vec<Expr> = Vec::new();
        for (i, item) in items.iter().enumerate() {
            let before = self.out.last().map_or(0, Vec::len);
            let v = match *item {
                ArgItem::Elem { spread, index } => {
                    let (base, through) = match spread_bases.get(&spread) {
                        Some(b) => b.clone(),
                        None => {
                            let place = self.spread_place(spread);
                            let pty = self.ty(place).clone();
                            let through = matches!(pty, Ty::Ref { .. } | Ty::Ptr { .. });
                            let b = self.expr(place);
                            let b = if b.is_simple() || is_lvalue(&b) {
                                b
                            } else {
                                self.temp_of(&pty, b)
                            };
                            spread_bases.insert(spread, (b.clone(), through));
                            (b, through)
                        }
                    };
                    let elem = if through {
                        base.arrow(format!("v{index}"))
                    } else {
                        base.field(format!("v{index}"))
                    };
                    // An element that is dropped is moved out, which leaves its place
                    // empty (spec §6.4, §8.7): the tuple's own drop then finds nothing.
                    let ety = self.item_ty(item);
                    if self.g.drop_glue(&ety).is_some() && is_lvalue(&elem) {
                        let t = self.temp_of(&ety, elem.clone());
                        let c = self.g.c_ty(&ety);
                        self.reset(elem, &ety, &c);
                        let ArgItem::Elem { spread, index } = *item else { unreachable!() };
                        if let Some((l, mut path)) =
                            moved_path(self.body, self.spread_place(spread))
                        {
                            path.push(index);
                            self.clear_flag(l, &path);
                        }
                        t
                    } else {
                        elem
                    }
                }
                ArgItem::Expr(a) if self.is_control(a) => match self.sliced_branch(a) {
                    Some(v) => v,
                    None => {
                        let c = self.g.c_ty(self.ty(a));
                        let name = self.fresh("t");
                        self.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
                        let at = self.ty(a).clone();
                        self.value_into(a, Dest::Var(name.clone(), at));
                        Expr::raw(name)
                    }
                },
                ArgItem::Expr(a) => {
                    let v = self.expr(a);
                    // A union's literal passed by value is built in a local, member by
                    // member, as `union_stores` says why: a list's `push(Token::Number{..})`.
                    if union_stores(&Expr::raw("dz_probe"), &v).is_some() {
                        let at = self.ty(a).clone();
                        self.temp_of(&at, v)
                    } else {
                        v
                    }
                }
            };
            // A value with a drop, before an entry that may leave: held in a local the way out
            // drops, until the list takes it.
            let v = if i < last_leaving && self.hands_over(item) {
                self.hold_for_exit(v, &tys[i], &mut held_for_exit)
            } else {
                v
            };
            let lifted = self.out.last().map_or(0, Vec::len) > before;
            if lifted && !vals.is_empty() {
                // Something before this argument may read what its lifted work changes: the
                // earlier arguments are put in locals first, above that work.
                let mut lifted_stmts: Vec<Stmt> =
                    self.out.last_mut().unwrap().drain(before..).collect();
                for (i, earlier) in vals.iter_mut().enumerate() {
                    // A plain local is read where the call is, after that work, so one the
                    // work may write is put in a local too (T-0947).
                    let written = |l: &mut Self| {
                        !is_constant(earlier)
                            && item_expr(&items[i]).is_some_and(|e| names_place(l.body, e))
                            && l.may_be_written(&items[i..], &tys[i])
                    };
                    if !earlier.is_simple() || written(self) {
                        let ety = tys[i].clone();
                        if self.views_in_place(item_expr(&items[i]), earlier) {
                            *earlier = self.pointer_temp(&ety, earlier.clone()).deref();
                            continue;
                        }
                        let c = self.g.c_ty(&ety);
                        let name = self.fresh("a");
                        self.push(Stmt::Decl {
                            ty: c,
                            name: name.clone(),
                            init: Some(earlier.clone()),
                        });
                        *earlier = Expr::raw(name);
                    }
                }
                self.out.last_mut().unwrap().append(&mut lifted_stmts);
            }
            vals.push(v);
        }
        // C leaves the order of a call's arguments and an operator's operands open, and TCC
        // and gcc take them right to left: an argument with a call in it, before a later one
        // with a call, is evaluated into a local first, so they run left to right.
        // A value read from memory is held too (`pair(x, bump(&mut x))` reads `x` first), when
        // it is a number or a pointer, which a copy cannot change the meaning of; any other plain
        // value, an array or a struct, where a later argument may write it, and one made of such
        // reads, `K{ n: x }`, the same.
        let last = match calls_follow {
            true => Some(vals.len()),
            // The last call itself is one of them, where a plain value after it reads what
            // a call may write: C may read `n` before `bump` runs in `pair(bump(&mut n), n)`
            // (T-0946).
            false => vals.iter().rposition(Expr::has_call).map(|last| {
                let after = last + 1..vals.len();
                let reads = after.into_iter().any(|i| {
                    !is_constant(&vals[i]) && self.reads_what_is_written(&items[i], &items[..=last])
                });
                last + usize::from(reads)
            }),
        };
        if let Some(last) = last {
            for i in 0..last {
                let scalar = matches!(
                    tys[i],
                    Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. }
                );
                let held = vals[i].has_call()
                    || (scalar && !is_constant(&vals[i]))
                    || (!scalar
                        && is_lvalue(&vals[i])
                        && (self.may_be_written(&items[i..], &tys[i])
                            || (calls_follow && self.default_may_write(&items[i], &tys[i]))))
                    || (!scalar
                        && !is_lvalue(&vals[i])
                        && !is_constant(&vals[i])
                        && self.reads_what_is_written_after(i, &items, calls_follow));
                if held {
                    let ty = tys[i].clone();
                    let v = std::mem::replace(&mut vals[i], Expr::raw("0"));
                    vals[i] = if self.views_in_place(item_expr(&items[i]), &v) {
                        self.pointer_temp(&ty, v).deref()
                    } else {
                        self.hold(v, &ty)
                    };
                }
            }
        }
        // Taken by the list now: nothing drops them but what they went into.
        if !held_for_exit.is_empty() {
            self.stmt_drops.retain(|(p, _)| !held_for_exit.contains(&p.text()));
        }
        vals
    }

    /// A formatting macro is given a reference to each place it writes, though it evaluates its
    /// arguments as a call does (spec §12.9): `println!("{} {}", n, inc(&mut n))` writes `n` as it
    /// was. One of plain data that a later argument may write is copied where it stands (T-0927).
    /// Any other value is given as a reference, as a call that reads it is.
    pub(super) fn copy_formatted(&mut self, args: &[ExprId]) {
        for (i, a) in args.iter().enumerate() {
            let ExprKind::Ref { place, temporary: true, .. } = self.body.expr(*a).kind else {
                continue;
            };
            let ty = self.ty(place).clone();
            let mut items = vec![ArgItem::Expr(place)];
            items.extend(args[i + 1..].iter().map(|e| ArgItem::Expr(*e)));
            if self.may_be_written(&items, &ty) {
                self.formatted_copies.insert(*a);
            }
        }
    }

    /// Whether running the rest of `items` may write what the first of them, of type `ty`, reads
    /// from memory: `by_value(xs, bump(&mut xs))` is given `xs` as it was before `bump` (spec
    /// §7.2, T-0773). Asked of plain values only: any other is moved, which leaves its place.
    pub(super) fn may_be_written(&mut self, items: &[ArgItem], ty: &Ty) -> bool {
        let Some(first) = item_expr(&items[0]) else { return false };
        if self.g.drop_glue(ty).is_some() {
            return false;
        }
        if matches!(self.body.expr(first).kind, ExprKind::Const(_)) {
            return false;
        }
        let own = self.own_place(first);
        if own.is_some_and(|l| !self.is_lent(l)) {
            return false;
        }
        let mut later = items[1..].iter().filter_map(item_expr);
        later.any(|e| self.has_writer(e, own.is_none()))
    }

    /// The local of this body `place` is, or is a part of. A method's `self` is its caller's,
    /// as what a reference names is.
    fn own_place(&self, place: ExprId) -> Option<LocalId> {
        own_local(self.body, place).filter(|l| Some(*l) != self.self_ptr)
    }

    /// Whether anything in the body may write `local` from within an expression: it is lent
    /// `&mut`, a closure that writes it included, or assigned, which a block's statements do.
    fn is_lent(&mut self, local: LocalId) -> bool {
        if self.lent.is_none() {
            let body = self.body;
            let lent = body.exprs.iter().filter_map(|e| match &e.kind {
                ExprKind::Ref { mutable: true, place, .. } => own_local(body, *place),
                ExprKind::Call { callee, .. } => own_local(body, self.writes_receiver(callee)?),
                _ => None,
            });
            let assigned = body.stmts.iter().filter_map(|s| match &s.kind {
                hir::StmtKind::Assign { target, .. } => own_local(body, *target),
                _ => None,
            });
            self.lent = Some(lent.chain(assigned).collect());
        }
        self.lent.as_ref().is_some_and(|all| all.contains(&local))
    }

    /// Whether `item` reads a place that running `earlier` may write.
    fn reads_what_is_written(&mut self, item: &ArgItem, earlier: &[ArgItem]) -> bool {
        let writer = |l: &Self, anywhere: bool| {
            earlier.iter().filter_map(item_expr).any(|e| l.has_writer(e, anywhere))
        };
        let Some(e) = item_expr(item) else { return writer(self, true) };
        let mut places = Vec::new();
        read_places(self.body, e, &mut places);
        places.into_iter().any(|place| match self.own_place(place) {
            Some(l) => self.is_lent(l) && writer(self, false),
            None => writer(self, true),
        })
    }

    /// Whether `items[i]`, a value made of others, `K{ n: x }` or `(x, 1)`, reads a place an
    /// item after it may write, or, where a default left out runs after them all, one a default
    /// may (T-1220).
    fn reads_what_is_written_after(
        &mut self,
        i: usize,
        items: &[ArgItem],
        calls_follow: bool,
    ) -> bool {
        if self.reads_what_is_written(&items[i], &items[i + 1..]) {
            return true;
        }
        let Some(e) = item_expr(&items[i]).filter(|_| calls_follow) else { return false };
        let mut places = Vec::new();
        read_places(self.body, e, &mut places);
        places.into_iter().any(|p| self.own_place(p).is_none())
    }

    /// Whether a parameter's default, which sees nothing of this body's, may write the plain
    /// value `item` names: one that is no local's own, a static or what a reference names.
    fn default_may_write(&mut self, item: &ArgItem, ty: &Ty) -> bool {
        self.g.drop_glue(ty).is_none()
            && item_expr(item).is_none_or(|e| self.own_place(e).is_none())
    }

    /// The receiver of a call of a `&mut self` method.
    pub(super) fn writes_receiver(&self, callee: &hir::Callee) -> Option<ExprId> {
        let (hir::Callee::Method { recv, owner, name, .. }
        | hir::Callee::BaseMethod { recv, owner, name }) = callee
        else {
            return None;
        };
        let sig = self.g.table.methods_sig(*owner).and_then(|s| s.methods.get(name));
        sig.is_none_or(|s| s.takes_self == Some(true)).then_some(*recv)
    }

    /// Whether a call in `e` may write memory its caller sees: one of a `&mut self` method, one
    /// given a `&mut`, a pointer or a function, or, `anywhere`, one of the program's, which may write a static or go through
    /// an `Rc`.
    fn has_writer(&self, e: ExprId, anywhere: bool) -> bool {
        self.has_writer_of(e, anywhere, None)
    }

    /// [`Self::has_writer`], not counting a method of `std`'s called on a field beside `place`,
    /// which writes no more than its `self`: `keep(inner.get())` leaves `keep` as it was.
    pub(super) fn has_writer_of(&self, e: ExprId, anywhere: bool, place: Option<ExprId>) -> bool {
        let kind = &self.body.expr(e).kind;
        if let ExprKind::Call { callee, args } = kind {
            let owner = match callee {
                hir::Callee::Fn { sym, .. } => Some(*sym),
                hir::Callee::Method { owner, .. }
                | hir::Callee::BaseMethod { owner, .. }
                | hir::Callee::Assoc { owner, .. }
                | hir::Callee::TraitFn { trait_sym: owner, .. }
                | hir::Callee::Ctor { owner, .. } => Some(*owner),
                hir::Callee::Value(_) => None,
            };
            let of_program = owner.is_none_or(|s| {
                let file = self.g.map.try_get(self.g.res.symbol(s).file);
                file.is_none_or(|f| {
                    !f.path().starts_with("<std>")
                        && f.path().extension().is_some_and(|x| x == "dz")
                })
            });
            let hands_over = |a: &ExprId| {
                let ty = self.ty(*a);
                matches!(ty.peeled_refs(), Ty::Slice { mutable: true, .. })
                    || matches!(
                        ty,
                        Ty::Ref { mutable: true, .. }
                            | Ty::Ptr { .. }
                            | Ty::OwnPtr { .. }
                            | Ty::Fn { .. }
                    )
            };
            if owner.is_none()
                || (anywhere && of_program)
                || self
                    .writes_receiver(callee)
                    .is_some_and(|r| of_program || !place.is_some_and(|p| self.beside(p, r)))
                || args.iter().any(hands_over)
            {
                return true;
            }
        }
        let mut found = false;
        let looked = hir::remap_children(kind, &mut |c| {
            found = found || self.has_writer_of(c, anywhere, place);
            c
        });
        found || looked.is_none()
    }

    /// Whether `a` and `b` are two fields of one local, or of what it refers to.
    fn beside(&self, a: ExprId, b: ExprId) -> bool {
        let field = |e: ExprId| match self.body.expr(e).kind {
            ExprKind::Field { base, index } => match self.body.expr(base).kind {
                ExprKind::Local(l) => Some((l, index)),
                _ => None,
            },
            _ => None,
        };
        matches!((field(a), field(b)), (Some((x, i)), Some((y, j))) if x == y && i != j)
    }

    /// `v`, the value of `e` of type `ty`, which is evaluated before `args`, whose own values are
    /// `vals` and whose work begins at `mark` of the statements: in a local above that work where
    /// both call something, or where they may write what `e` reads. `n.max(set(&mut n, 9))` asks
    /// `n` as it was (spec §7.2, T-1395).
    pub(super) fn before_args(
        &mut self,
        v: Expr,
        e: ExprId,
        ty: &Ty,
        mark: usize,
        args: &[ExprId],
        vals: &[Expr],
    ) -> Expr {
        let lifted = self.out.last().map_or(0, Vec::len) > mark;
        if !lifted && !vals.iter().any(Expr::has_call) {
            return v;
        }
        let mut items = vec![ArgItem::Expr(e)];
        items.extend(args.iter().map(|a| ArgItem::Expr(*a)));
        let written = !is_constant(&v)
            && self.may_be_written(&items, ty)
            && args.iter().any(|a| self.has_writer_of(*a, true, Some(e)));
        // Of two calls the order shows only where one may do more than answer.
        let ordered = v.has_call()
            && (lifted || items.iter().filter_map(item_expr).any(|x| self.has_writer(x, true)));
        if !ordered && !written {
            return v;
        }
        let work: Vec<Stmt> = self.out.last_mut().unwrap().drain(mark..).collect();
        let v = self.hold(v, ty);
        self.out.last_mut().unwrap().extend(work);
        v
    }

    /// `v`, a value of type `ty` on its way to what will own it, in a local that a way out
    /// taken before then drops. Whoever takes it unlists it again, by its place in `held`.
    fn hold_for_exit(&mut self, v: Expr, ty: &Ty, held: &mut Vec<String>) -> Expr {
        let Some(glue) = self.g.drop_glue(ty) else { return v };
        let t = if is_lvalue(&v) { v } else { self.temp_of(ty, v) };
        held.push(t.clone().addr().text());
        self.stmt_drops.push((t.clone().addr(), glue));
        t
    }

    /// Whether `item`'s value is no place's: made here, copied, or moved out of its place,
    /// which is left empty. A place only read is dropped by its scope instead.
    fn hands_over(&self, item: &ArgItem) -> bool {
        match *item {
            ArgItem::Expr(e) => self.body.is_clone(e) || !names_place(self.body, e),
            // Moved out of the tuple it is spread from, when it is dropped.
            ArgItem::Elem { .. } => true,
        }
    }

    /// The entries `args` stand for: a pack's copies each, and a spread's elements each, as
    /// monomorphization left them (spec §8.7).
    pub(super) fn flat_items(&self, args: &[ExprId]) -> Vec<ArgItem> {
        let mut out = Vec::new();
        for &a in args {
            self.flat_into(a, &mut out);
        }
        out
    }

    fn flat_into(&self, a: ExprId, out: &mut Vec<ArgItem>) {
        match &self.body.expr(a).kind {
            ExprKind::Expanded(copies) => {
                for &c in copies {
                    self.flat_into(c, out);
                }
            }
            ExprKind::Spread { from, to, .. } => {
                let n = self.spread_parts(a).len();
                let (lo, hi) = (from.index(n), to.index(n).max(from.index(n)));
                out.extend((lo..hi).map(|index| ArgItem::Elem { spread: a, index }));
            }
            ExprKind::SpreadRest { of, from, to } => {
                let n = self.spread_parts(*of).len();
                let (lo, hi) = (from.index(n), to.index(n).max(from.index(n)));
                out.extend((lo..hi).map(|index| ArgItem::Elem { spread: *of, index }));
            }
            _ => out.push(ArgItem::Expr(a)),
        }
    }

    /// The tuple place a spread reads its elements from.
    pub(super) fn spread_place(&self, spread: ExprId) -> ExprId {
        let ExprKind::Spread { base, .. } = self.body.expr(spread).kind else { return spread };
        match self.body.expr(base).kind {
            ExprKind::Move(p) => p,
            _ => base,
        }
    }

    pub(super) fn spread_parts(&self, spread: ExprId) -> Vec<Ty> {
        match self.ty(self.spread_place(spread)).peeled_refs() {
            Ty::Tuple(parts) => parts.clone(),
            _ => Vec::new(),
        }
    }

    pub(super) fn item_ty(&self, item: &ArgItem) -> Ty {
        match *item {
            ArgItem::Expr(e) => self.ty(e).clone(),
            ArgItem::Elem { spread, index } => {
                self.spread_parts(spread).get(index).cloned().unwrap_or(Ty::Error)
            }
        }
    }

    /// The type of each entry `args` stand for, as `args_in_order` lowers them.
    pub(super) fn flat_tys(&self, args: &[ExprId]) -> Vec<Ty> {
        self.flat_items(args).iter().map(|it| self.item_ty(it)).collect()
    }

    /// `v`, of type `ty`, in a local of its own. A reference read as the value it refers
    /// to (`*index_mut(…)`) keeps the pointer and reads through it.
    pub(super) fn hold(&mut self, v: Expr, ty: &Ty) -> Expr {
        match v {
            Expr::Deref(inner) if matches!(ty, Ty::Ref { .. }) && !lends_view(ty) => {
                self.temp_of(ty, *inner).deref()
            }
            v => self.temp_of(ty, v),
        }
    }

    /// `&v` for `v`, the value of `e`, which is no place: it lives to the end of the block
    /// the statement is in (spec §6.5, T-0138), as `&5` does. Made on a branch, it is built
    /// only if the branch runs, and dropped at the block's end only if it was.
    pub(super) fn held(&mut self, e: ExprId, v: Expr) -> Expr {
        let ty = self.ty(e).clone();
        self.held_value(&ty, v)
    }

    /// [`Self::held`] of `v`, a `ty`.
    pub(super) fn held_value(&mut self, ty: &Ty, v: Expr) -> Expr {
        let c = self.g.c_ty(ty);
        let name = self.fresh("held");
        let glue = self.g.drop_glue(ty);
        let depth = self.stmt_out_depth.clamp(1, self.out.len());
        let scope = self.stmt_scope_depth.clamp(1, self.scopes.len().max(1)) - 1;
        if depth == self.out.len() {
            self.push(Stmt::Decl { ty: c, name: name.clone(), init: Some(v) });
            if let (Some(glue), Some(sc)) = (glue, self.scopes.get_mut(scope)) {
                sc.drops.push((Expr::raw(name.clone()).addr(), glue));
            }
            return Expr::raw(name).addr();
        }
        self.built_at(name.clone(), ty, v, depth - 1, scope);
        Expr::raw(name).addr()
    }

    /// The name of a local of type `ty`, built from `v` here and dropped, where it was built, with
    /// the scope numbered `scope`, which is around the statements being lowered.
    pub(super) fn built_there(&mut self, ty: &Ty, v: Expr, hint: &str, scope: usize) -> String {
        let name = self.fresh(hint);
        let list = self.scopes.get(scope).map_or(0, |s| s.at.saturating_sub(1));
        self.built_at(name.clone(), ty, v, list, scope);
        name
    }

    /// Declares `name` in the statement list numbered `list`, builds it here from `v`, and has
    /// the scope numbered `scope` drop it if it was built.
    fn built_at(&mut self, name: String, ty: &Ty, v: Expr, list: usize, scope: usize) {
        let c = self.g.c_ty(ty);
        let glue = self.g.drop_glue(ty);
        let flag = format!("{name}_built");
        let outer = &mut self.out[list];
        outer.push(Stmt::Decl { ty: c, name: name.clone(), init: None });
        if glue.is_some() {
            outer.push(Stmt::Decl {
                ty: "bool".into(),
                name: flag.clone(),
                init: Some(Expr::raw("false")),
            });
        }
        self.put_in(ty, Expr::raw(name.clone()), v);
        if let Some(glue) = glue {
            self.push(Stmt::Assign {
                place: Expr::raw(flag.clone()),
                op: "=",
                value: Expr::raw("true"),
            });
            if let Some(sc) = self.scopes.get_mut(scope) {
                sc.drops.push((Expr::raw(name).addr(), format!("{HELD}{flag}{HELD_GLUE}{glue}")));
            }
        }
    }

    /// `e` as a place: something whose address can be taken. A value that is no place is
    /// a temporary, dropped as the statement ends (spec §6.5). Which it is comes from the
    /// HIR, not the C's shape: `if`, `switch`, `or` and `format!` write their value into
    /// a fresh local, a name like any place's, and were never dropped (T-0389).
    pub(super) fn place(&mut self, e: ExprId) -> Expr {
        let v = self.expr(e);
        self.unowned(e, v)
    }

    /// `v`, the value of `e`, where whoever asked only reads it: a place is left as it is, and
    /// a value made here, which nobody owns, is put in a temporary the statement drops. The one
    /// answer to whether an expression made a value nobody owns: a receiver, the right side of
    /// a comparison, what `.clone()` copies, an `if let &x` and a `switch` each had their own,
    /// and some never dropped it (T-0808).
    pub(super) fn unowned(&mut self, e: ExprId, v: Expr) -> Expr {
        let held = names_place(self.body, e) || self.held_roots.contains_key(&e);
        if is_lvalue(&v) && held {
            return v;
        }
        let ty = self.ty(e).clone();
        let t = if is_lvalue(&v) { v } else { self.temp_of(&ty, v) };
        if let Some(glue) = self.g.drop_glue(&ty) {
            self.stmt_drops.push((t.clone().addr(), glue));
        }
        t
    }

    /// `v`, the value of argument `item`, as a parameter of type `to` takes it. One given by
    /// value where a reference is wanted, `a == make()` calling `eq(&self, rhs: &Self)`, is
    /// only lent: the statement drops it.
    pub(super) fn coerce_arg(&mut self, item: Option<ExprId>, v: Expr, from: &Ty, to: &Ty) -> Expr {
        let lent = matches!(to, Ty::Ref { .. }) && !matches!(from, Ty::Ref { .. });
        let v = match item {
            Some(e) if lent && self.g.drop_glue(from).is_some() => self.unowned(e, v),
            _ => v,
        };
        self.coerce(v, from, to)
    }

    /// The value of `part`, at `path` of the value `root` makes, moved out of it (spec §6.4):
    /// the rest is dropped as the statement ends, and the part is whoever takes it to drop.
    pub(super) fn take_part(&mut self, root: ExprId, part: ExprId, path: &[usize]) -> Expr {
        let (rty, pty) = (self.ty(root).clone(), self.ty(part).clone());
        let v = self.expr(root);
        let whole = if is_lvalue(&v) { v } else { self.temp_of(&rty, v) };
        // `part` is read from the temporary just made, not from another of its own.
        self.held_roots.insert(root, whole.clone());
        let at = self.expr(part);
        self.held_roots.remove(&root);
        let taken = self.temp_of(&pty, at.clone());
        let mut rest = Vec::new();
        if !self.drops_beside(whole, &rty, path, &mut rest) {
            let c = self.g.c_ty(&pty);
            self.reset(at, &pty, &c);
        }
        // They run last first (`flush_stmt_drops`).
        self.stmt_drops.extend(rest.into_iter().rev());
        taken
    }

    /// The drops of all of `place`, a `ty`, but the part at `path`, in the order the type's
    /// own drop runs them. Whether the part was left out: a type that is only dropped whole
    /// is, and the part has to be reset for it.
    fn drops_beside(
        &mut self,
        place: Expr,
        ty: &Ty,
        path: &[usize],
        out: &mut Vec<(Expr, String)>,
    ) -> bool {
        let Some((&first, deeper)) = path.split_first() else { return true };
        let Some(order) = self.g.drop_order(ty) else {
            if let Some(glue) = self.g.drop_glue(ty) {
                out.push((place.addr(), glue));
            }
            return false;
        };
        let mut left_out = true;
        for (i, name, part) in order {
            let at = place.clone().field(name);
            if i == first {
                left_out &= self.drops_beside(at, &part, deeper, out);
            } else if let Some(glue) = self.g.drop_glue(&part) {
                out.push((at.addr(), glue));
            }
        }
        left_out
    }

    /// A pointer to the value of `e`, which is of type `T` (a place, or a temporary) or of
    /// type `&T` (already a pointer).
    pub(super) fn pointer_to(&mut self, e: ExprId) -> Expr {
        match self.ty(e) {
            t @ Ty::Ref { .. } if !lends_view(t) => {
                let t = t.clone();
                let v = self.expr(e);
                self.one_reference(v, &t)
            }
            _ => self.place(e).addr(),
        }
    }

    /// `v`, a reference of type `t`, as one to the value at the end of it: the `&mut list[i]` of a
    /// list of `&mut A` is where the list keeps its reference, and a method of `A` acts on what that
    /// refers to (spec §5.2, T-1340).
    pub(super) fn one_reference(&self, v: Expr, t: &Ty) -> Expr {
        let Ty::Ref { inner, .. } = t else { return v };
        if !matches!(**inner, Ty::Ref { .. }) || lends_view(inner) {
            return v;
        }
        let read = if self.g.ref_to_ref(t) { v } else { v.deref() };
        self.one_reference(read, inner)
    }

    /// `v`, of type `t`, a slice or a text or a reference to one, as the view itself.
    pub(super) fn viewed(&self, v: Expr, t: &Ty) -> Expr {
        match t {
            Ty::Ref { .. } if lends_view(t) => v,
            Ty::Ref { inner, .. } if self.g.ref_to_ref(t) => self.viewed(v, inner),
            Ty::Ref { inner, .. } => self.viewed(v.deref(), inner),
            _ => v,
        }
    }
}
