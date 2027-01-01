//! What a value is stored in, and what a call sends where.

use super::*;

impl<'a> Cx<'a> {
    /// Whether the value `top` a `let` keeps is moved, as surely as an argument, into a call
    /// on the receiver `recv` ([`crate::storing::stored_after_let`]).
    pub(super) fn surely_stored_into(&self, top: ExprId, recv: ExprId) -> bool {
        let Some((call, i)) = crate::storing::stored_after_let(self.body, top) else {
            return false;
        };
        match &self.body.expr(call).kind {
            hir::ExprKind::Call { callee: Callee::Method { recv: r, .. }, .. } => *r == recv,
            hir::ExprKind::Call { callee: callee @ Callee::Fn { .. }, args } => {
                self.home_argument(callee, args, i).is_some_and(|(r, _)| r == recv)
            }
            _ => false,
        }
    }

    /// Whether the value `top`, which a `let` keeps, reaches `container` on every pass as
    /// surely as a value passed straight to the storing method: a later statement of the
    /// `let`'s own block moves the local into it, and nothing between them ends the pass
    /// (`break`, `continue`) or gives the local a new value, dropping this one while the
    /// region keeps its memory. A list built over several statements and then pushed,
    /// `let mut path = List(); …; paths.push(move(path))`, then goes where `paths` lives,
    /// as `paths.push(List())` would. A `return` ends every pass, so it does not count.
    pub(super) fn surely_stored(&self, top: ExprId, container: LocalId) -> bool {
        let Some((call, arg)) = crate::storing::stored_after_let(self.body, top) else {
            return false;
        };
        let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
            return false;
        };
        match callee {
            Callee::Method { recv, .. } if self.receiver_local(*recv) == Some(container) => true,
            // `keep(&mut names, name)`, `sends name to names` (T-0579).
            _ => self.sends_into(callee, args, arg) == Some(container),
        }
    }

    /// The local `target` is, when it is a whole local this body declares by value with a
    /// `let`: what an assignment's value may be followed into, as a `let`'s is.
    pub(super) fn assigned_local(&self, target: ExprId) -> Option<LocalId> {
        let hir::ExprKind::Local(y) = self.body.expr(target).kind else { return None };
        let by_value =
            !matches!(self.body.local(y).ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        (by_value && self.declared_in(y).is_some()).then_some(y)
    }

    /// The local of the body whose field or part `target` is, through fields and parts by
    /// value, as the region check's `local_root` follows it.
    pub(super) fn field_root(&self, target: ExprId) -> Option<LocalId> {
        let mut e = target;
        let mut through = false;
        loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Field { base, .. } | hir::ExprKind::TupleIndex { base, .. } => {
                    if matches!(
                        self.body.ty(base),
                        Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. }
                    ) {
                        return None;
                    }
                    through = true;
                    e = base;
                }
                hir::ExprKind::Local(y) if through => {
                    let l = self.body.local(y);
                    if l.name == "self" || self.body.params.contains(&y) {
                        return None;
                    }
                    return self.assigned_local(e);
                }
                _ => return None,
            }
        }
    }

    /// Where a value stored into `container` is proposed to go (T-0145): where the
    /// container lives, which is its `let`'s block, or the body's result placement when the
    /// container is what a result function returns. `site` is the block the value is made
    /// in. A value made on every pass of a loop that block is outside of goes there only
    /// when it is stored directly, by a method that keeps it, into a container that keeps
    /// everything ([`crate::storing::keeps`]); otherwise the region would grow with every
    /// pass, past what the container holds.
    pub(super) fn stored_target(
        &self,
        container: LocalId,
        site: BlockId,
        direct: bool,
        kept: bool,
    ) -> Proposal {
        let name = self.body.local(container).name.clone();
        let Some(block) = self.declared_in(container) else {
            return Err((format!("stored in `{name}`, which is not a `let` of this body"), None));
        };
        let target = match self.escape_of(container, 0) {
            Escape::Stays => Target::Block(block),
            Escape::Returned => Target::Result,
            // The container is moved out as a block's value, whole: what it holds lives where that
            // value does, `let xs = { let mut l = List(); l.push(name()); l }` (T-1574).
            Escape::Held(y) => match self.declared_in(y) {
                Some(at) if self.loop_between(block, at) == Some(false) => {
                    if let Some((why, from)) = self.lets_go(y) {
                        let to = &self.body.local(y).name;
                        return Err((format!("{why} `{to}`"), from));
                    }
                    Target::Block(at)
                }
                // `next.push(row()); grid = next` on every pass: in the region `next` is in
                // (T-0398).
                Some(at) if self.loop_between(block, at) == Some(true) => {
                    match self.in_turn(y).filter(|_| self.lets_go(y).is_none()) {
                        Some(turn) => turn,
                        None => {
                            let why = format!("stored in `{name}`, which is stored in turn");
                            return Err((why, None));
                        }
                    }
                }
                _ => return Err((format!("stored in `{name}`, which is stored in turn"), None)),
            },
            Escape::Temporary(at) => self.block_value_target(at, block)?,
            Escape::Into { .. } | Escape::IntoHome { .. } => {
                return Err((format!("stored in `{name}`, which is stored in turn"), None))
            }
            Escape::Leaves((why, at)) => return Err((format!("stored in `{name}`: {why}"), at)),
        };
        if let Some((why, at)) = self.lets_go(container) {
            return Err((format!("{why} `{name}`"), at));
        }
        let outer = match target {
            Target::Block(b) => b,
            // Emptied with the container's value, which the block that declares it makes one of.
            Target::Turn(..) => block,
            Target::Result | Target::Home { .. } | Target::Arena { .. } => self.body.root,
        };
        match self.loop_between(site, outer) {
            None => Err((format!("made before `{name}`'s block"), None)),
            Some(false) => Ok(target),
            Some(true) if direct && kept && self.keeps(container) => Ok(target),
            // Emptied a pass later, whatever the container dropped.
            Some(true) if matches!(target, Target::Turn(..)) => Ok(target),
            Some(true) => Err((format!("stored in `{name}` on every pass of a loop"), None)),
        }
    }

    /// When argument `e` of a call is stored into the call's receiver, a container this body
    /// declares (T-0145): which, and how ([`Escape::Into`]). `depth` is how many `let`s
    /// the value has passed through on its way here. A method that may drop what it is
    /// given keeps it at `call` when it adds a key just looked up and not found
    /// ([`crate::storing::adds_new`]).
    pub(super) fn stored_by(
        &self,
        call: ExprId,
        callee: &Callee,
        args: &[ExprId],
        e: ExprId,
        depth: u32,
    ) -> Option<Escape> {
        let i = args.iter().position(|a| *a == e)?;
        if let Callee::Method { recv, .. } = callee {
            if let Some(input) = self.home_receiver(*recv, callee, args, i) {
                let direct = depth == 0;
                return Some(Escape::IntoHome { recv: *recv, input, via: None, direct });
            }
            if let Some((input, field)) = self.home_viewed(call, *recv, callee, i) {
                let (via, direct) = (Some(field), depth == 0);
                return Some(Escape::IntoHome { recv: *recv, input, via, direct });
            }
        }
        if let Some((recv, input)) = self.home_argument(callee, args, i) {
            return Some(Escape::IntoHome { recv, input, via: None, direct: depth == 0 });
        }
        // Inferred from the callee's body, where it also says whether every call keeps it;
        // for a call that reaches no one body, the callee's `sends` says it is stored, but not
        // that it is always kept (D-0097).
        let kept = match self.staying.stores(self.res, self.module, callee, i) {
            Some(kept) => kept,
            None if crate::ties::sends_to_self(self.table, callee, i) => false,
            None => return self.sent_to_argument(call, callee, args, i, depth),
        } || crate::storing::adds_new(self.body, self.res, call);
        let Callee::Method { recv, .. } = callee else { return None };
        let container = self.receiver_local(*recv)?;
        Some(Escape::Into { container, direct: depth == 0, kept, call, arg: i })
    }

    /// Where argument `i` goes when the callee's `sends` hands it to another argument, a
    /// local of this body lent `&mut`: `keep(&mut names, name)` with `sends name to names`
    /// stores `name` in `names` (spec §6.7, D-0097, T-0579). Stored, as a method's `sends v
    /// to self` is, but not said to be kept on every call.
    fn sent_to_argument(
        &self,
        call: ExprId,
        callee: &Callee,
        args: &[ExprId],
        i: usize,
        depth: u32,
    ) -> Option<Escape> {
        let container = self.sends_into(callee, args, i)?;
        let kept = crate::storing::adds_new(self.body, self.res, call);
        Some(Escape::Into { container, direct: depth == 0, kept, call, arg: i })
    }

    /// The local of this body that the callee's `sends` hands argument `i` to: the one the
    /// argument it names is `&mut` of. Only a whole parameter sent to a whole one, `sends
    /// name to names` or `to names@items`, whose memory is all the local's.
    fn sends_into(&self, callee: &Callee, args: &[ExprId], i: usize) -> Option<LocalId> {
        let sig = self.callee_sig(callee)?;
        let param = sig.params.get(i)?.name.as_str();
        let to = sig.sends.iter().find_map(|s| {
            let whole = s.what.module.is_empty() && s.what.steps.is_empty();
            let into = s.to.module.is_empty()
                && s.to.steps.iter().all(|t| matches!(t, dz_ast::TieStep::Tie(_)));
            (whole && into && s.what.root.name == param).then_some(s.to.root.name.as_str())
        })?;
        let j = sig.params.iter().position(|p| p.name == to)?;
        let hir::ExprKind::Ref { mutable: true, place, .. } = self.body.expr(*args.get(j)?).kind
        else {
            return None;
        };
        self.receiver_local(place)
    }

    /// Whether the call's result is `in` the memory of the parameter `e` is given to by
    /// value: `longer(a, b) -> String in (a@home, b@home)` returns one of them, so each
    /// goes where the result does (spec §6.7, T-0579).
    pub(super) fn result_in(&self, callee: &Callee, args: &[ExprId], e: ExprId) -> bool {
        let Some(i) = args.iter().position(|a| *a == e) else { return false };
        if self.staying.ctor_keeps(self.res, self.module, callee, i) {
            return true;
        }
        let Some(sig) = self.callee_sig(callee) else { return false };
        let Some(param) = sig.params.get(i) else { return false };
        let by_value = !matches!(param.ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::OwnPtr { .. });
        by_value && sig.ret_home.iter().any(|t| t.module.is_empty() && t.root.name == param.name)
    }

    /// A value stored into a container whose owner keeps an arena for it (T-0120): built
    /// there, whether it is stored on every pass or only on some, since resetting the
    /// arena frees what was not kept as well. `top` is the value, made in `block`.
    ///
    /// Only when the call is on the owner itself, a local of this body whose struct is this
    /// module's (whose own bodies decided the arena), and nothing could clear the container
    /// while the value is outside it: the owner is never lent `&mut`, and no use of it but
    /// the storing call lies between where the value is made and the end of its block. A
    /// reset there would free the value under it.
    pub(super) fn arena_target(
        &self,
        container: LocalId,
        call: ExprId,
        arg: usize,
        block: BlockId,
        top: ExprId,
    ) -> Option<Proposal> {
        let hir::ExprKind::Call { callee: Callee::Method { recv, name, .. }, .. } =
            &self.body.expr(call).kind
        else {
            return None;
        };
        let recv = *recv;
        if !matches!(self.body.expr(recv).kind, hir::ExprKind::Local(l) if l == container) {
            return None;
        }
        let Ty::Named { sym, .. } = &self.body.local(container).ty else { return None };
        if self.res.symbol(*sym).module != self.module {
            return None;
        }
        let field = self.arenas.stored_by(*sym, name, arg)?;
        let owner = self.body.local(container).name.clone();
        let (start, end) = (self.body.expr(top).span.start, self.body.block(block).span.end);
        for i in 0..self.body.exprs.len() as u32 {
            let e = ExprId(i);
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if l == container && e != recv => {
                    let span = self.body.expr(e).span;
                    if span.start >= start && span.start < end {
                        let why = format!(
                            "stored in `{owner}`, used before it is: clearing it there would \
                             reset the arena it keeps"
                        );
                        return Some(Err((why, Some(span))));
                    }
                }
                hir::ExprKind::Ref { mutable: true, place, .. }
                    if self.receiver_local(place) == Some(container) =>
                {
                    let why = format!(
                        "stored in `{owner}`, lent as `&mut`: whoever borrows it may clear it \
                         and reset the arena it keeps"
                    );
                    return Some(Err((why, Some(self.body.expr(e).span))));
                }
                _ => {}
            }
        }
        Some(Ok(Target::Arena { container, recv, field: field.index }))
    }

    /// The owner arena's proposal when there is one, else `fallback`: what the container's
    /// own place gives. An arena refused by the caller's use of the owner gives its reason
    /// only where the fallback keeps the heap too, so it never costs a value its region.
    pub(super) fn or_arena(&self, arena: Option<Proposal>, fallback: Proposal) -> Proposal {
        match (arena, fallback) {
            (Some(Ok(target)), _) => Ok(target),
            (Some(Err(why)), Err(_)) => Err(why),
            (_, fallback) => fallback,
        }
    }

    /// The arguments lent by reference that `call` hands back `in` their home, when its
    /// result moves on: `&mut tmp` in `names.push(take(&mut tmp))`. Read from the callee's
    /// signature, `std`'s or the program's, so a function's body is never followed (T-0392).
    /// Only arguments, not a receiver: a method's result `in self@home` is an element,
    /// placed where it was stored.
    pub(super) fn taken_args(&self, call: ExprId) -> Vec<ExprId> {
        let hir::ExprKind::Call { callee, args } = &self.body.expr(call).kind else {
            return Vec::new();
        };
        let value_sig;
        let sig = match callee {
            Callee::Value(v) => {
                let Ty::Fn { params, ret, kills, .. } = self.body.ty(*v) else { return Vec::new() };
                value_sig = dz_check::ties::fn_type_sig(params, ret, kills);
                &value_sig
            }
            _ => match self.callee_sig(callee) {
                Some(sig) => sig,
                None => return Vec::new(),
            },
        };
        if sig.ret_home.is_empty() {
            return Vec::new();
        }
        let taken: Vec<ExprId> = args
            .iter()
            .enumerate()
            .filter(|(i, a)| {
                matches!(self.body.ty(**a), Ty::Ref { .. })
                    && sig
                        .params
                        .get(*i)
                        .is_some_and(|p| sig.ret_home.iter().any(|h| h.root.name == p.name))
            })
            .map(|(_, a)| *a)
            .collect();
        if taken.is_empty() || matches!(self.fate(call, 1), Escape::Stays) {
            return Vec::new();
        }
        taken
    }

    /// The container local whose element the lent place `e` is: `xs` in `&mut xs[0]`, in
    /// `&mut xs[0].name`, and in `&mut s` under `for &mut s in xs` (T-0392).
    pub(super) fn element_root(&self, e: ExprId, depth: u32) -> Option<LocalId> {
        if depth > 8 {
            return None;
        }
        match self.body.expr(e).kind {
            hir::ExprKind::Ref { place: base, .. }
            | hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Deref(base) => self.element_root(base, depth + 1),
            hir::ExprKind::Index { base, .. } | hir::ExprKind::SliceRange { base, .. } => {
                self.lent_root(base, depth + 1)
            }
            // A reference a method of the container hands out, `xs[0]` as `index_mut`,
            // `get_mut`.
            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. }
                if matches!(self.body.ty(e), Ty::Ref { .. }) =>
            {
                self.lent_root(recv, depth + 1)
            }
            hir::ExprKind::Local(l)
                if !self.body.params.contains(&l)
                    && matches!(self.body.local(l).ty, Ty::Ref { .. }) =>
            {
                if let Some(from) = self.bound_from(l) {
                    return self.element_root(from, depth + 1);
                }
                // A `for` binding: an element of the container it walks, `xs` itself or
                // `xs.iter_mut()`.
                self.body.stmts.iter().find_map(|stmt| match &stmt.kind {
                    hir::StmtKind::For { bindings, subject, .. } if bindings.contains(&Some(l)) => {
                        let walked = match &self.body.expr(*subject).kind {
                            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                                *recv
                            }
                            _ => *subject,
                        };
                        self.lent_root(walked, depth + 1)
                    }
                    _ => None,
                })
            }
            _ => None,
        }
    }

    /// The local a `let` declares whose value the place `e` lends is part of: `tmp` in
    /// `&mut tmp`, and, through the references they bind, `b` in `&mut v` under
    /// `if let &mut v = b`, `u` in `&mut n.text` under `switch u { case Name(&mut n) … }`
    /// and `x` through `let r = &mut x` (T-0392). Not through an index or a pointer: an
    /// element is placed where it is stored.
    pub(super) fn lent_root(&self, e: ExprId, depth: u32) -> Option<LocalId> {
        if depth > 8 {
            return None;
        }
        match self.body.expr(e).kind {
            hir::ExprKind::Ref { place, .. } => self.lent_root(place, depth + 1),
            hir::ExprKind::Field { base, .. }
            | hir::ExprKind::TupleIndex { base, .. }
            | hir::ExprKind::Deref(base) => self.lent_root(base, depth + 1),
            hir::ExprKind::Local(l) if !self.body.params.contains(&l) => {
                match self.body.local(l).ty {
                    Ty::Ref { .. } => self.lent_root(self.bound_from(l)?, depth + 1),
                    Ty::Ptr { .. } | Ty::OwnPtr { .. } => None,
                    _ => self.declared_in(l).map(|_| l),
                }
            }
            _ => None,
        }
    }

    /// What the reference local `r` was bound to: a `let`'s value, an `if let`'s operand
    /// (the handle, for a `Box`'s guarded pointer), or a `switch`'s subject for a `case`'s
    /// binding.
    pub(super) fn bound_from(&self, r: LocalId) -> Option<ExprId> {
        for stmt in &self.body.stmts {
            if let hir::StmtKind::Let { local: Some(l), init: Some(init) } = stmt.kind {
                if l == r {
                    return Some(init);
                }
            }
        }
        for expr in &self.body.exprs {
            match &expr.kind {
                hir::ExprKind::IfLet { binding, operand, .. } if *binding == r => {
                    return Some(match self.body.expr(*operand).kind {
                        hir::ExprKind::Guarded { init, .. } => match &self.body.expr(init).kind {
                            hir::ExprKind::Call { callee: Callee::Method { recv, .. }, .. } => {
                                *recv
                            }
                            _ => return None,
                        },
                        _ => *operand,
                    });
                }
                hir::ExprKind::Switch { subject, arms, .. }
                    if arms.iter().any(|a| a.binding == Some(r)) =>
                {
                    return Some(*subject)
                }
                _ => {}
            }
        }
        None
    }

    /// The fields under which `held`, which [`Self::holder`] climbed to from `e`, holds
    /// `e`: those of the struct literals on the way, from `held` down, as far as the first
    /// holder of another kind, a `Box` or a tuple, whose contents are somewhere under the
    /// fields so far (T-0529).
    pub(super) fn fields_within(&self, e: ExprId, held: ExprId) -> Vec<String> {
        let mut steps = Vec::new();
        let mut at = e;
        while at != held {
            let Some(Up::Expr(p)) = self.up.get(&at) else { return Vec::new() };
            steps.push(self.literal_field(*p, at));
            at = *p;
        }
        steps.into_iter().rev().map_while(|f| f).collect()
    }

    /// Whether `parent` holds `e`'s value as its own: what [`Self::holder`] climbs.
    pub(super) fn holds(&self, parent: ExprId, e: ExprId) -> bool {
        holds_part(self.body, self.res, parent, e)
    }

    /// Whether `e` reads a place by value without moving it: for a copyable type, a copy.
    pub(super) fn is_copy(&self, e: ExprId) -> bool {
        matches!(
            self.body.expr(e).kind,
            hir::ExprKind::Local(_)
                | hir::ExprKind::Field { .. }
                | hir::ExprKind::TupleIndex { .. }
                | hir::ExprKind::Index { .. }
                | hir::ExprKind::Deref(_)
        ) && self.table.copyable(self.body.ty(e))
    }

    /// What becomes of `e`'s value, followed through whatever holds it ([`Self::holds`])
    /// and into a local a `let` moves it to: it stays where it is (borrowed, copied,
    /// assigned to, dropped with its block), it is returned, or it leaves, and why and
    /// where. A return is [`Escape::Returned`] only in a result function; elsewhere the
    /// value leaves with it. `depth` bounds following one local into the next.
    /// The field of struct literal `lit` whose value `e` is, when `lit` is one.
    pub(super) fn literal_field(&self, lit: ExprId, e: ExprId) -> Option<String> {
        let hir::ExprKind::StructLit { ty, fields } = &self.body.expr(lit).kind else {
            return None;
        };
        let i = fields.iter().position(|f| *f == Some(e))?;
        Some(self.table.struct_sig(*ty)?.fields.get(i)?.name.clone())
    }

    /// The fields under which the value `top` holds the site being followed, outermost
    /// first: those of the struct literals it came up through, as long as each holds the
    /// one before and the last is `top`. Empty when it came up through none, or the chain
    /// breaks before `top`, which says only that it is somewhere in `top`.
    pub(super) fn fields_to(&self, top: ExprId) -> Vec<String> {
        let chain = self.fields_up.borrow();
        let mut out = Vec::new();
        let mut want = top;
        for (field, child, lit) in chain.iter().rev() {
            if *lit != want {
                break;
            }
            out.push(field.clone());
            want = *child;
        }
        out
    }
}
