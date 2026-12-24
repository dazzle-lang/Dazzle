//! `==` and `!=` of two arrays of one length (spec §11.2, D-0230).

use super::*;

const LEFT: &str = "left·eq";
const RIGHT: &str = "right·eq";
const SAME: &str = "same·eq";
const AT: &str = "at·eq";

impl Body<'_, '_> {
    /// `a == b` on arrays, their elements compared in order by the `==` of their type, up to
    /// the first two that differ:
    ///
    /// ```text
    /// { let left = &a; let right = &b; let mut same = true; let mut at = 0
    ///   while same and at < N { same = left[at] == right[at]; at += 1 }
    ///   same }
    /// ```
    ///
    /// Written out here, rather than left to the backend as a number's `==` is, so every later
    /// phase sees what runs: an element's `Eq` is a call like any other, instantiated, checked
    /// by `#[no_heap]` and by the threads' rules, and a float's `==` is IEEE's, not its `Eq`'s.
    /// No source can write these names.
    pub(super) fn compare_arrays(
        &mut self,
        op: BinaryOp,
        a: &Checked,
        b: &Checked,
        (lhs, rhs): (&Expr, &Expr),
        e: &Expr,
    ) -> Checked {
        let Ty::Array { len, elem } = a.ty.peeled_refs().clone() else {
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        };
        self.push();
        let mut stmts = Vec::new();
        // Referred to, so nothing is copied or moved.
        for (name, side, at) in [(LEFT, a, lhs.span), (RIGHT, b, rhs.span)] {
            let held = match side.ty {
                Ty::Ref { .. } => side.clone(),
                _ => {
                    let kind =
                        hir::ExprKind::Ref { mutable: false, place: side.id, temporary: false };
                    self.hir.expr(at, Ty::reference(false, side.ty.clone()), kind)
                }
            };
            let local = self.bind(name, held.ty.clone(), false, LocalKind::Let, at);
            let held = hir::StmtKind::Let { local: Some(local), init: Some(held.id) };
            stmts.push(self.hir.stmt(at, held));
        }
        let first = self.hir.expr(e.span, Ty::Bool, hir::ExprKind::Bool(true));
        let same = self.bind(SAME, Ty::Bool, true, LocalKind::Let, e.span);
        let first = hir::StmtKind::Let { local: Some(same), init: Some(first.id) };
        stmts.push(self.hir.stmt(e.span, first));
        let usize_ty = Ty::Int(IntTy::Usize);
        let zero = self.hir.expr(e.span, usize_ty.clone(), hir::ExprKind::Int(0));
        let at = self.bind(AT, usize_ty, true, LocalKind::Let, e.span);
        let zero = hir::StmtKind::Let { local: Some(at), init: Some(zero.id) };
        stmts.push(self.hir.stmt(e.span, zero));

        let before = self.cx.diags.len();
        let compare = compare_loop(len, lhs.span, rhs.span, e.span);
        stmts.push(self.stmt(&compare));
        let refused =
            self.cx.diags.iter().skip(before).any(|d| d.severity == dz_diag::Severity::Error);
        let answer = self.hir.expr(e.span, Ty::Bool, hir::ExprKind::Local(same));
        stmts.push(self.hir.stmt(e.span, hir::StmtKind::Expr(answer.id)));
        self.pop();
        if refused {
            // Said of the two arrays: no source has the element's comparison (invariant 5).
            self.cx.diags.truncate(before);
            let shown = self.cx.name_of(a.ty.peeled_refs());
            let mut element = &*elem;
            while let Ty::Array { elem, .. } = element {
                element = elem;
            }
            let element = self.cx.name_of(element);
            let o = op.as_str();
            self.cx.error_help(
                codes::UNSATISFIED_BOUND,
                e.span,
                format!("`{o}` cannot be applied to `{shown}`"),
                format!("`{element}` has no `==`"),
                format!(
                    "`{o}` compares two arrays by the `==` of their elements (spec §11.2), and \
                     `{element}` has none: a struct or union has one by its `impl Eq`, a type \
                     parameter by its bound `Eq`, and an optional, a slice or a tuple has none"
                ),
            );
            return self.mk(e, Ty::Bool, hir::ExprKind::Error);
        }
        let block = self.hir.block(e.span, stmts);
        let block = self.mk(e, Ty::Bool, hir::ExprKind::Block(block));
        match op {
            BinaryOp::Ne => {
                self.mk(e, Ty::Bool, hir::ExprKind::Unary { op: UnaryOp::Not, operand: block.id })
            }
            _ => block,
        }
    }
}

/// `while same and at < len { same = left[at] == right[at]; at += 1 }`.
fn compare_loop(len: u64, left: Span, right: Span, span: Span) -> Stmt {
    let name = |name: &str, span: Span| {
        let name = Ident { span, name: name.to_owned() };
        let segment = PathSegment { span, name, generics: Vec::new() };
        Expr { span, kind: ExprKind::Path(Path { span, segments: vec![segment] }) }
    };
    let int = |n: u64| Expr { span, kind: ExprKind::Int(n.to_string()) };
    let binary = |op, lhs: Expr, rhs: Expr| Expr {
        span,
        kind: ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) },
    };
    let element = |of: &str, at: Span| Expr {
        span: at,
        kind: ExprKind::Index { base: Box::new(name(of, at)), index: Box::new(name(AT, span)) },
    };
    let assign = |target: Expr, op, value: Expr| Stmt {
        span,
        docs: Default::default(),
        kind: StmtKind::Assign { target, op, value },
    };
    let elements = binary(BinaryOp::Eq, element(LEFT, left), element(RIGHT, right));
    let stmts = vec![
        assign(name(SAME, span), AssignOp::Assign, elements),
        assign(name(AT, span), AssignOp::Add, int(1)),
    ];
    let more = binary(BinaryOp::Lt, name(AT, span), int(len));
    Stmt {
        span,
        docs: Default::default(),
        kind: StmtKind::While(WhileStmt {
            span,
            label: None,
            cond: binary(BinaryOp::And, name(SAME, span), more),
            body: Block { span, stmts },
            is_loop: false,
            keyword: span,
        }),
    }
}
