//! `==` and `!=` of two arrays of one length (spec §11.2, D-0230), and of two tuples (D-0287).

use super::*;

const LEFT: &str = "left·eq";
const RIGHT: &str = "right·eq";
const SAME: &str = "same·eq";
const AT: &str = "at·eq";

impl Body<'_, '_> {
    /// `a == b` on arrays or tuples, their elements compared in order by the `==` of their type, up
    /// to the first two that differ. A tuple's are written out, `left.0 == right.0 and …`; an
    /// array's are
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
    pub(super) fn compare_elements(
        &mut self,
        op: BinaryOp,
        a: &Checked,
        b: &Checked,
        (lhs, rhs): (&Expr, &Expr),
        e: &Expr,
    ) -> Checked {
        let of = a.ty.peeled_refs().clone();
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
        let before = self.cx.diags.len();
        let lacks = match &of {
            Ty::Array { len, elem } => {
                let answer = self.each_element(*len, (lhs.span, rhs.span), e.span, &mut stmts);
                stmts.push(answer);
                self.refused_since(before).then(|| (**elem).clone())
            }
            Ty::Tuple(parts) => {
                let (answer, lacks) = self.each_part(parts, (lhs.span, rhs.span), e.span);
                stmts.push(answer);
                lacks
            }
            _ => Some(of.clone()),
        };
        self.pop();
        if let Some(element) = lacks {
            // Said of the two values: no source has the element's comparison (invariant 5). Of an
            // array or a tuple in them, what was said of it names the element that has none.
            let inner = match element {
                Ty::Array { .. } | Ty::Tuple(_) => {
                    let said = self.cx.diags.iter().skip(before);
                    said.flat_map(|d| &d.labels).find(|l| l.primary).map(|l| l.message.clone())
                }
                _ => None,
            };
            self.cx.diags.truncate(before);
            let shown = self.cx.name_of(&of);
            let why =
                inner.unwrap_or_else(|| format!("`{}` has no `==`", self.cx.name_of(&element)));
            let o = op.as_str();
            self.cx.error_help(
                codes::UNSATISFIED_BOUND,
                e.span,
                format!("`{o}` cannot be applied to `{shown}`"),
                why,
                format!(
                    "`{o}` compares two arrays or two tuples by the `==` of what they hold (spec \
                     §11.2): a struct or union has one by its `impl Eq`, a type parameter by its \
                     bound `Eq`, and an optional or a slice has none"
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

    /// The statements that leave in `same` whether two arrays' elements are equal, and that as the last.
    fn each_element(
        &mut self,
        len: u64,
        (left, right): (Span, Span),
        at: Span,
        stmts: &mut Vec<hir::StmtId>,
    ) -> hir::StmtId {
        let usize_ty = Ty::Int(IntTy::Usize);
        let yes = self.hir.expr(at, Ty::Bool, hir::ExprKind::Bool(true));
        let zero = self.hir.expr(at, usize_ty.clone(), hir::ExprKind::Int(0));
        let same = self.bind(SAME, Ty::Bool, true, LocalKind::Let, at);
        let index = self.bind(AT, usize_ty, true, LocalKind::Let, at);
        for (local, init) in [(same, yes), (index, zero)] {
            let held = hir::StmtKind::Let { local: Some(local), init: Some(init.id) };
            stmts.push(self.hir.stmt(at, held));
        }
        let compare = compare_loop(len, left, right, at);
        stmts.push(self.stmt(&compare));
        let answer = self.hir.expr(at, Ty::Bool, hir::ExprKind::Local(same));
        self.hir.stmt(at, hir::StmtKind::Expr(answer.id))
    }

    /// `left.0 == right.0 and left.1 == right.1`, and the type of the first part that has no `==`.
    fn each_part(
        &mut self,
        parts: &[Ty],
        (left, right): (Span, Span),
        at: Span,
    ) -> (hir::StmtId, Option<Ty>) {
        let part = |of: &str, span: Span, i: usize| {
            let name = Ident { span, name: i.to_string() };
            let base = Box::new(local_named(of, span));
            Expr { span, kind: ExprKind::Field { base, name, generics: Vec::new() } }
        };
        let mut lacks = None;
        let mut all: Option<hir::ExprId> = None;
        for (i, ty) in parts.iter().enumerate() {
            let before = self.cx.diags.len();
            let (l, r) = (part(LEFT, left, i), part(RIGHT, right, i));
            let same = self.expr(&binary(BinaryOp::Eq, l, r, at), None);
            if self.refused_since(before) {
                lacks = Some(ty.clone());
                break;
            }
            all = Some(match all {
                None => same.id,
                Some(lhs) => {
                    let kind = hir::ExprKind::Binary { op: BinaryOp::And, lhs, rhs: same.id };
                    self.hir.expr(at, Ty::Bool, kind).id
                }
            });
        }
        // Two of no parts are equal.
        let all = all.unwrap_or_else(|| self.hir.expr(at, Ty::Bool, hir::ExprKind::Bool(true)).id);
        (self.hir.stmt(at, hir::StmtKind::Expr(all)), lacks)
    }

    fn refused_since(&self, before: usize) -> bool {
        self.cx.diags.iter().skip(before).any(|d| d.severity == dz_diag::Severity::Error)
    }
}

fn local_named(name: &str, span: Span) -> Expr {
    let name = Ident { span, name: name.to_owned() };
    let segment = PathSegment { span, name, generics: Vec::new() };
    Expr { span, kind: ExprKind::Path(Path { span, segments: vec![segment] }) }
}

fn binary(op: BinaryOp, lhs: Expr, rhs: Expr, span: Span) -> Expr {
    Expr { span, kind: ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) } }
}

/// `while same and at < len { same = left[at] == right[at]; at += 1 }`.
fn compare_loop(len: u64, left: Span, right: Span, span: Span) -> Stmt {
    let int = |n: u64| Expr { span, kind: ExprKind::Int(n.to_string()) };
    let element = |of: &str, at: Span| Expr {
        span: at,
        kind: ExprKind::Index {
            base: Box::new(local_named(of, at)),
            index: Box::new(local_named(AT, span)),
        },
    };
    let assign = |target: Expr, op, value: Expr| Stmt {
        span,
        docs: Default::default(),
        kind: StmtKind::Assign { target, op, value },
    };
    let elements = binary(BinaryOp::Eq, element(LEFT, left), element(RIGHT, right), span);
    let stmts = vec![
        assign(local_named(SAME, span), AssignOp::Assign, elements),
        assign(local_named(AT, span), AssignOp::Add, int(1)),
    ];
    let more = binary(BinaryOp::Lt, local_named(AT, span), int(len), span);
    Stmt {
        span,
        docs: Default::default(),
        kind: StmtKind::While(WhileStmt {
            span,
            label: None,
            cond: binary(BinaryOp::And, local_named(SAME, span), more, span),
            body: Block { span, stmts },
            is_loop: false,
            keyword: span,
        }),
    }
}
