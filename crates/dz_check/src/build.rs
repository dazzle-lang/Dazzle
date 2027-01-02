//! Building the HIR while checking (spec §17.1, `dz_hir`).
//!
//! The checker already computes every type the HIR stores, so it builds the tree as it
//! goes rather than handing the job to a second pass that would have to recompute them and
//! could disagree. This module is only the arenas and the push helpers; the decisions live
//! in `check.rs` next to the rule each one enforces.

use std::collections::HashMap;

use dz_hir::ty::{FloatTy, Ty};
use dz_hir::{self as hir, BlockId, BodyOwner, ExprId, LocalId, LocalKind, StmtId};
use dz_resolve::SymbolId;
use dz_span::{FileId, Span};

/// An expression's type together with the node the checker built for it.
///
/// Checking and building are one traversal, so every rule returns both: the type for the
/// rule that consumes it, the id for the parent node being built.
#[derive(Clone, Debug)]
pub(crate) struct Checked {
    pub ty: Ty,
    pub id: ExprId,
}

/// A block's type together with the node the checker built for it.
#[derive(Clone, Debug)]
pub(crate) struct CheckedBlock {
    pub ty: Ty,
    pub id: BlockId,
}

/// A saved position in a [`BodyBuilder`]'s arenas.
#[derive(Clone, Copy)]
pub(crate) struct Mark {
    exprs: usize,
    stmts: usize,
    blocks: usize,
    locals: usize,
    closures: usize,
    captured: usize,
}

/// The arenas of one body under construction.
pub(crate) struct BodyBuilder {
    owner: BodyOwner,
    file: FileId,
    span: Span,
    params: Vec<LocalId>,
    param_defaults: Vec<Option<ExprId>>,
    ret: Ty,
    locals: Vec<hir::Local>,
    exprs: Vec<hir::Expr>,
    stmts: Vec<hir::Stmt>,
    blocks: Vec<hir::Block>,
    base_init: Option<ExprId>,
    unsafe_blocks: Vec<BlockId>,
    clones: Vec<ExprId>,
    method_keys: Vec<(ExprId, String)>,
    /// Arguments that run in another order than they are passed in, by the arguments as
    /// passed: the call is found by them when the body is finished ([`hir::Body::arg_orders`]).
    arg_orders: Vec<(Vec<ExprId>, Vec<u32>)>,
    /// Each argument passed by name, with its label: the call is found by it at the end.
    labels: Vec<(ExprId, hir::ArgLabel)>,
    /// Each sum of constants, `LIMIT + 1`, as it is written: whether it fits is asked once the
    /// body is finished, since a later use may still give it its type (T-1639).
    pub(crate) constant_sums: Vec<(ExprId, dz_ast::Expr)>,
    pub(crate) pack_param: Option<LocalId>,
    /// The closures checked in this body so far (spec §7.8).
    pub(crate) closures: Vec<hir::Body>,
    /// For a closure's body, how many of its first parameters are captures.
    pub(crate) captures: usize,
    /// For a closure's body, what it has captured so far: which name of the closure's
    /// table of the places around it (`Slot::Capture`), the parameter that holds it, and
    /// whether the body writes it (spec §7.8).
    pub(crate) captured: Vec<Captured>,
    /// For a closure's body, its type's clauses.
    pub(crate) closure_kills: Option<dz_hir::ty::FnKills>,
}

/// One place a closure captured.
#[derive(Clone, Copy)]
pub(crate) struct Captured {
    pub(crate) source: usize,
    pub(crate) local: LocalId,
    pub(crate) written: bool,
}

impl BodyBuilder {
    pub(crate) fn new(owner: BodyOwner, file: FileId, span: Span, ret: Ty) -> BodyBuilder {
        BodyBuilder {
            owner,
            file,
            span,
            params: Vec::new(),
            param_defaults: Vec::new(),
            ret,
            locals: Vec::new(),
            exprs: Vec::new(),
            stmts: Vec::new(),
            blocks: Vec::new(),
            base_init: None,
            unsafe_blocks: Vec::new(),
            pack_param: None,
            clones: Vec::new(),
            method_keys: Vec::new(),
            arg_orders: Vec::new(),
            labels: Vec::new(),
            constant_sums: Vec::new(),
            closures: Vec::new(),
            captures: 0,
            captured: Vec::new(),
            closure_kills: None,
        }
    }

