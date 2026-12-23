//! The arrays and values a constant or a default takes a view of, made constants of their own
//! (T-0771).
//!
//! `const R: &[]i32 = &[1, 2, 3]`, a field's default `&[7, 8]` and a parameter's `&[1, 2]` are
//! each computed in a function of its own, which hands back the view. `&` holds what it is
//! written on to the end of the block it is in, and here that block is the function's, so the
//! view was of a local that was gone. What it views is lifted out: `[1, 2, 3]` becomes a
//! constant with no name in the source, one object for the whole program where it is built
//! from constants (`storage::constant_object`), and the view is of that.
//!
//! Only a value written with nothing but constants is lifted. The ownership checks refuse a
//! view of any other that a constant or a default hands back (`DZ0553`).

use std::collections::HashSet;

use dz_hir::ty::Ty;
use dz_hir::{
    Block, BlockId, Body, BodyOwner, Expr, ExprId, ExprKind, OrClause, Stmt, StmtId, StmtKind,
};
use dz_resolve::SymbolId;

use crate::storage::{arrays_viewed, single_expr};
use crate::TypeTable;

/// Whether `owner` is a constant [`lift`] made.
pub fn is_lifted(owner: &BodyOwner) -> bool {
    matches!(owner, BodyOwner::AssocConst { name, .. } if is_lifted_name(name))
}

/// Whether `name` is one [`lift`] gave. No name in the source has a `.` in it.
pub fn is_lifted_name(name: &str) -> bool {
    name.contains('.')
}

/// Whether `owner`'s body is a value computed in a function of its own, which hands it back.
pub fn is_value(owner: &BodyOwner) -> bool {
    matches!(
        owner,
        BodyOwner::Const(_)
            | BodyOwner::AssocConst { .. }
            | BodyOwner::FieldDefault { .. }
            | BodyOwner::PayloadDefault { .. }
    )
}

/// `body` with the expression `e` of it as its whole value: a parameter's default, computed in
/// a function of its own, or a value lifted out.
pub fn value_body(body: &Body, e: ExprId) -> Body {
    let mut b = body.clone();
    b.params.clear();
    b.param_defaults.clear();
    b.lifted.clear();
    b.base_init = None;
    b.fallible = false;
    let span = b.expr(e).span;
    let stmt = StmtId(b.stmts.len() as u32);
    b.stmts.push(Stmt { span, kind: StmtKind::Expr(e) });
    let root = BlockId(b.blocks.len() as u32);
    b.blocks.push(Block { span, stmts: vec![stmt] });
    b.root = root;
    b.ret = b.expr(e).ty.clone();
    b
}

/// A body of `ctor`'s own that is one `t` at its defaults: the constructor called with its
/// parameters at theirs, which the C asks for where no expression of the program builds it.
pub fn made_body(ctor: &Body, t: Ty) -> Body {
    let mut b = ctor.clone();
    let e = ExprId(b.exprs.len() as u32);
    b.exprs.push(Expr { span: b.span, ty: t, kind: ExprKind::Defaults });
    value_body(&b, e)
}

/// The body of the parameter's default `e`, one of `body.param_defaults`. An array, or a
/// reference to one, where the parameter is a slice is converted there, where the array is.
pub fn default_body(body: &Body, e: ExprId) -> Body {
    let mut b = value_body(body, e);
    // `self` is a parameter and has no place in the list of defaults.
    let first = body.params.len().saturating_sub(body.param_defaults.len());
    let at = body.param_defaults.iter().position(|d| *d == Some(e));
    if let Some(p) = at.and_then(|i| body.params.get(first + i)) {
        let wanted = &body.local(*p).ty;
        if makes_slice(wanted, body.ty(e)) {
            b.ret = wanted.clone();
        }
    }
    b
}

/// Each default of `body`'s parameters as a value of its own, for the ownership checks: a body
/// that hands it back, as a field's default is.
pub fn default_values(body: &Body, table: &TypeTable) -> Vec<Body> {
    let defaults: Vec<ExprId> = body.param_defaults.iter().flatten().copied().collect();
    let Some((owner, name)) = names(&body.owner, table).filter(|_| !defaults.is_empty()) else {
        return Vec::new();
    };
    let value = |e| {
        let mut b = default_body(body, e);
        b.owner = BodyOwner::AssocConst { owner, name: name.clone() };
        b
    };
    defaults.into_iter().map(value).collect()
}

