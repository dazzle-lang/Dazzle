//! Which fields a constructor builds by its opening statements, and so which of its fields' defaults
//! it runs (spec §6.2, T-0263).
//!
//! `self.f = value` at the top of a constructor gives the field its first value, so a default that
//! runs code of the program's never does. `dz_c` builds the value so, [`crate::steps`] checks it so,
//! and `dz_mono` asks the main thread's rule of what is left, all from here.

use dz_ast::AssignOp;
use dz_check::storage::single_expr;
use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Callee, ExprId, ExprKind, Hir, LocalId, StmtKind};
use dz_resolve::{Resolution, SymbolId};

/// Answers whether a default runs code that the program can see.
pub struct SeenDefaults<'a> {
    pub table: &'a TypeTable,
    pub res: &'a Resolution,
    pub hir: &'a Hir,
}

impl SeenDefaults<'_> {
    /// The fields the opening statements of the constructor `body` of `sym<args>` build, each with its
    /// statement's target. Only where a default would run code the program can see; in
    /// declaration order; and a value with effects never runs ahead of a later field's default that
    /// has them.
    pub fn opening(&self, body: &Body, sym: SymbolId, args: &[Ty]) -> Vec<(usize, ExprId)> {
        let Some(s) = self.table.struct_sig(sym) else { return Vec::new() };
        let tys = self.table.field_types(sym, args, &s.fields);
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
                || !self.liftable(body, value, true)
            {
                break;
            }
            picked.push((index, target, value));
        }
        let from = |i: usize| s.fields[i].declared_in.unwrap_or(sym);
        let calls = |e: ExprId| matches!(body.expr(e).kind, ExprKind::Call { .. });
        loop {
            let early = picked.iter().position(|&(i, _, v)| {
                calls(v)
                    && (i + 1..tys.len()).any(|j| {
                        !picked.iter().any(|p| p.0 == j)
                            && !self.starts_empty(from(j), j)
                            && self.is_seen(from(j), j, &tys[j])
                    })
            });
            match early {
                Some(p) => picked.truncate(p),
                None => break,
            }
        }
        let last = picked.iter().rposition(|&(i, _, _)| self.is_seen(from(i), i, &tys[i]));
        picked.truncate(last.map_or(0, |l| l + 1));
        picked.into_iter().map(|(i, target, _)| (i, target)).collect()
    }

    /// Whether the default of field `index` is one of `std`'s types with nothing in it, `List<T>()` or
    /// `String()`: when it is made makes no difference, so a value may be built before it (T-1644).
    fn starts_empty(&self, owner: SymbolId, index: usize) -> bool {
        let Some(body) = self.hir.find(&BodyOwner::FieldDefault { owner, index }) else {
            return false;
        };
        let Some(e) = single_expr(body) else { return false };
        let ExprKind::Call { callee: Callee::Ctor { owner, .. }, args } = &body.expr(e).kind else {
            return false;
        };
        let given = |a: &ExprId| !matches!(body.expr(*a).kind, ExprKind::DefaultArg(_));
        self.res.symbol(*owner).module == self.res.prelude && !args.iter().any(given)
    }

    /// Whether an opening statement may build its field from `e`: a literal, a parameter, or a
    /// call of those.
    fn liftable(&self, body: &Body, e: ExprId, top: bool) -> bool {
        let param = |l: LocalId| body.params.contains(&l) && body.local(l).name != "self";
        let owns = |l: LocalId| self.table.needs_drop(&body.local(l).ty);
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_) => true,
            ExprKind::Local(l) => param(*l) && !owns(*l),
            ExprKind::Move(inner) => match body.expr(*inner).kind {
                ExprKind::Local(l) if param(l) => top || !owns(l),
                _ => false,
            },
            ExprKind::Call { callee: Callee::Ctor { .. } | Callee::Fn { .. }, args } => {
                args.iter().all(|a| self.liftable(body, *a, false))
            }
            _ => false,
        }
    }

    /// Whether the default of field `index` of a union's variant runs code of the program's.
    pub fn payload_is_seen(&self, owner: SymbolId, variant: usize, index: usize, ty: &Ty) -> bool {
        match self.hir.find(&BodyOwner::PayloadDefault { owner, variant, index }) {
            Some(body) => single_expr(body).is_none_or(|v| self.runs_code(body, v)),
            None => self.type_is_seen(ty),
        }
    }

    /// Whether the default of field `index` of `owner`, a `ty`, runs code of the program's.
    pub fn is_seen(&self, owner: SymbolId, index: usize, ty: &Ty) -> bool {
        match self.hir.find(&BodyOwner::FieldDefault { owner, index }) {
            Some(body) => single_expr(body).is_none_or(|v| self.runs_code(body, v)),
            None => self.type_is_seen(ty),
        }
    }

    /// The same for a `ty` built with no default written for it: a `T`'s may, whatever the `T`.
    pub fn type_is_seen(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Named { sym, args } => {
                if self.res.symbol(*sym).module == self.res.prelude {
                    return false;
                }
                if let Some(ItemSig::Union { variants, .. }) = self.table.get(*sym) {
                    let Some(v) = variants.first() else { return false };
                    if let Some(c) = v.carries {
                        return self.type_is_seen(&Ty::plain(c));
                    }
                    let tys = self.table.payload_types(*sym, args, v);
                    return tys.iter().enumerate().any(|(i, t)| {
                        match self.hir.find(&BodyOwner::PayloadDefault {
                            owner: *sym,
                            variant: 0,
                            index: i,
                        }) {
                            Some(body) => single_expr(body).is_none_or(|v| self.runs_code(body, v)),
                            None => self.type_is_seen(t),
                        }
                    });
                }
                let Some(s) = self.table.struct_sig(*sym) else { return false };
                s.ctors.iter().any(|c| c.required() == 0)
                    || self.table.field_types(*sym, args, &s.fields).iter().enumerate().any(
                        |(i, t)| {
                            let owner = s.fields[i].declared_in.unwrap_or(*sym);
                            self.is_seen(owner, i, t)
                        },
                    )
            }
            Ty::Optional(inner) | Ty::Fallible(inner) | Ty::Array { elem: inner, .. } => {
                self.type_is_seen(inner)
            }
            Ty::Tuple(parts) => parts.iter().any(|t| self.type_is_seen(t)),
            Ty::Param(_) | Ty::Assoc(_) => true,
            _ => false,
        }
    }

    /// Whether `e` of `body` runs code of the program's.
    fn runs_code(&self, body: &Body, e: ExprId) -> bool {
        let number = |t: &Ty| matches!(t, Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char);
        match &body.expr(e).kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::Const(_)
            | ExprKind::EnumVariant { .. } => false,
            ExprKind::Unary { operand, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *operand)
            }
            ExprKind::Binary { lhs, rhs, .. } => {
                !number(body.ty(e)) || self.runs_code(body, *lhs) || self.runs_code(body, *rhs)
            }
            ExprKind::Cast { operand, .. } | ExprKind::Spread { base: operand, .. } => {
                self.runs_code(body, *operand)
            }
            ExprKind::Tuple(parts)
            | ExprKind::ArrayLit(parts)
            | ExprKind::Expanded(parts)
            | ExprKind::Closure { env: parts, .. } => {
                parts.iter().any(|p| self.runs_code(body, *p))
            }
            ExprKind::StructLit { ty, fields } => fields.iter().enumerate().any(|(i, f)| match f {
                Some(v) => self.runs_code(body, *v),
                None => self.default_runs_code(*ty, i),
            }),
            ExprKind::UnionVariant { payload, .. } => {
                payload.iter().any(|f| f.is_none_or(|v| self.runs_code(body, v)))
            }
            _ => true,
        }
    }

    fn default_runs_code(&self, owner: SymbolId, index: usize) -> bool {
        let Some(field) = self.table.struct_sig(owner).and_then(|s| s.fields.get(index)) else {
            return true;
        };
        if !field.has_default {
            return self.value_init_runs_code(&field.ty);
        }
        let decl = field.declared_in.unwrap_or(owner);
        match self.hir.find(&BodyOwner::FieldDefault { owner: decl, index }) {
            Some(body) => single_expr(body).is_none_or(|v| self.runs_code(body, v)),
            None => true,
        }
    }

    fn value_init_runs_code(&self, ty: &Ty) -> bool {
        match ty {
            Ty::Int(_) | Ty::Float(_) | Ty::Bool | Ty::Char | Ty::Ptr { .. } => false,
            Ty::Array { elem, .. } => self.value_init_runs_code(elem),
            Ty::Named { sym, .. } => match self.table.get(*sym) {
                Some(ItemSig::Enum { .. }) => false,
                Some(ItemSig::Struct(s)) if s.ctors.is_empty() && s.base.is_none() => {
                    (0..s.fields.len()).any(|i| self.default_runs_code(*sym, i))
                }
                _ => true,
            },
            _ => true,
        }
    }
}