    /// The type a value body's value is converted to: a field's default whose value is an
    /// array, where the field is a slice, is that slice, made where the array is (T-0436).
    pub(crate) fn set_ret(&mut self, ret: Ty) {
        self.ret = ret;
    }

    /// Each type this body gives a generic, or builds a default of: what decides in an instance
    /// whether it needs the main thread (spec §22.5, T-1160).
    pub(crate) fn types_given(&self) -> Vec<&Ty> {
        fn of<'a>(exprs: &'a [hir::Expr], out: &mut Vec<&'a Ty>) {
            use hir::{Callee, ExprKind};
            for e in exprs {
                match &e.kind {
                    ExprKind::Call { callee, .. } => match callee {
                        Callee::Fn { type_args, .. } => out.extend(type_args),
                        Callee::Assoc { type_args, method_args, .. } => {
                            out.extend(type_args.iter().chain(method_args))
                        }
                        Callee::Method { recv, method_args, .. } => {
                            out.extend(method_args);
                            out.push(&exprs[recv.index()].ty);
                        }
                        Callee::Ctor { .. } | Callee::TraitFn { .. } => out.push(&e.ty),
                        Callee::BaseMethod { .. } | Callee::Value(_) => {}
                    },
                    ExprKind::FnItem { type_args, .. } => out.extend(type_args),
                    ExprKind::MethodItem { owner_args, method_args, .. } => {
                        out.extend(owner_args.iter().chain(method_args))
                    }
                    ExprKind::Defaults | ExprKind::StructLit { .. } => out.push(&e.ty),
                    _ => {}
                }
            }
        }
        let mut out = Vec::new();
        of(&self.exprs, &mut out);
        let mut next: Vec<&hir::Body> = self.closures.iter().collect();
        while let Some(c) = next.pop() {
            of(&c.exprs, &mut out);
            next.extend(&c.closures);
        }
        out
    }

    /// Record which overload of a method name the call `e` reached (T-0017).
    pub(crate) fn mark_method_key(&mut self, e: ExprId, key: String) {
        self.method_keys.push((e, key));
    }

    /// Record that the arguments `args`, passed in that order, run in the order `order`
    /// gives (spec §7.2): the call that passes them, or the literal whose fields they are, is
    /// found when the body is finished.
    pub(crate) fn mark_arg_order(&mut self, args: Vec<ExprId>, order: Vec<u32>) {
        self.arg_orders.push((args, order));
    }

    /// Record that `arg` is passed by the name of the callee's parameter `param`.
    pub(crate) fn mark_label(&mut self, arg: ExprId, param: usize, name: &dz_ast::Ident) {
        let (name, span) = (name.name.clone(), name.span);
        self.labels.push((arg, hir::ArgLabel { call: None, param: param as u32, name, span }));
    }

    /// Record that `e` is a read written `a.clone()` (spec §6.3, D-0106).
    pub(crate) fn mark_clone(&mut self, e: ExprId) {
        self.clones.push(e);
    }

    /// Whether `e` is one already.
    pub(crate) fn is_clone(&self, e: ExprId) -> bool {
        self.clones.contains(&e)
    }

    /// Record that `b` was written `unsafe { … }` (spec §5.2).
    pub(crate) fn mark_unsafe(&mut self, b: BlockId) {
        self.unsafe_blocks.push(b);
    }

    /// Record a constructor's `: Base(…)` (spec §7.3, 18.32). It lives in this body's
    /// arena so its arguments can name the constructor's parameters, but outside `root`,
    /// because C++ runs it before the body.
    pub(crate) fn set_base_init(&mut self, e: ExprId) {
        self.base_init = Some(e);
    }

    /// Where this body's first `return` is written, `or return` included: past it, a
    /// statement may not have run.
    pub(crate) fn first_return(&self) -> Option<u32> {
        self.exprs
            .iter()
            .filter(|e| matches!(e.kind, hir::ExprKind::Return(_)))
            .map(|e| e.span.start)
            .min()
    }

    /// Whose body this is.
    pub(crate) fn owner(&self) -> &BodyOwner {
        &self.owner
    }

    /// Is this body a constructor's? Only a constructor builds its base.
    pub(crate) fn owner_is_ctor(&self) -> bool {
        matches!(self.owner, BodyOwner::Ctor { .. })
    }

    /// Push a node. The type is stored exactly as the checker concluded it, *including*
    /// an untyped literal type: `0` in `0..xs.len` is still `{integer}` at this point, and
    /// defaulting it here would decide it is `i32` before the range ever sees `usize`.
    /// [`BodyBuilder::finish`] settles whatever is still untyped once checking is done.
    pub(crate) fn expr(&mut self, span: Span, ty: Ty, kind: hir::ExprKind) -> Checked {
        let id = ExprId(self.exprs.len() as u32);
        self.exprs.push(hir::Expr { span, ty: ty.clone(), kind });
        Checked { ty, id }
    }

    /// Give a node the type that was only known after it was built: a `none` arm, typed by
    /// the arms it was joined with (spec §9.1, 18.53).
    pub(crate) fn set_expr_type(&mut self, id: ExprId, ty: Ty) {
        self.exprs[id.index()].ty = ty;
    }

    /// How a local was introduced.
    pub(crate) fn local_kind(&self, id: LocalId) -> LocalKind {
        self.locals[id.index()].kind
    }

    /// Where a local is bound.
    pub(crate) fn local_span(&self, id: LocalId) -> Span {
        self.locals[id.index()].span
    }

    /// A local's type, as it was declared.
    pub(crate) fn local_ty(&self, id: LocalId) -> &Ty {
        &self.locals[id.index()].ty
    }

    /// What a node already built turned out to be.
    pub(crate) fn kind(&self, id: ExprId) -> &hir::ExprKind {
        &self.exprs[id.index()].kind
    }

    /// What a statement already built turned out to be.
    pub(crate) fn stmt_kind(&self, id: StmtId) -> &hir::StmtKind {
        &self.stmts[id.index()].kind
    }

    /// A node's type, as it was built.
    pub(crate) fn ty(&self, id: ExprId) -> &Ty {
        &self.exprs[id.index()].ty
    }

    /// Where a node was written.
    pub(crate) fn span(&self, id: ExprId) -> Span {
        self.exprs[id.index()].span
    }

    /// A local's name.
    pub(crate) fn local_name(&self, id: LocalId) -> &str {
        &self.locals[id.index()].name
    }

    /// The value of a block that is nothing but one expression — `unsafe { &mut X }`.
    pub(crate) fn block_value(&self, id: BlockId) -> Option<ExprId> {
        match self.blocks[id.index()].stmts.as_slice() {
            [only] => match self.stmts[only.index()].kind {
                hir::StmtKind::Expr(e) => Some(e),
                _ => None,
            },
            _ => None,
        }
    }

    /// What the calls in a block that starts with a binding of `made` are given, in order: the
    /// elements of a collection's literal. `None` for any other block.
    pub(crate) fn literal_elements(&self, id: BlockId, made: &str) -> Option<Vec<ExprId>> {
        let (first, rest) = self.blocks[id.index()].stmts.split_first()?;
        match &self.stmts[first.index()].kind {
            hir::StmtKind::Let { local: Some(l), .. } if self.local_name(*l) == made => {}
            _ => return None,
        }
        let calls = rest.iter().filter_map(|s| match self.stmts[s.index()].kind {
            hir::StmtKind::Expr(e) => Some(self.kind(e)),
            _ => None,
        });
        let given = calls.filter_map(|k| match k {
            hir::ExprKind::Call { args, .. } => Some(args),
            _ => None,
        });
        Some(given.flatten().copied().collect())
    }

    /// The value of a block whose last statement is an expression: an arm's value.
    pub(crate) fn block_tail(&self, id: BlockId) -> Option<ExprId> {
        let last = self.blocks[id.index()].stmts.last()?;
        match self.stmts[last.index()].kind {
            hir::StmtKind::Expr(e) => Some(e),
            _ => None,
        }
    }

    pub(crate) fn stmt(&mut self, span: Span, kind: hir::StmtKind) -> StmtId {
        let id = StmtId(self.stmts.len() as u32);
        self.stmts.push(hir::Stmt { span, kind });
        id
    }

    pub(crate) fn block(&mut self, span: Span, stmts: Vec<StmtId>) -> BlockId {
        let id = BlockId(self.blocks.len() as u32);
        self.blocks.push(hir::Block { span, stmts });
        id
    }

    /// Put `stmt` before what the block has.
    pub(crate) fn prepend_stmt(&mut self, id: BlockId, stmt: StmtId) {
        self.blocks[id.index()].stmts.insert(0, stmt);
    }

    /// Fill in a block reserved earlier. Needed where a block has to exist before its
    /// contents do, e.g. an `else` branch built from an already-checked expression.
    pub(crate) fn set_block_stmts(&mut self, id: BlockId, stmts: Vec<StmtId>) {
        self.blocks[id.index()].stmts = stmts;
    }

    pub(crate) fn local(
        &mut self,
        name: &str,
        ty: Ty,
        mutable: bool,
        span: Span,
        kind: LocalKind,
    ) -> LocalId {
        let id = LocalId(self.locals.len() as u32);
        self.locals.push(hir::Local { name: name.to_owned(), ty, mutable, span, kind });
        if kind == LocalKind::Param {
            self.params.push(id);
        }
        id
    }

    /// A closure's captures made its first parameters, each typed `&T`, or `&mut T` where the
    /// body writes it, and every node naming one typed as its parameter now is (spec §7.8).
    pub(crate) fn settle_captures(&mut self) {
        let caps: Vec<LocalId> = self.captured.iter().map(|c| c.local).collect();
        for c in &self.captured {
            let ty = match &self.locals[c.local.index()].ty {
                Ty::Ref { inner, .. } => Ty::Ref { mutable: c.written, inner: inner.clone() },
                other => other.clone(),
            };
            self.locals[c.local.index()].ty = ty;
        }
        for e in &mut self.exprs {
            if let hir::ExprKind::Local(l) = e.kind {
                if caps.contains(&l) {
                    e.ty = self.locals[l.index()].ty.clone();
                }
            }
        }
        let rest: Vec<LocalId> =
            self.params.iter().copied().filter(|p| !caps.contains(p)).collect();
        self.params = caps.iter().copied().chain(rest).collect();
        self.param_defaults = vec![None; self.params.len()];
        self.captures = caps.len();
    }

    /// Record a parameter's default-argument expression, in parameter order.
    pub(crate) fn param_default(&mut self, default: Option<ExprId>) {
        self.param_defaults.push(default);
    }

    /// How many nodes have been built: the id the next one will have.
    pub(crate) fn expr_count(&self) -> usize {
        self.exprs.len()
    }

    /// How many locals have been bound: the id the next one will have.
    pub(crate) fn local_count(&self) -> usize {
        self.locals.len()
    }

    /// A point the arenas can be wound back to. See [`BodyBuilder::rollback`].
    pub(crate) fn mark(&self) -> Mark {
        Mark {
            exprs: self.exprs.len(),
            stmts: self.stmts.len(),
            blocks: self.blocks.len(),
            locals: self.locals.len(),
            closures: self.closures.len(),
            captured: self.captured.len(),
        }
    }

    /// Discard everything built since `mark`.
    ///
    /// Place analysis re-checks an expression that has already been checked, to work out
    /// whether it is assignable, and throws the answer away. Without this the arena would
    /// collect a duplicate subtree per query — nodes nothing points at, which every later
    /// pass would then have to know to ignore. Sound only because the ids being dropped
    /// were never handed out.
    pub(crate) fn rollback(&mut self, mark: Mark) {
        self.exprs.truncate(mark.exprs);
        self.stmts.truncate(mark.stmts);
        self.blocks.truncate(mark.blocks);
        self.locals.truncate(mark.locals);
        self.closures.truncate(mark.closures);
        self.captured.truncate(mark.captured);
        self.params.retain(|l| l.index() < mark.locals);
        self.clones.retain(|e| e.index() < mark.exprs);
        self.method_keys.retain(|(e, _)| e.index() < mark.exprs);
        self.arg_orders.retain(|(args, _)| args.iter().all(|e| e.index() < mark.exprs));
        self.labels.retain(|(arg, _)| arg.index() < mark.exprs);
        self.constant_sums.retain(|(e, _)| e.index() < mark.exprs);
    }

    /// The float literals whose type holds them only as infinity: each one's span and type.
    pub(crate) fn floats_past_type(&self) -> Vec<(Span, FloatTy)> {
        let past = |e: &hir::Expr| {
            let hir::ExprKind::Float(v) = e.kind else { return None };
            match e.ty {
                Ty::Float(FloatTy::F32) => (v as f32).is_infinite().then_some(FloatTy::F32),
                Ty::Float(FloatTy::F64) | Ty::FloatLit => v.is_infinite().then_some(FloatTy::F64),
                _ => None,
            }
        };
        self.exprs.iter().filter_map(|e| past(e).map(|t| (e.span, t))).collect()
    }

    /// The shifts by a literal that is negative, or not less than the width of what is shifted:
    /// each one's span, the count, and the width and type shifted (spec §5.1).
    /// `foreign` holds the imported integer constants, each a literal of its value.
    pub(crate) fn shifts_past_width(
        &self,
        foreign: &HashMap<SymbolId, i128>,
    ) -> Vec<(Span, i128, u32, Ty)> {
        let int = |id: ExprId| match self.exprs[id.index()].kind {
            hir::ExprKind::Int(v) => Some(v),
            hir::ExprKind::Const(sym) => foreign.get(&sym).copied(),
            _ => None,
        };
        let count = |id: ExprId| match self.exprs[id.index()].kind {
            hir::ExprKind::Unary { op: hir::UnaryOp::Neg, operand } => int(operand).map(|v| -v),
            _ => int(id),
        };
        let past = |shifted: ExprId, by: ExprId| {
            let ty = self.exprs[shifted.index()].ty.peeled_refs().defaulted();
            let Ty::Int(int) = ty else { return None };
            // A `usize` is as wide as the target's pointers: 64 at most.
            let (lo, hi) = int.range(64);
            let width = 128 - (hi - lo).leading_zeros();
            let by_count = count(by).filter(|n| *n < 0 || *n >= width as i128)?;
            Some((self.exprs[by.index()].span, by_count, width, ty))
        };
        let exprs = self.exprs.iter().filter_map(|e| match e.kind {
            hir::ExprKind::Binary {
                op: dz_ast::BinaryOp::Shl | dz_ast::BinaryOp::Shr,
                lhs,
                rhs,
            } => past(lhs, rhs),
            _ => None,
        });
        let stmts = self.stmts.iter().filter_map(|s| match s.kind {
            hir::StmtKind::Assign {
                target,
                op: dz_ast::AssignOp::Shl | dz_ast::AssignOp::Shr,
                value,
                ..
            } => past(target, value),
            _ => None,
        });
        exprs.chain(stmts).collect()
    }

    /// The integer literals no context typed, which `finish` makes `i32` (spec §2.5), whose
    /// value does not fit one: each one's span and value. `-5` with nothing to type it is a
    /// negation of `5`, read as the one literal `-5`, so `-2147483648` fits (T-0571). An
    /// imported constant, one of `foreign`, is a literal of its value, with its symbol.
    pub(crate) fn untyped_past_default(
        &self,
        foreign: &HashMap<SymbolId, i128>,
    ) -> Vec<(Span, i128, Option<SymbolId>)> {
        let (lo, hi) = (i32::MIN as i128, i32::MAX as i128);
        let int = |id: ExprId| match self.exprs[id.index()] {
            hir::Expr { ty: Ty::IntLit, kind: hir::ExprKind::Int(v), .. } => Some((v, None)),
            hir::Expr { ty: Ty::IntLit, kind: hir::ExprKind::Const(sym), .. } => {
                foreign.get(&sym).map(|v| (*v, Some(sym)))
            }
            _ => None,
        };
        let mut negated = std::collections::HashSet::new();
        // A literal `as` converts keeps its whole value, `18446744073709551615 as u64`
        // (T-0391): the conversion is what it is for, so it is not held to the default.
        let mut cast = std::collections::HashSet::new();
        for e in &self.exprs {
            if let hir::ExprKind::Cast { operand, explicit: true, .. } = e.kind {
                cast.insert(operand);
            }
        }
        let mut past = Vec::new();
        for (i, e) in self.exprs.iter().enumerate() {
            if let hir::ExprKind::Unary { op: hir::UnaryOp::Neg, operand } = e.kind {
                if let (Ty::IntLit, Some((v, named))) = (&e.ty, int(operand)) {
                    negated.insert(operand);
                    if (-v < lo || -v > hi) && !cast.contains(&ExprId(i as u32)) {
                        past.push((e.span, -v, named));
                    }
                }
            }
        }
        for (i, e) in self.exprs.iter().enumerate() {
            if negated.contains(&ExprId(i as u32)) || cast.contains(&ExprId(i as u32)) {
                continue;
            }
            if let Some((v, named)) = int(ExprId(i as u32)).filter(|(v, _)| *v < lo || *v > hi) {
                past.push((e.span, v, named));
            }
        }
        past
    }

    /// The type `e` has by now.
    pub(crate) fn type_of(&self, e: ExprId) -> &Ty {
        &self.exprs[e.index()].ty
    }

    /// Where something of type `void` is given as a value: a part of a tuple, an array, a struct
    /// or a union, an argument, an operator's side, or what a `&` is taken of (T-1552). A `let`
    /// of one is refused where it is checked.
    pub(crate) fn nothing_as_a_value(&self) -> Vec<Span> {
        use hir::ExprKind as K;
        let mut out: Vec<Span> = Vec::new();
        for e in &self.exprs {
            let parts: Vec<ExprId> = match &e.kind {
                K::Tuple(parts) | K::ArrayLit(parts) | K::Call { args: parts, .. } => parts.clone(),
                K::StructLit { fields, .. } | K::UnionVariant { payload: fields, .. } => {
                    fields.iter().flatten().copied().collect()
                }
                K::Ref { place, .. } => vec![*place],
                K::Binary { lhs, rhs, .. } => vec![*lhs, *rhs],
                _ => continue,
            };
            for p in parts {
                let part = &self.exprs[p.0 as usize];
                if matches!(part.ty, Ty::Void) && !out.contains(&part.span) {
                    out.push(part.span);
                }
            }
        }
        out
    }

    /// Finish the body. `root` is the block the function's statements went into, and
    /// `fallible` is the signature's `!->` (spec §9.1), which the return type alone
    /// cannot say since it holds only the success case.
    pub(crate) fn finish(mut self, root: BlockId, fallible: bool) -> hir::Body {
        // A node still holding `{integer}`/`{float}` here never met a typing context, so
        // its default is exactly what the language says it is (spec §2.5). Settling them
        // now is what lets the HIR promise that no consumer ever sees an untyped literal.
        for e in &mut self.exprs {
            if e.ty.is_untyped_literal() {
                e.ty = e.ty.defaulted();
            }
        }
        for l in &mut self.locals {
            if l.ty.is_untyped_literal() {
                l.ty = l.ty.defaulted();
            }
        }
        // Each recorded order, by the call that passes those arguments.
        let mut arg_orders = Vec::new();
        for (args, order) in &self.arg_orders {
            let made_of = |x: &hir::Expr| match &x.kind {
                hir::ExprKind::Call { args: a, .. } => a == args,
                hir::ExprKind::StructLit { fields, .. }
                | hir::ExprKind::UnionVariant { payload: fields, .. } => {
                    fields.iter().flatten().eq(args)
                }
                _ => false,
            };
            if let Some(i) = self.exprs.iter().position(made_of) {
                arg_orders.push((ExprId(i as u32), order.clone()));
            }
        }
        for (arg, label) in &mut self.labels {
            let passes = |x: &hir::Expr| matches!(&x.kind, hir::ExprKind::Call { args, .. } if args.contains(arg));
            label.call = self.exprs.iter().position(passes).map(|i| ExprId(i as u32));
        }
        hir::Body {
            owner: self.owner,
            file: self.file,
            span: self.span,
            params: self.params,
            param_defaults: self.param_defaults,
            ret: self.ret,
            fallible,
            locals: self.locals,
            exprs: self.exprs,
            stmts: self.stmts,
            blocks: self.blocks,
            root,
            base_init: self.base_init,
            unsafe_blocks: self.unsafe_blocks,
            clones: self.clones,
            method_keys: self.method_keys,
            arg_orders,
            labels: self.labels.into_iter().map(|(_, l)| l).collect(),
            held: Vec::new(),
            made: Vec::new(),
            lifted: Vec::new(),
            pack_param: self.pack_param,
            closures: self.closures,
            captures: self.captures,
            closure_kills: self.closure_kills,
            main_thread_need: None,
            copies: Default::default(),
        }
    }
}