/// Whether an array in a value of type `from` is turned into a slice `to` wants there.
pub fn makes_slice(to: &Ty, from: &Ty) -> bool {
    match (to, from) {
        (Ty::Tuple(to), Ty::Tuple(from)) => to.iter().zip(from).any(|(t, f)| makes_slice(t, f)),
        (Ty::Optional(to), Ty::Optional(from)) => makes_slice(to, from),
        (Ty::Optional(to), from) => makes_slice(to, from),
        (to, from) => {
            matches!(to.peeled_refs(), Ty::Slice { .. } | Ty::ConstSlice(_))
                && matches!(from.peeled_refs(), Ty::Array { .. })
        }
    }
}

/// Whether a value of type `from` is converted where a `to` is declared, `static S: i32? = 5`:
/// an array made a slice, a `T` wrapped in its `T?`, a handle to a derived struct made one to
/// its base (spec §5.3, §9.1, §7.3). Its body then hands back a `to`, as a `let` of that type
/// holds one: what reads it was given a `T` (T-0811). A reference is converted where it is read.
pub fn converts(to: &Ty, from: &Ty) -> bool {
    if to.is_wildcard() || from.is_wildcard() {
        return false;
    }
    match (to, from) {
        _ if makes_slice(to, from) => true,
        (Ty::Tuple(to), Ty::Tuple(from)) => to.iter().zip(from).any(|(t, f)| converts(t, f)),
        (Ty::Array { elem: to, .. }, Ty::Array { elem: from, .. }) => converts(to, from),
        (Ty::Optional(to), Ty::Optional(from)) => converts(to, from),
        (Ty::Optional(_), _) => true,
        (Ty::Named { .. }, Ty::Named { .. }) => to != from,
        _ => false,
    }
}

/// Lifts out what `body`'s value, or the defaults of its parameters, take views of.
pub fn lift(body: &mut Body, table: &TypeTable) {
    let values: Vec<ExprId> = if is_value(&body.owner) {
        single_expr(body).into_iter().collect()
    } else {
        body.param_defaults.iter().flatten().copied().collect()
    };
    if values.is_empty() {
        return;
    }
    let Some((owner, prefix)) = names(&body.owner, table) else { return };
    let mut found = Vec::new();
    {
        let viewed = arrays_viewed(body, table);
        let mut finder = Finder { body, table, viewed, found: &mut found };
        values.iter().for_each(|e| finder.look(*e));
    }
    // What a value lifted out views itself is lifted before it, so its copy names that.
    for (n, e) in found.into_iter().enumerate() {
        let name = format!("{prefix}.{n}");
        let at = &mut body.exprs[e.index()];
        let made =
            std::mem::replace(&mut at.kind, ExprKind::AssocConst { owner, name: name.clone() });
        let mut own = value_body(body, e);
        own.exprs[e.index()].kind = made;
        own.owner = BodyOwner::AssocConst { owner, name };
        own.span = own.expr(e).span;
        own.ret = Ty::Void;
        body.lifted.push(own);
    }
}

/// The declaration a value lifted out of `owner`'s body is named under, and its name's start.
fn names(owner: &BodyOwner, table: &TypeTable) -> Option<(SymbolId, String)> {
    Some(match owner {
        BodyOwner::Const(sym) | BodyOwner::Fn(sym) => (*sym, "value".to_owned()),
        BodyOwner::AssocConst { owner, name } => (*owner, name.clone()),
        BodyOwner::FieldDefault { owner, index } => (*owner, format!("field{index}")),
        BodyOwner::PayloadDefault { owner, variant, index } => {
            (*owner, format!("payload{variant}_{index}"))
        }
        BodyOwner::Method { owner, name } | BodyOwner::TraitDefaults { owner, name } => {
            (*owner, format!("fn {name}"))
        }
        BodyOwner::Ctor { owner, index } => (*owner, format!("ctor{index}")),
        BodyOwner::ImplMethod { imp, name } => {
            let i = table.impls().get(*imp as usize)?;
            let owner = match &i.self_ty {
                Ty::Named { sym, .. } => *sym,
                _ => i.trait_ref.trait_sym,
            };
            (owner, format!("impl{imp} {name}"))
        }
        BodyOwner::Copy(_)
        | BodyOwner::Drop(_)
        | BodyOwner::Static(_)
        | BodyOwner::Closure { .. } => return None,
    })
}

struct Finder<'a> {
    body: &'a Body,
    table: &'a TypeTable,
    viewed: HashSet<ExprId>,
    found: &'a mut Vec<ExprId>,
}

