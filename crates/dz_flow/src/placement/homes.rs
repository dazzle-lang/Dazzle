//! The home a clause names, found in the caller.

use dz_resolve::SymbolKind;

use super::*;
use crate::ties::element_of;

impl<'a> Cx<'a> {
    /// How many blocks enclose `block`.
    pub(super) fn depth_of(&self, block: BlockId) -> usize {
        let mut depth = 0;
        let mut at = block;
        while let Some((_, Some(parent), _)) = self.blocks.get(&at) {
            depth += 1;
            at = *parent;
        }
        depth
    }

    /// The signature `callee` is called by.
    pub(super) fn callee_sig(&self, callee: &Callee) -> Option<&dz_check::FnSig> {
        match callee {
            Callee::Fn { sym, .. } => match self.table.get(*sym)? {
                dz_check::ItemSig::Fn(sig) => Some(sig),
                _ => None,
            },
            Callee::Method { owner, name, .. }
            | Callee::BaseMethod { owner, name, .. }
            | Callee::Assoc { owner, name, .. } => {
                self.table.methods_sig(*owner)?.methods.get(name)
            }
            _ => None,
        }
    }

    /// The field of the view struct `recv` that keeps the container `call` hands argument `arg`
    /// to, by its `sends`, and `recv`'s local, where what it views is this body's caller's
    /// (T-1435): `m.push(text)`, with `sends s to self@into` and `tie @into = m_into`, for an `m`
    /// that is a parameter, or made here as `Merge(&mut m_lines, …)`.
    ///
    /// The text goes in the home of `m_lines`, read through `m.m_into` as the text is made. That is
    /// the container the call then puts it in, whichever it is, as long as nothing gives `m`
    /// another value in between, so only for the argument itself, and one whose making reaches no
    /// view struct. The check asks again whether what `m` views is the caller's, since `m` may have
    /// been given another value before.
    pub(super) fn home_viewed(
        &self,
        call: ExprId,
        recv: ExprId,
        callee: &Callee,
        arg: usize,
    ) -> Option<(LocalId, usize)> {
        let hir::ExprKind::Local(view) = self.body.expr(recv).kind else { return None };
        let Ty::Named { sym, args } = self.body.ty(recv).peeled_refs() else { return None };
        let sig = self.callee_sig(callee)?;
        let param = &sig.params.get(arg)?.name;
        let send = sig.sends.iter().find(|s| {
            s.what.root.name == *param && s.what.steps.is_empty() && s.to.root.name == "self"
        })?;
        let [dz_ast::TieStep::Tie(tie)] = send.to.steps.as_slice() else { return None };
        // The tie is one field, a `&mut` of what keeps an allocator.
        let s = self.table.struct_sig(*sym)?;
        let named = s.ties.iter().find(|t| t.name.as_deref() == Some(tie.name.as_str()))?;
        let [path] = named.paths.as_slice() else { return None };
        if !path.steps.is_empty() || !path.module.is_empty() {
            return None;
        }
        let field = s.fields.iter().position(|f| f.name == path.root.name)?;
        let ty = self.table.field_types(*sym, args, &s.fields).get(field)?.clone();
        if !matches!(ty, Ty::Ref { mutable: true, .. }) || home_path(self.table, &ty).is_none() {
            return None;
        }
        let hir::ExprKind::Call { args: given, .. } = &self.body.expr(call).kind else {
            return None;
        };
        if given.iter().any(|a| self.may_change_a_view(*a)) {
            return None;
        }
        if self.body.params.contains(&view) {
            return Some((view, field));
        }
        let made = self.body.stmts.iter().find_map(|s| match s.kind {
            hir::StmtKind::Let { local: Some(l), init: Some(init) } if l == view => Some(init),
            _ => None,
        })?;
        let hir::ExprKind::Call { callee: Callee::Ctor { owner, index }, args } =
            &self.body.expr(made).kind
        else {
            return None;
        };
        let ctor = self.table.struct_sig(*owner)?.ctors.get(*index)?;
        let into = |p: &dz_check::ParamSig| p.into.as_ref().is_some_and(|i| i.name == tie.name);
        let given = *args.get(ctor.params.iter().position(into)?)?;
        self.input_of(given).map(|_| (view, field))
    }

