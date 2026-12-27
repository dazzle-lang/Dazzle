//! Calls: what the program writes, and what the compiler does itself (`construct`, `error`).

use std::rc::Rc;

use dz_check::{FnSig, ItemSig};
use dz_hir::ty::Ty;
use dz_hir::{BodyOwner, Callee as HirCallee, ExprId, ExprKind};

use super::lower::Lower;
use super::types::is_view;
use super::{Callee, Ending, Given, Made, NameId, Old, Op, Step, Terminator, Why};

/// A call with all it needs, that has not run.
pub(super) struct Ready {
    call: ExprId,
    given: Vec<NameId>,
    ret: Ty,
    why: Why,
}

impl Lower<'_> {
    /// The signature the call `e` is of, at the types it is called with; none through a value.
    fn signature(&self, e: ExprId, callee: &HirCallee, args: &[ExprId]) -> Option<Rc<FnSig>> {
        if let Some(found) = self.sigs.borrow().get(&e) {
            return found.clone();
        }
        // The same for all the calls that are told by the same.
        let call = self.known.call(self.table, self.body, e);
        let known = call.as_ref().and_then(|c| self.known.lowered_sigs.borrow().get(c).cloned());
        let found = known.unwrap_or_else(|| {
            let (table, res) = (self.table, self.res);
            let found = crate::ties::call_signature(self.body, callee, args, e, table, res);
            let found = found.map(|s| Rc::new(s.sig));
            if let Some(call) = call {
                self.known.lowered_sigs.borrow_mut().insert(call, found.clone());
            }
            found
        });
        self.sigs.borrow_mut().insert(e, found.clone());
        found
    }

    /// What the call `e` gives, before its type reads through a reference.
    pub fn result_ty(&self, e: ExprId, callee: &HirCallee, args: &[ExprId]) -> Ty {
        let ty = self.ty(e);
        if matches!(ty, Ty::Fallible(_) | Ty::Void | Ty::Never | Ty::Error) {
            return ty.clone();
        }
        let ret = match callee {
            HirCallee::Ctor { .. } => return ty.clone(),
            HirCallee::Value(f) => match self.ty(*f).peeled() {
                Ty::Fn { ret, .. } => Some((**ret).clone()),
                _ => None,
            },
            _ => self.signature(e, callee, args).map(|s| s.ret.clone()),
        };
        match ret {
            Some(r @ Ty::Ref { .. }) if !matches!(ty, Ty::Ref { .. }) => r,
            _ => ty.clone(),
        }
    }

    /// The call `e`, and the type of what it gives.
    pub fn call_expr(
        &mut self,
        e: ExprId,
        callee: &HirCallee,
        args: &[ExprId],
        want: Option<NameId>,
    ) -> (NameId, Ty) {
        let ready = self.prepared(e, callee, args);
        self.run(ready, want)
    }

    /// Everything the call `e` needs, in the order it is made: the receiver, or the function,
    /// where a value says which; what is written; and the defaults of what is left out.
    pub fn prepared(&mut self, e: ExprId, callee: &HirCallee, args: &[ExprId]) -> Ready {
        let ret = self.result_ty(e, callee, args);
        let sig = self.signature(e, callee, args);
        let mut given = Vec::with_capacity(args.len() + 1);
        let params: Vec<Ty> = match callee {
            HirCallee::Method { recv, .. } | HirCallee::BaseMethod { recv, .. } => {
                let mutable = sig.as_ref().and_then(|s| s.takes_self).unwrap_or(false);
                let r = self.receiver(*recv, mutable);
                given.push(r);
                sig.iter().flat_map(|s| s.params.iter().map(|p| p.ty.clone())).collect()
            }
            HirCallee::Value(f) => {
                let ty = self.ty(*f).clone();
                given.push(self.value(*f));
                match ty.peeled() {
                    Ty::Fn { params, .. } => params.clone(),
                    _ => Vec::new(),
                }
            }
            HirCallee::Fn { .. }
            | HirCallee::Assoc { .. }
            | HirCallee::TraitFn { .. }
            | HirCallee::Ctor { .. } => {
                sig.iter().flat_map(|s| s.params.iter().map(|p| p.ty.clone())).collect()
            }
        };
        self.calls.push(e);
        given.extend(self.in_order(e, args, |i| params.get(i).cloned()));
        for (i, ty) in params.iter().enumerate().skip(args.len()) {
            let left_out = sig.as_ref().is_some_and(|s| {
                let p = &s.params[i];
                p.has_default || p.caller_default.is_some()
            });
            if left_out {
                given.push(self.param_default_value(e, i, ty, None));
            }
        }
        self.calls.pop();
        Ready { call: e, given, ret, why: self.why(callee) }
    }

    pub fn run(&mut self, ready: Ready, want: Option<NameId>) -> (NameId, Ty) {
        let Ready { call, given, ret, why } = ready;
        let callee = Callee::Written(call);
        if matches!(ret, Ty::Never | Ty::Void) {
            self.call(None, callee, given, why);
            if matches!(ret, Ty::Never) {
                self.end(Terminator::Stop);
            }
            return (self.nothing(), ret);
        }
        let to = match want {
            Some(n) if *self.name_ty(n) == ret => n,
            _ => self.temp(ret.clone()),
        };
        let index = match &self.body.expr(call).kind {
            // The element, or where a run of them starts.
            ExprKind::Call { args, .. } if why == Why::Index && !args.is_empty() => {
                self.known_index(args[0])
            }
            _ => None,
        };
        self.call(Some(to), callee, given, why);
        self.is_of_element(index);
        (to, ret)
    }

    /// The values of a list, run in the order it is written, and returned in the order it is
    /// for; each as the type `to` says.
    pub fn in_order(
        &mut self,
        of: ExprId,
        list: &[ExprId],
        to: impl Fn(usize) -> Option<Ty>,
    ) -> Vec<NameId> {
        let mut out = vec![None; list.len()];
        for i in self.body.in_turn(of, list.len()) {
            let e = list[i];
            let v = match to(i) {
                Some(ty) if !self.is_pack_entry(e) => self.value_as(e, &ty, None),
                _ => self.value(e),
            };
            out[i] = Some(v);
        }
        out.into_iter().flatten().collect()
    }

    fn why(&self, callee: &HirCallee) -> Why {
        let owner = match callee {
            HirCallee::Method { owner, .. } => *owner,
            HirCallee::TraitFn { trait_sym, .. } => *trait_sym,
            _ => return if self.in_format { Why::Format } else { Why::Written },
        };
        match self.table.prelude_names_of(owner) {
            Some("Index" | "IndexMut" | "Slice" | "SliceMut") => Why::Index,
            Some(
                "Add" | "Sub" | "Mul" | "Div" | "Rem" | "Neg" | "Not" | "BitAnd" | "BitOr"
                | "BitXor" | "Shl" | "Shr" | "Eq" | "Ord" | "AddAssign" | "SubAssign" | "MulAssign"
                | "DivAssign" | "RemAssign",
            ) => Why::Operator,
            _ if self.in_format => Why::Format,
            _ => Why::Written,
        }
    }

    /// What a method is called on, as the reference it takes: a view as itself.
    fn receiver(&mut self, e: ExprId, mutable: bool) -> NameId {
        let ty = self.ty(e).clone();
        let of = ty.peeled();
        if is_view(of) && matches!(ty.peeled_refs(), t if is_view(t)) {
            return self.view_value(e, None);
        }
        // A trait object is two words, handed on as they are.
        if super::types::is_trait_object(self.table, &ty) {
            return self.value(e);
        }
        let p = self.place(e);
        let (p, t) = self.through(p, &ty);
        if is_view(&t) {
            return self.read_place(p, &t, None, false);
        }
        self.borrow(None, Ty::reference(mutable, t), p.path, mutable)
    }

    // --- defaults ----------------------------------------------------------------------

    /// The default of parameter `index` of the call `call`, which leaves it out.
    pub fn param_default_value(
        &mut self,
        call: ExprId,
        index: usize,
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        let to = match want {
            Some(n) if self.name_ty(n) == ty => n,
            _ => self.temp(ty.clone()),
        };
        self.call(Some(to), Callee::ParamDefault { call, index }, Vec::new(), Why::Default);
        to
    }

    /// The value written as the default `owner`, if it is, of type `ty`.
    pub fn written_default(&mut self, owner: BodyOwner, ty: &Ty) -> Option<NameId> {
        let body = self.hir.find(&owner)?;
        if let Some(e) = dz_check::storage::single_expr(body) {
            let number = match body.expr(e).kind {
                ExprKind::Int(v) => Some(Some(v)),
                ExprKind::Float(_)
                | ExprKind::Bool(_)
                | ExprKind::Char(_)
                | ExprKind::Str(_)
                | ExprKind::Null
                | ExprKind::NoneOpt
                | ExprKind::EnumVariant { .. } => Some(None),
                _ => None,
            };
            if let Some(number) = number {
                return Some(self.literal(ty, number));
            }
        }
        let to = self.temp(ty.clone());
        self.call(Some(to), Callee::Default(owner), Vec::new(), Why::Default);
        Some(to)
    }

    /// A `ty` at its default (spec §6.2): `let x: T`.
    pub fn default_value(&mut self, ty: &Ty, want: Option<NameId>) -> NameId {
        self.default_at(ty, want, 0)
    }

    fn default_at(&mut self, ty: &Ty, want: Option<NameId>, depth: usize) -> NameId {
        let by_type = |l: &mut Self| {
            let to = l.want(want, ty);
            l.call(Some(to), Callee::DefaultOf(ty.clone()), Vec::new(), Why::Default);
            to
        };
        // A type cannot hold itself inline: the bound only keeps a mistake from looping.
        if depth > 32 {
            return by_type(self);
        }
        match ty {
            Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_) | Ty::SelfTy => by_type(self),
            Ty::Tuple(parts) if parts.iter().any(|p| dz_hir::ty::pack_entry(p).is_some()) => {
                by_type(self)
            }
            Ty::Tuple(parts) => {
                let mut made = Vec::with_capacity(parts.len());
                for (i, t) in parts.iter().enumerate() {
                    let v = self.default_at(t, None, depth + 1);
                    made.push((Some(Step::Part(i)), Given::Value(v)));
                }
                self.all_of(ty, want, Made::Tuple, made)
            }
            Ty::Array { elem, .. } => {
                let quiet = self.is_quiet(elem, depth + 1);
                if quiet {
                    self.literal(ty, None)
                } else {
                    by_type(self)
                }
            }
            Ty::Named { sym, .. } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    let symbol = self.res.symbol(*sym);
                    if symbol.module == self.res.prelude || s.is_union || s.no_default {
                        return by_type(self);
                    }
                    if let Some(index) = s.ctors.iter().position(|c| c.required() == 0) {
                        let to = self.want(want, ty);
                        let owner = BodyOwner::Ctor { owner: *sym, index };
                        self.call(Some(to), Callee::Default(owner), Vec::new(), Why::Default);
                        return to;
                    }
                    if self.is_quiet(ty, depth) && !self.owns(ty) {
                        return self.literal(ty, None);
                    }
                    let made = self.fields_at_default(ty, &[], depth + 1);
                    self.all_of(ty, want, Made::Struct, made)
                }
                Some(ItemSig::Union { .. }) => {
                    if self.is_quiet(ty, depth) && !self.owns(ty) {
                        return self.literal(ty, None);
                    }
                    by_type(self)
                }
                _ => self.literal(ty, None),
            },
            _ => self.literal(ty, None),
        }
    }

    /// Whether a `ty`'s default is its zeros, made by no code of anyone's.
    fn is_quiet(&self, ty: &Ty, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Param(_) | Ty::Assoc(_) | Ty::Each(_) | Ty::SelfTy => false,
            Ty::Tuple(parts) => parts.iter().all(|p| self.is_quiet(p, depth + 1)),
            Ty::Array { elem, .. } => self.is_quiet(elem, depth + 1),
            Ty::Named { sym, args } => match self.table.get(*sym) {
                Some(ItemSig::Struct(s)) => {
                    !s.ctors.iter().any(|c| c.required() == 0)
                        && !s.fields.iter().any(|f| f.has_default)
                        && (self.table.field_types(*sym, args, &s.fields).iter())
                            .all(|t| self.is_quiet(t, depth + 1))
                }
                Some(ItemSig::Union { variants, .. }) => variants.first().is_none_or(|v| {
                    v.carries.is_none()
                        && !v.fields.iter().any(|f| f.has_default)
                        && (self.table.payload_types(*sym, args, v).iter())
                            .all(|t| self.is_quiet(t, depth + 1))
                }),
                _ => true,
            },
            _ => true,
        }
    }

    fn all_of(
        &mut self,
        ty: &Ty,
        want: Option<NameId>,
        what: Made,
        parts: Vec<(Option<Step>, Given)>,
    ) -> NameId {
        let to = self.want(want, ty);
        self.op(Op::Make { to, what, parts });
        to
    }

    /// Every field of a `ty` at its default, but those in `later`, which something builds after.
    pub fn defaults_of_fields(&mut self, ty: &Ty, later: &[usize]) -> Vec<(Option<Step>, Given)> {
        self.fields_at_default(ty, later, 1)
    }

    fn fields_at_default(
        &mut self,
        ty: &Ty,
        later: &[usize],
        depth: usize,
    ) -> Vec<(Option<Step>, Given)> {
        let Ty::Named { sym, args } = ty else { return Vec::new() };
        let Some(s) = self.table.struct_sig(*sym) else { return Vec::new() };
        if s.is_union {
            return Vec::new();
        }
        let tys = self.table.field_types(*sym, args, &s.fields);
        let mut out = Vec::with_capacity(tys.len());
        for (i, t) in tys.iter().enumerate() {
            let step = super::types::field_step(self.table, ty, i);
            if later.contains(&i) {
                out.push((step, Given::Later));
                continue;
            }
            let v = self.field_default(*sym, i, t, depth);
            out.push((step, Given::Value(v)));
        }
        out
    }

    /// Field `index` of `sym`, a `ty`, where nothing gives it.
    pub fn field_default(
        &mut self,
        sym: dz_resolve::SymbolId,
        index: usize,
        ty: &Ty,
        depth: usize,
    ) -> NameId {
        let declared = self.table.struct_sig(sym).and_then(|s| s.fields.get(index)?.declared_in);
        let owner = BodyOwner::FieldDefault { owner: declared.unwrap_or(sym), index };
        match self.written_default(owner, ty) {
            Some(v) => v,
            None => self.default_at(ty, None, depth),
        }
    }

    // --- builtins ----------------------------------------------------------------------

    pub fn builtin(
        &mut self,
        e: ExprId,
        name: &str,
        args: &[ExprId],
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        match (name, args) {
            // These work on storage: the first argument is a place (spec §14.3).
            ("construct", [first, rest @ ..]) => {
                let place_ty = self.ty(*first).clone();
                let p = self.place(*first);
                let v = match rest.first() {
                    Some(v) => self.value_as(*v, &place_ty, None),
                    None => self.default_value(&place_ty, None),
                };
                self.op(Op::Write { place: p.path, value: v, old: Old::None });
                self.nothing()
            }
            ("destroy", [first, ..]) => {
                let p = self.place(*first);
                let how = if self.owns(self.ty(*first)) { Ending::Drop } else { Ending::Gone };
                self.op(Op::End { place: p.path, how, maybe: false });
                self.nothing()
            }
            ("move_out", [first, ..]) => {
                let p = self.place(*first);
                let to = self.want(want, ty);
                self.op(Op::Read { to, place: p.path, moved: true });
                to
            }
            ("error" | "blackbox", [first, ..]) => {
                if matches!(ty, Ty::Fallible(_)) {
                    let v = self.value(*first);
                    let to = self.want(want, ty);
                    let parts = vec![(Some(Step::Error), Given::Value(v))];
                    self.op(Op::Make { to, what: Made::Error, parts });
                    return to;
                }
                self.value_as(*first, ty, want)
            }
            _ => {
                // None takes an array: one is given as the slice of it.
                let body = self.body;
                let given = self.in_order(e, args, |i| match body.ty(args[i]) {
                    Ty::Array { elem, .. } => {
                        Some(Ty::Slice { mutable: false, elem: elem.clone() })
                    }
                    _ => None,
                });
                let callee = Callee::Builtin(name.into());
                match ty {
                    Ty::Never => {
                        self.call(None, callee, given, Why::Builtin);
                        self.end(Terminator::Stop);
                        self.nothing()
                    }
                    Ty::Void => {
                        self.call(None, callee, given, Why::Builtin);
                        self.nothing()
                    }
                    _ => {
                        let to = self.want(want, ty);
                        self.call(Some(to), callee, given, Why::Builtin);
                        to
                    }
                }
            }
        }
    }
}
