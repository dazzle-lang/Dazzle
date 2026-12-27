//! Struct, union, tuple and array literals, and which fields a constructor's opening
//! statements build.

use dz_ast::AssignOp;
use dz_check::ItemSig;
use dz_hir::ty::Ty;
use dz_hir::{BodyOwner, Callee as HirCallee, ExprId, ExprKind, LocalId, StmtKind};
use dz_resolve::SymbolId;

use super::lower::Lower;
use super::types;
use super::{Element, Given, Made, NameId, Op, Step};

type Parts = Vec<(Option<Step>, Given)>;

impl Lower<'_> {
    /// What a literal gives, in the order it is written, then the defaults of what it leaves
    /// out, in the order they are declared (spec §7.1, §7.3).
    pub fn struct_lit(
        &mut self,
        e: ExprId,
        sym: SymbolId,
        fields: &[Option<ExprId>],
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let whole = Ty::Named { sym, args: args.clone() };
        let Some(s) = self.table.struct_sig(sym) else {
            self.unknown("a literal of what is no struct");
            return self.literal(ty, None);
        };
        let tys = self.table.field_types(sym, &args, &s.fields);
        // A C header's struct leaves the fields it does not name at zero (spec §15.2).
        let foreign = self.is_foreign(sym);
        let left_out =
            |l: &mut Self, i: usize| (!foreign).then(|| l.field_default(sym, i, &tys[i], 1));
        let parts = self.given_and_not(e, fields, &tys, left_out);
        let step = |i| types::field_step(self.table, &whole, i);
        let parts = parts.into_iter().map(|(i, v)| (step(i), Given::Value(v))).collect();
        let to = self.want(want, ty);
        self.op(Op::Make { to, what: Made::Struct, parts });
        to
    }

    pub fn is_foreign(&self, sym: SymbolId) -> bool {
        self.res.cpp_path(sym).is_some()
    }

    /// Each field's value, with its place in the declaration, for those that have one.
    fn given_and_not(
        &mut self,
        e: ExprId,
        fields: &[Option<ExprId>],
        tys: &[Ty],
        mut left_out: impl FnMut(&mut Self, usize) -> Option<NameId>,
    ) -> Vec<(usize, NameId)> {
        let given: Vec<(usize, ExprId)> =
            fields.iter().enumerate().filter_map(|(i, f)| Some((i, (*f)?))).collect();
        let values: Vec<ExprId> = given.iter().map(|(_, e)| *e).collect();
        let vals = self.in_order(e, &values, |i| tys.get(given[i].0).cloned());
        let mut out: Vec<(usize, NameId)> = given.iter().map(|(i, _)| *i).zip(vals).collect();
        for (i, f) in fields.iter().enumerate() {
            if f.is_none() && i < tys.len() {
                out.extend(left_out(self, i).map(|v| (i, v)));
            }
        }
        out.sort_by_key(|(i, _)| *i);
        out
    }

    pub fn union_lit(
        &mut self,
        e: ExprId,
        (owner, index): (SymbolId, usize),
        payload: &[Option<ExprId>],
        whole: bool,
        ty: &Ty,
        want: Option<NameId>,
    ) -> NameId {
        let args = match ty {
            Ty::Named { args, .. } => args.clone(),
            _ => Vec::new(),
        };
        let Some(ItemSig::Union { variants, .. }) = self.table.get(owner) else {
            self.unknown("a variant of what is no union");
            return self.literal(ty, None);
        };
        let Some(v) = variants.get(index) else {
            self.unknown("a variant a union has not");
            return self.literal(ty, None);
        };
        if payload.is_empty() && v.carries.is_none() {
            // It holds nothing, but it is of a type that may own.
            let to = self.want(want, ty);
            self.op(Op::Make { to, what: Made::Variant(index), parts: Vec::new() });
            return to;
        }
        // A bare variant's payload is the struct it carries, built whole (T-0041).
        if let Some(carried) = v.carries {
            let of = Ty::plain(carried);
            let value = match payload {
                [Some(x)] if whole => self.value_as(*x, &of, None),
                _ => self.struct_lit(e, carried, payload, &of, None),
            };
            let to = self.want(want, ty);
            let parts = vec![(Some(Step::Payload(index)), Given::Value(value))];
            self.op(Op::Make { to, what: Made::Variant(index), parts });
            return to;
        }
        let tys = self.table.payload_types(owner, &args, v);
        let left_out = |l: &mut Self, i: usize| {
            let of = BodyOwner::PayloadDefault { owner, variant: index, index: i };
            let v = l.written_default(of, &tys[i]);
            Some(v.unwrap_or_else(|| l.default_value(&tys[i], None)))
        };
        let parts = self.given_and_not(e, payload, &tys, left_out);
        let of = Ty::Variant(owner, index, args);
        // Each is a field of the payload, which `what` says is this variant's.
        let step = |i| types::field_step(self.table, &of, i);
        let parts: Parts = parts.into_iter().map(|(i, v)| (step(i), Given::Value(v))).collect();
        let to = self.want(want, ty);
        self.op(Op::Make { to, what: Made::Variant(index), parts });
        to
    }

    pub fn tuple(&mut self, e: ExprId, parts: &[ExprId], ty: &Ty, want: Option<NameId>) -> NameId {
        let tys = match ty {
            Ty::Tuple(tys) if tys.len() == parts.len() => tys.clone(),
            _ => Vec::new(),
        };
        let vals = self.in_order(e, parts, |i| tys.get(i).cloned());
        let first_pack = parts.iter().position(|p| self.is_pack_entry(*p));
        let step = |i| match first_pack {
            // Which part it is depends on the pack's length.
            Some(at) if i >= at => Step::AnyPart,
            _ => Step::Part(i),
        };
        let made = vals.into_iter().enumerate().map(|(i, v)| (Some(step(i)), Given::Value(v)));
        let made = made.collect();
        let to = self.want(want, ty);
        self.op(Op::Make { to, what: Made::Tuple, parts: made });
        to
    }

    /// An array; or, as a slice, the arguments of a call that takes any number of them, which
    /// are an array of the statement's that the call views.
    pub fn array(&mut self, e: ExprId, parts: &[ExprId], ty: &Ty, want: Option<NameId>) -> NameId {
        let elem = match ty {
            Ty::Array { elem, .. } | Ty::Slice { elem, .. } | Ty::ConstSlice(elem) => {
                (**elem).clone()
            }
            _ => Ty::Error,
        };
        let as_view = types::is_view(ty);
        if as_view && parts.is_empty() {
            return self.literal(ty, None);
        }
        let vals = self.in_order(e, parts, |_| Some(elem.clone()));
        let first_pack = parts.iter().position(|p| self.is_pack_entry(*p));
        let step = |i: usize| match first_pack {
            Some(at) if i >= at => Element::Any,
            _ => Element::Literal(i as i128),
        };
        let made: Parts = (vals.into_iter().enumerate())
            .map(|(i, v)| (Some(Step::Element(step(i))), Given::Value(v)))
            .collect();
        if !as_view {
            let to = self.want(want, ty);
            self.op(Op::Make { to, what: Made::Array, parts: made });
            return to;
        }
        let len = made.len() as u64;
        let kept = self.temp(Ty::Array { len, elem: elem.into() });
        self.op(Op::Make { to: kept, what: Made::Array, parts: made });
        let all = super::Path::of(kept).then(Step::Range);
        self.borrow(want, ty.clone(), all, types::views_to_write(ty))
    }

    // --- constructors ------------------------------------------------------------------

    /// The fields the opening statements of a constructor build, `self.f = value` one after
    /// another, each with its statement's target: where the field's default runs code, the
    /// value is given in its place and the default never runs (spec §7.2, `dz_c`'s
    /// `ctor_opening`).
    pub fn ctor_opening(&self, ty: &Ty) -> Vec<(usize, ExprId)> {
        let body = self.body;
        let Ty::Named { sym, args } = ty else { return Vec::new() };
        let Some(s) = self.table.struct_sig(*sym) else { return Vec::new() };
        let tys = self.table.field_types(*sym, args, &s.fields);
        let is_self = |e: ExprId| {
            let at = match body.expr(e).kind {
                ExprKind::Deref(inner) => inner,
                _ => e,
            };
            matches!(body.expr(at).kind, ExprKind::Local(l) if body.local(l).name == "self")
        };
        let mut picked: Vec<(usize, ExprId, ExprId)> = Vec::new();
        for st in &body.block(body.root).stmts {
            let StmtKind::Assign { target, op: AssignOp::Assign, value, bind: false } =
                body.stmt(*st).kind
            else {
                break;
            };
            let ExprKind::Field { base, index } = body.expr(target).kind else { break };
            if !is_self(base)
                || index < s.inherited
                || picked.last().is_some_and(|p| p.0 >= index)
                || !self.liftable(value, true)
            {
                break;
            }
            picked.push((index, target, value));
        }
        let seen = |i: usize| {
            let owner = s.fields[i].declared_in.unwrap_or(*sym);
            self.default_runs(owner, i, &tys[i])
        };
        let calls = |e: ExprId| matches!(body.expr(e).kind, ExprKind::Call { .. });
        loop {
            let early = picked.iter().position(|&(i, _, v)| {
                calls(v) && (i + 1..tys.len()).any(|j| !picked.iter().any(|p| p.0 == j) && seen(j))
            });
            match early {
                Some(p) => picked.truncate(p),
                None => break,
            }
        }
        let last = picked.iter().rposition(|&(i, _, _)| seen(i));
        picked.truncate(last.map_or(0, |l| l + 1));
        picked.into_iter().map(|(i, target, _)| (i, target)).collect()
    }

    /// Whether a field's default may run code: a `T`'s may, whatever the `T`.
    fn default_runs(&self, owner: SymbolId, index: usize, ty: &Ty) -> bool {
        let has = |o: &BodyOwner| self.hir.find(o).is_some();
        let defaults = crate::implicit::Defaults { table: self.table, res: self.res, has: &has };
        let mut out = crate::implicit::Built::default();
        match self.hir.find(&BodyOwner::FieldDefault { owner, index }) {
            Some(b) => !matches!(
                dz_check::storage::single_expr(b).map(|e| &b.expr(e).kind),
                Some(
                    ExprKind::Int(_)
                        | ExprKind::Float(_)
                        | ExprKind::Bool(_)
                        | ExprKind::Char(_)
                        | ExprKind::Str(_)
                        | ExprKind::Null
                        | ExprKind::NoneOpt
                        | ExprKind::EnumVariant { .. },
                )
            ),
            None => {
                defaults.built(ty, &mut out, 0);
                !out.bodies.is_empty() || !out.params.is_empty()
            }
        }
    }

    /// Whether an opening statement may build its field from `e`: a literal, a parameter, or a
    /// call of those.
    fn liftable(&self, e: ExprId, top: bool) -> bool {
        let body = self.body;
        let param = |l: LocalId| body.params.contains(&l) && body.local(l).name != "self";
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_) => true,
            ExprKind::Local(l) => param(*l) && !self.owns(&body.local(*l).ty),
            ExprKind::Move(inner) => match body.expr(*inner).kind {
                ExprKind::Local(l) if param(l) => top || !self.owns(&body.local(l).ty),
                _ => false,
            },
            ExprKind::Call { callee: HirCallee::Ctor { .. } | HirCallee::Fn { .. }, args } => {
                args.iter().all(|a| self.liftable(*a, false))
            }
            _ => false,
        }
    }
}