    /// The container whose home a value goes in, as the program names it.
    pub(super) fn container_name(&self, recv: ExprId, via: Option<usize>) -> String {
        let name = place_name(self.res, self.body, Some(self.table), recv);
        match via {
            Some(field) => format!("{name}.{}", self.field_name(recv, field)),
            None => name,
        }
    }

    /// Whether making `e` may give a view struct another value: it is made of something that is
    /// one, or may refer to one. The checker refuses the calls that do so today, as what the text
    /// is put in and what ends its items are then one, but no rule of it is about this.
    fn may_change_a_view(&self, e: ExprId) -> bool {
        hir::walk::subtree(self.body, e).into_iter().any(|e| {
            let hir::ExprKind::Local(l) = self.body.expr(e).kind else { return false };
            let mut ty = self.body.local(l).ty.peeled_refs();
            while let Ty::Slice { mutable: false, elem } = ty {
                ty = elem.peeled_refs();
            }
            match ty {
                Ty::Str | Ty::ConstStr => false,
                Ty::Named { sym, .. } if self.res.symbol(*sym).kind == SymbolKind::Trait => true,
                _ => crate::ties::contains_views(ty, self.table),
            }
        })
    }

    /// The parameter of this body that `e`, or what it refers to, is under by fields alone.
    fn input_of(&self, mut e: ExprId) -> Option<LocalId> {
        loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(&l) => return Some(l),
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Ref { place: base, .. }
                | hir::ExprKind::Deref(base) => e = base,
                _ => return None,
            }
        }
    }

    /// The parameter of this body that what the reference `r` refers to is under, by fields,
    /// elements and what a method hands out of its receiver: `self`, for the `u` of
    /// `for &mut u in m_units`, of `let u = self.unit_mut(3)` and of `if let &mut u = m_units.last_mut()`
    /// (T-1546). Only proposed: the check follows what `r` may refer to.
    fn lent_from_input(&self, r: LocalId, depth: u32) -> Option<LocalId> {
        if depth > 8 || !matches!(self.body.local(r).ty, Ty::Ref { .. }) {
            return None;
        }
        let walked = || {
            self.body.stmts.iter().find_map(|s| match &s.kind {
                hir::StmtKind::For { bindings, subject, .. } if bindings.contains(&Some(r)) => {
                    Some(*subject)
                }
                _ => None,
            })
        };
        let mut e = self.bound_from(r).or_else(walked)?;
        loop {
            // What is behind a handle that others may hold is no one's input.
            if is_shared_handle(self.res, self.body.ty(e)) {
                return None;
            }
            match &self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(l) => return Some(*l),
                hir::ExprKind::Local(l) => return self.lent_from_input(*l, depth + 1),
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Index { base, .. }
                | hir::ExprKind::Deref(base)
                | hir::ExprKind::Ref { place: base, .. }
                | hir::ExprKind::Call { callee: Callee::Method { recv: base, .. }, .. } => {
                    e = *base
                }
                _ => return None,
            }
        }
    }

    /// Whether the index `index` is the same after `arg` is made as before it, and does nothing
    /// itself, so that the element may be read once more: numbers and locals alone, none of which
    /// `arg` may change (T-1547).
    fn stays(&self, index: ExprId, arg: ExprId) -> bool {
        use hir::ExprKind as K;
        let changed = |l: LocalId| {
            // A closure made before may change it when it is called.
            if !self.body.closures.is_empty() {
                return true;
            }
            let given: Vec<ExprId> = hir::walk::subtree(self.body, arg);
            let names = |e: ExprId| matches!(self.body.expr(e).kind, K::Local(x) if x == l);
            given.iter().any(|e| match self.body.expr(*e).kind {
                K::Ref { mutable: true, place, .. } => names(place),
                _ => hir::walk::blocks_of(self.body, *e).into_iter().any(|b| {
                    hir::walk::block_stmts(self.body, b).into_iter().any(|s| {
                        matches!(self.body.stmt(s).kind,
                            hir::StmtKind::Assign { target, .. } if names(target))
                    })
                }),
            })
        };
        hir::walk::subtree(self.body, index).into_iter().all(|e| match self.body.expr(e).kind {
            K::Int(_) | K::Cast { .. } | K::Binary { .. } => true,
            K::Local(l) => {
                let local = self.body.local(l);
                !matches!(local.ty, Ty::Ref { .. }) && (!local.mutable || !changed(l))
            }
            _ => false,
        })
    }

    /// The input a call's receiver is under, when the call hands its argument `arg` to the
    /// receiver by its `sends` clause (`sends v to self`), the receiver is a path of a
    /// parameter or `self` through fields alone, and its type keeps an allocator to build in
    /// ([`home_path`]): a container this body was lent, whose home a value may be built in
    /// (D-0097, T-0150). For a path of a `&mut` into what the body was lent, it is that reference
    /// (T-1546): it refers to one thing, as a parameter does.
    pub(super) fn home_receiver(
        &self,
        recv: ExprId,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
    ) -> Option<LocalId> {
        if self.receiver_local(recv).is_some() {
            return None;
        }
        let mut e = recv;
        let input = loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(&l) => break l,
                hir::ExprKind::Local(l) => {
                    self.lent_from_input(l, 0)?;
                    break l;
                }
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => e = base,
                _ => {
                    let (base, index) = element_of(self.res, self.body, e)?;
                    if !args.iter().all(|a| self.stays(index, *a)) {
                        return None;
                    }
                    e = base;
                }
            }
        };
        let (_, owner) = callee_owner(self.res, callee)?;
        let BodyOwner::Method { owner, name } = owner else { return None };
        let sig = self.table.methods_sig(owner)?.methods.get(&name)?;
        let param = &sig.params.get(arg)?.name;
        let sends = sig.sends.iter().any(|s| {
            s.what.root.name == *param && s.what.steps.is_empty() && s.to.root.name == "self"
        });
        (sends && home_path(self.table, self.body.ty(recv)).is_some()).then_some(input)
    }

    /// The same for a function, which hands argument `arg` to another of its parameters by
    /// its `sends` clause (T-0566): `replace(x, v)`, `sends v to x`, builds `v` in the home
    /// of what `x` lends, when the argument given for `x` is a path of a parameter of this
    /// body. Its type may be a type parameter, whose home an instance reads if its type
    /// keeps one (`dz_c`'s `home_placement`), and builds on the heap if not.
    pub(super) fn home_argument(
        &self,
        callee: &Callee,
        args: &[ExprId],
        arg: usize,
    ) -> Option<(ExprId, LocalId)> {
        let Callee::Fn { .. } = callee else { return None };
        let sig = self.callee_sig(callee)?;
        let param = &sig.params.get(arg)?.name;
        let to = sig.sends.iter().find(|s| {
            s.what.root.name == *param && s.what.steps.is_empty() && s.to.steps.is_empty()
        })?;
        let j = sig.params.iter().position(|p| p.name == to.to.root.name)?;
        let recv = *args.get(j)?;
        let mut e = recv;
        let input = loop {
            match self.body.expr(e).kind {
                hir::ExprKind::Local(l) if self.body.params.contains(&l) => break l,
                hir::ExprKind::Field { base, .. }
                | hir::ExprKind::TupleIndex { base, .. }
                | hir::ExprKind::Deref(base) => e = base,
                _ => return None,
            }
        };
        let ty = self.body.ty(recv);
        let generic = matches!(ty.peeled_refs(), Ty::Param(p) if !p.view);
        (generic || home_path(self.table, ty).is_some()).then_some((recv, input))
    }

    /// A value given to the container `recv`'s home: there, when it is given on every call
    /// of this body that makes it, so the home holds no more than the container keeps.
    pub(super) fn home_target(
        &self,
        recv: ExprId,
        input: LocalId,
        via: Option<usize>,
        direct: bool,
    ) -> Proposal {
        if direct {
            Ok(Target::Home { recv, input, via })
        } else {
            let name = place_name(self.res, self.body, Some(self.table), recv);
            Err((format!("passed to `{name}` on only some paths"), None))
        }
    }
}