impl Finder<'_> {
    /// Finds what `e` and its parts take views of, innermost first.
    fn look(&mut self, e: ExprId) {
        parts(self.body.expr(e)).into_iter().for_each(|p| self.look(p));
        self.look_in_blocks(e);
        let place = match self.body.expr(e).kind {
            // Written through, a `&mut` would change every reader's, so it stays a
            // temporary, and one that would be handed back is refused.
            ExprKind::Ref { mutable: false, temporary: false, place } => place,
            ExprKind::SliceRange { base, .. } if matches!(self.body.ty(base), Ty::Array { .. }) => {
                base
            }
            _ if self.viewed.contains(&e) => e,
            _ => return,
        };
        let mut root = place;
        while let ExprKind::Field { base, .. }
        | ExprKind::TupleIndex { base, .. }
        | ExprKind::Index { base, .. } = self.body.expr(root).kind
        {
            root = base;
        }
        let ty = self.body.ty(root);
        let named_array =
            matches!(self.body.expr(root).kind, ExprKind::Const(_) | ExprKind::AssocConst { .. })
                && matches!(ty, Ty::Array { .. });
        if named_array
            || matches!(ty, Ty::Ref { .. } | Ty::Ptr { .. } | Ty::Slice { .. })
            || ty.has_params()
            || self.table.needs_drop(ty)
            || !self.constant(root)
            || self.found.contains(&root)
        {
            return;
        }
        self.found.push(root);
    }

    /// Looks in the blocks `e` is made of: `if WIDE { &[1, 2] } else { &[3] }`.
    fn look_in_blocks(&mut self, e: ExprId) {
        let body = self.body;
        let blocks: Vec<BlockId> = match &body.expr(e).kind {
            ExprKind::Block(b) => vec![*b],
            ExprKind::If { cond, then, else_branch } => {
                self.look(*cond);
                std::iter::once(*then).chain(*else_branch).collect()
            }
            ExprKind::Switch { subject, arms, default } => {
                self.look(*subject);
                arms.iter().map(|a| a.body).chain(*default).collect()
            }
            ExprKind::Or { operand, clause } => {
                self.look(*operand);
                match clause {
                    OrClause::Value(v) => {
                        self.look(*v);
                        return;
                    }
                    OrClause::Block { body, .. } => vec![*body],
                    _ => return,
                }
            }
            _ => return,
        };
        for b in blocks {
            for s in &body.block(b).stmts {
                if let StmtKind::Expr(e) | StmtKind::Let { init: Some(e), .. } = body.stmt(*s).kind
                {
                    self.look(e);
                }
            }
        }
    }

    /// Whether `e` is written with nothing but constants. What a constant it names is built
    /// from is for `storage::constant_object` to say, once every module is checked.
    fn constant(&self, e: ExprId) -> bool {
        let ex = self.body.expr(e);
        match &ex.kind {
            ExprKind::Int(_)
            | ExprKind::Float(_)
            | ExprKind::Bool(_)
            | ExprKind::Char(_)
            | ExprKind::Str(_)
            | ExprKind::Null
            | ExprKind::NoneOpt
            | ExprKind::EnumVariant { .. }
            | ExprKind::FnItem { .. }
            | ExprKind::MethodItem { .. }
            | ExprKind::TypeQuery { .. }
            | ExprKind::Const(_)
            | ExprKind::AssocConst { .. } => true,
            ExprKind::Unary { .. }
            | ExprKind::Cast { .. }
            | ExprKind::Binary { .. }
            | ExprKind::ArrayLit(_)
            | ExprKind::Tuple(_)
            | ExprKind::StructLit { .. }
            | ExprKind::UnionVariant { .. }
            | ExprKind::Field { .. }
            | ExprKind::TupleIndex { .. }
            | ExprKind::Index { .. }
            | ExprKind::SliceRange { .. }
            | ExprKind::Ref { mutable: false, .. } => {
                parts(ex).into_iter().all(|p| self.constant(p))
            }
            _ => false,
        }
    }
}

/// The parts of a value written as one expression, a call's arguments among them.
fn parts(e: &Expr) -> Vec<ExprId> {
    match &e.kind {
        ExprKind::Unary { operand, .. } | ExprKind::Cast { operand, .. } => vec![*operand],
        ExprKind::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
        ExprKind::ArrayLit(parts) | ExprKind::Tuple(parts) => parts.clone(),
        ExprKind::StructLit { fields, .. } => fields.iter().flatten().copied().collect(),
        ExprKind::UnionVariant { payload, .. } => payload.iter().flatten().copied().collect(),
        ExprKind::Field { base, .. } | ExprKind::TupleIndex { base, .. } => vec![*base],
        ExprKind::Index { base, index } => vec![*base, *index],
        ExprKind::SliceRange { base, start, end } => {
            std::iter::once(*base).chain(*start).chain(*end).collect()
        }
        ExprKind::Ref { place, .. } => vec![*place],
        ExprKind::Call { args, .. } => args.clone(),
        ExprKind::Move(inner) => vec![*inner],
        _ => Vec::new(),
    }
}
