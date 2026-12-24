//! The home a clause names, found in the caller.

use super::*;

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

    /// The input a call's receiver is under, when the call hands its argument `arg` to the
    /// receiver by its `sends` clause (`sends v to self`), the receiver is a path of a
    /// parameter or `self` through fields alone, and its type keeps an allocator to build in
    /// ([`home_path`]): a container this body was lent, whose home a value may be built in
    /// (D-0097, T-0150).
    pub(super) fn home_receiver(
        &self,
        recv: ExprId,
        callee: &Callee,
        arg: usize,
    ) -> Option<LocalId> {
        if self.receiver_local(recv).is_some() {
            return None;
        }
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
    pub(super) fn home_target(&self, recv: ExprId, input: LocalId, direct: bool) -> Proposal {
        if direct {
            Ok(Target::Home { recv, input })
        } else {
            let name = place_name(self.res, self.body, Some(self.table), recv);
            Err((format!("passed to `{name}` on only some paths"), None))
        }
    }
}
