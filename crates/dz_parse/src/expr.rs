//! Pratt expression parsing, with the precedence table from spec §11.1.

use dz_ast::*;
use dz_diag::codes;
use dz_lex::TokenKind;
use dz_span::Span;

use crate::Parser;

/// Left and right binding powers. Higher binds tighter; `(bp, bp + 1)` is left-associative.
///
/// Mirrors spec §11.1 read from the bottom up: `or` is loosest, `* / %` tightest of the
/// infix operators. Postfix (`.`, `()`, `[]`, `^`), the prefix operators and `as` bind
/// tighter still, in that order, and are handled before the infix loop rather than here.
fn infix_bp(k: TokenKind) -> Option<(u8, u8)> {
    use TokenKind::*;
    Some(match k {
        Or => (1, 2),
        PipePipe => (2, 3),
        AmpAmp => (3, 4),
        EqEq | BangEq | Lt | Gt | LtEq | GtEq => (4, 5),
        DotDot | DotDotEq => (5, 6),
        Pipe => (6, 7),
        CaretCaret => (7, 8),
        Amp => (8, 9),
        Shl | Shr => (9, 10),
        Plus | Minus => (10, 11),
        Star | Slash | Percent => (11, 12),
        // `use TokenKind::*` puts `None` in scope as the `none` literal token.
        _ => return Option::None,
    })
}

fn binary_op(k: TokenKind) -> Option<BinaryOp> {
    use TokenKind as T;
    Some(match k {
        T::Plus => BinaryOp::Add,
        T::Minus => BinaryOp::Sub,
        T::Star => BinaryOp::Mul,
        T::Slash => BinaryOp::Div,
        T::Percent => BinaryOp::Rem,
        T::Shl => BinaryOp::Shl,
        T::Shr => BinaryOp::Shr,
        T::Amp => BinaryOp::BitAnd,
        T::CaretCaret => BinaryOp::BitXor,
        T::Pipe => BinaryOp::BitOr,
        T::EqEq => BinaryOp::Eq,
        T::BangEq => BinaryOp::Ne,
        T::Lt => BinaryOp::Lt,
        T::Gt => BinaryOp::Gt,
        T::LtEq => BinaryOp::Le,
        T::GtEq => BinaryOp::Ge,
        T::AmpAmp => BinaryOp::And,
        T::PipePipe => BinaryOp::Or,
        _ => return None,
    })
}

/// `assert(…)`, whose one argument is a condition.
fn is_assert(callee: &Expr) -> bool {
    matches!(&callee.kind, ExprKind::Path(p) if p.segments.len() == 1 && p.segments[0].name.name == "assert")
}

impl<'a> Parser<'a> {
    pub(crate) fn parse_expr(&mut self) -> Expr {
        self.parse_expr_bp(0)
    }

    /// Parse where a `{` would start a block, not a struct literal (spec §7.3).
    pub(crate) fn parse_expr_no_struct(&mut self) -> Expr {
        self.no_struct_literal += 1;
        let e = self.parse_expr_bp(0);
        let e = self.not_an_assignment(e);
        self.no_struct_literal -= 1;
        e
    }

    fn parse_expr_bp(&mut self, min_bp: u8) -> Expr {
        let start = self.start();
        self.deeper(|p| p.parse_expr_here(min_bp))
            .unwrap_or_else(|| Expr { span: self.span_from(start), kind: ExprKind::Error })
    }

    fn parse_expr_here(&mut self, min_bp: u8) -> Expr {
        let start = self.start();
        let mut lhs = self.parse_prefix();
        lhs = self.parse_postfix(lhs);
        lhs = self.parse_casts(lhs);
        // The operator of `lhs` when this loop built it, not parentheses (`bare_op`).
        let mut lhs_op: Option<BinaryOp> = None;

        loop {
            // What is whole at its line's end is not carried on by the next line, though the lexer
            // wrote no terminator there: `let q = n as i32?` and then `-x` are two statements.
            if self.prev_hid_line_end() {
                break;
            }
            let mut op_kind = self.peek();
            // `a ^ b` is xor in C, C++ and Rust; in Dazzle `^` after a value dereferences it,
            // and xor is `^^` (spec §11.1). Named, mended, and read as the xor it was meant
            // to be (T-0059).
            if self.caret_is_xor() {
                if infix_bp(TokenKind::CaretCaret).is_some_and(|(l, _)| l < min_bp) {
                    break;
                }
                let span = self.peek_token().span;
                if self.report_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "`^` is not xor in Dazzle: xor is `^^`",
                    "xor in C, C++ and Rust",
                    "write `a ^^ b`; `^` after a pointer dereferences it, `p^` (spec §11.1)",
                ) {
                    self.fix_last("write `^^`", span, "^^");
                }
                op_kind = TokenKind::CaretCaret;
            }
            let Some((l_bp, r_bp)) = infix_bp(op_kind) else { break };
            if l_bp < min_bp {
                break;
            }

            if op_kind == TokenKind::Or {
                self.bump();
                let clause = self.parse_or_clause();
                lhs = Expr {
                    span: self.span_from(start),
                    kind: ExprKind::Or { expr: Box::new(lhs), clause: Box::new(clause) },
                };
                lhs_op = None;
                // `a or b or c` is `(a or b) or c`: a chain of values that may be absent, which
                // the checker holds it to (`DZ0211`, spec §9.4).
                continue;
            }

            if matches!(op_kind, TokenKind::DotDot | TokenKind::DotDotEq) {
                let inclusive = op_kind == TokenKind::DotDotEq;
                // A range ends at the line's end: `let r = 3..` does not take the next line
                // for its end (T-0051). The lexer writes no terminator after `..`, an operator
                // that may continue a line, so the file is asked.
                let line_ends = self.line_ends_after_current();
                self.bump();
                let end = if !line_ends && self.starts_expr() {
                    Some(Box::new(self.parse_expr_bp(r_bp)))
                } else {
                    None
                };
                lhs = Expr {
                    span: self.span_from(start),
                    kind: ExprKind::Range { start: Some(Box::new(lhs)), end, inclusive },
                };
                lhs_op = None;
                continue;
            }

            let op_tok = self.bump();
            let op = binary_op(op_kind).expect("infix_bp and binary_op must agree");
            let rhs = self.parse_expr_bp(r_bp);
            let rhs_op = self.bare_op.take();

            // `a & b == c` is `(a & b) == c` in Dazzle, where `&` binds tighter, and
            // `a & (b == c)` in C, C++ and Rust: written either way it misleads someone, so
            // the operand is parenthesised (spec §11.1). Only bare: `(a & b) == c` says it.
            if op.is_comparison() {
                for (side_op, side) in [(lhs_op, &lhs), (rhs_op, &rhs)] {
                    let Some(bit) = side_op.filter(|o| {
                        matches!(o, BinaryOp::BitAnd | BinaryOp::BitOr | BinaryOp::BitXor)
                    }) else {
                        continue;
                    };
                    let reported = self.report_help(
                        codes::BITWISE_IN_COMPARISON,
                        side.span,
                        format!("`{}` beside `{}` needs parentheses", bit.as_str(), op.as_str()),
                        "parenthesise this",
                        format!(
                            "write `(x {b} y) {o} z`: Dazzle reads `x {b} y {o} z` so, and C reads \
                             it as `x {b} (y {o} z)` (spec §11.1)",
                            b = bit.as_str(),
                            o = op.as_str()
                        ),
                    );
                    // The fix keeps Dazzle's meaning, which is what the program did.
                    let text = self.src.get(side.span.start as usize..side.span.end as usize);
                    if let (true, Some(text)) = (reported, text) {
                        let text = format!("({text})");
                        self.fix_last("parenthesise it", side.span, &text);
                    }
                    break;
                }
            }

            // `a < b < c` is rejected rather than silently misparsed (spec §11.1).
            if op.is_comparison() {
                if let Some(next) = binary_op(self.peek()) {
                    if next.is_comparison() {
                        let span = self.peek_token().span;
                        self.error_help(
                            codes::CHAINED_COMPARISON,
                            span,
                            "comparison operators cannot be chained",
                            "this comparison follows another",
                            format!(
                                "comparison is non-associative — write `(a {} b) && (b {} c)`",
                                op.as_str(),
                                next.as_str()
                            ),
                        );
                    }
                }
            }
            let _ = op_tok;

            lhs = Expr {
                span: self.span_from(start),
                kind: ExprKind::Binary { op, lhs: Box::new(lhs), rhs: Box::new(rhs) },
            };
            lhs_op = Some(op);
        }

        self.bare_op = lhs_op;
        lhs
    }

    /// The right-hand side of an `or` (spec §9.4).
    ///
    /// `return`, `break`, `continue` and `panic!(...)` need no special handling here: they
    /// are already expressions, and the single rule — produce a `T` or diverge — is a type
    /// question rather than a syntactic one, so the checker enforces it, not the parser.
    fn parse_or_clause(&mut self) -> OrClause {
        match self.peek() {
            TokenKind::LBrace => {
                let binding = self.parse_closure_binding();
                let body = self.parse_block_after_binding(binding.is_some());
                OrClause::Block { binding, body }
            }
            TokenKind::Ignore => OrClause::Ignore(self.bump().span),
            TokenKind::Unreachable => OrClause::Unreachable(self.bump().span),
            _ => OrClause::Value(self.parse_expr_bp(2)),
        }
    }

    // --- prefix -----------------------------------------------------------

    fn parse_prefix(&mut self) -> Expr {
        let start = self.start();
        let kind = match self.peek() {
            TokenKind::Minus => {
                self.bump();
                ExprKind::Unary { op: UnaryOp::Neg, operand: Box::new(self.parse_unary_operand()) }
            }
            TokenKind::Bang => {
                self.bump();
                ExprKind::Unary { op: UnaryOp::Not, operand: Box::new(self.parse_unary_operand()) }
            }
            TokenKind::Tilde => {
                self.bump();
                ExprKind::Unary {
                    op: UnaryOp::BitNot,
                    operand: Box::new(self.parse_unary_operand()),
                }
            }
            TokenKind::Amp => {
                self.bump();
                let mutable = self.eat(TokenKind::Mut);
                ExprKind::Ref { mutable, expr: Box::new(self.parse_unary_operand()) }
            }
            TokenKind::Star => {
                self.parse_c_deref();
                ExprKind::Error
            }
            TokenKind::Move => {
                self.bump();
                // Spec §20 spells this `move ( expr )`.
                let parens = self.eat(TokenKind::LParen);
                let inner = self.parse_expr();
                if parens {
                    self.expect_in(TokenKind::RParen, "to close `move(...)`");
                }
                ExprKind::Move(Box::new(inner))
            }
            TokenKind::Return => {
                self.bump();
                let value = self.starts_expr().then(|| {
                    let value = self.parse_expr();
                    Box::new(self.not_an_assignment(value))
                });
                ExprKind::Return(value)
            }
            TokenKind::Break => {
                self.bump();
                let label = if self.at(TokenKind::Ident) { self.parse_ident() } else { None };
                // `break` carries no value (spec §10.2, §18.28). One is still parsed, so the
                // rest of the line is consumed rather than cascading into more errors.
                if self.starts_expr() {
                    let value = self.parse_expr();
                    self.error_help(
                        codes::BREAK_WITH_VALUE,
                        value.span,
                        "`break` does not take a value",
                        "a value here",
                        "a loop is a statement, not an expression — to leave one with a result, \
                         assign it to a variable declared before the loop (spec §10.2)",
                    );
                }
                ExprKind::Break { label }
            }
            TokenKind::Unsafe => {
                self.bump();
                if self.at(TokenKind::LBrace) {
                    ExprKind::Unsafe(self.parse_block())
                } else {
                    self.expect_in(TokenKind::LBrace, "to open the `unsafe` block");
                    ExprKind::Error
                }
            }
            TokenKind::Continue => {
                self.bump();
                let label = if self.at(TokenKind::Ident) { self.parse_ident() } else { None };
                ExprKind::Continue { label }
            }
            TokenKind::DotDot | TokenKind::DotDotEq => {
                let inclusive = self.peek() == TokenKind::DotDotEq;
                let line_ends = self.line_ends_after_current();
                self.bump();
                let end = if !line_ends && self.starts_expr() {
                    let mut end = self.parse_expr_bp(6);
                    // `..row_of(e) or return false`: the `or` is the operand's. A range
                    // cannot fail, so `(..x) or y` would only ever be an error, and a pattern
                    // over a pack, `..x`, wants its `or` per element (spec §8.7, T-0520).
                    if self.at(TokenKind::Or) {
                        self.bump();
                        let clause = self.parse_or_clause();
                        end = Expr {
                            span: self.span_from(end.span.start),
                            kind: ExprKind::Or { expr: Box::new(end), clause: Box::new(clause) },
                        };
                    }
                    Some(Box::new(end))
                } else {
                    None
                };
                ExprKind::Range { start: None, end, inclusive }
            }
            _ => return self.parse_primary(),
        };
        Expr { span: self.span_from(start), kind }
    }

    /// `as`, below the prefix operators and above every infix one (spec §11.1): `-x as u8` is
    /// `(-x) as u8` and `a * b as f32` is `a * (b as f32)`. A prefix operator's operand is
    /// parsed without it, so the cast takes the whole prefix expression (T-0161). Casts chain
    /// left to right, `x as u8 as i32`; nothing postfix follows one without parentheses.
    /// The type's `<` is generic arguments only if they close, so `k as i64 < max` compares.
    fn parse_casts(&mut self, mut lhs: Expr) -> Expr {
        let start = lhs.span.start;
        while self.at(TokenKind::As) && !self.prev_hid_line_end() {
            self.bump();
            let outer = std::mem::replace(&mut self.cast_type, true);
            let ty = self.parse_type();
            self.cast_type = outer;
            lhs = Expr {
                span: self.span_from(start),
                kind: ExprKind::Cast { expr: Box::new(lhs), ty },
            };
        }
        lhs
    }

    /// `*p`: how C, C++ and Rust read through a pointer (T-0928). One diagnostic, and nothing is
    /// asked of the value: whether `p^` or `p` alone was meant is known from `p`'s type, which
    /// the parser does not have, so the fix is one to offer, not to apply.
    fn parse_c_deref(&mut self) {
        let star = self.peek_token().span;
        let reported = self.report_help(
            codes::EXPECTED_EXPR,
            star,
            "`*p` is C's and Rust's; Dazzle reads through a pointer with `p^`",
            "C's and Rust's `*`",
            "write `p^` for a pointer. A reference needs nothing: `p` is the value it refers to \
             (spec §5.2)",
        );
        self.bump();
        let operand = self.parse_unary_operand();
        if !reported || self.texts.is_some() || matches!(operand.kind, ExprKind::Error) {
            return;
        }
        let after = Span { start: operand.span.end, end: operand.span.end };
        let edit =
            |span, text: &str| dz_diag::Edit { file: self.file, span, text: text.to_owned() };
        let edits = vec![edit(star, ""), edit(after, "^")];
        if let Some(d) = self.diags.iter_mut().last() {
            d.fix = Some(dz_diag::Fix {
                title: "write `p^`".to_owned(),
                edits,
                certain: false,
                revises_fix: false,
            });
        }
    }

    /// Operand of a prefix operator: binds tighter than any infix operator, and than `as`.
    fn parse_unary_operand(&mut self) -> Expr {
        let start = self.start();
        self.deeper(|p| {
            let e = p.parse_prefix();
            p.parse_postfix(e)
        })
        .unwrap_or_else(|| Expr { span: self.span_from(start), kind: ExprKind::Error })
    }

    /// A `^` after a value, with an operand straight after it on the same line: `seed ^ 3`,
    /// `a ^ b`. As a dereference, `p^`, nothing could follow it but an operator, a call, an
    /// index or the end of the expression, so this can only be xor as C writes it. `p^ - 1`
    /// and `p^(x)` stay a dereference.
    pub(crate) fn caret_is_xor(&self) -> bool {
        self.peek() == TokenKind::Caret
            && matches!(
                self.peek_at(1),
                TokenKind::Int
                    | TokenKind::Float
                    | TokenKind::Char
                    | TokenKind::Ident
                    | TokenKind::SelfValue
            )
    }

    // --- postfix ----------------------------------------------------------

    /// Says that there is no `++` or `--`, and reads past it.
    pub(crate) fn refuse_step_by_one(&mut self) {
        let first = self.peek_token().span;
        self.error_help(
            codes::EXPECTED_EXPR,
            Span { start: first.start, end: first.end + 1 },
            "Dazzle has no `++` or `--`",
            "C's",
            "write `x += 1` or `x -= 1`, a statement of its own (spec §11.1)",
        );
        self.bump();
        self.bump();
    }

    fn parse_postfix(&mut self, mut lhs: Expr) -> Expr {
        let start = lhs.span.start;
        loop {
            if self.at_step_by_one() {
                self.refuse_step_by_one();
                lhs = Expr { span: self.span_from(start), kind: ExprKind::Error };
            }
            match self.peek() {
                TokenKind::Dot => {
                    // `..` is a range, not two field accesses.
                    self.bump();
                    let name = if self.at(TokenKind::Int) {
                        // Tuple access: `t.0`
                        let t = self.bump();
                        Ident::new(t.span, self.prev_text())
                    } else {
                        self.parse_ident_or_error()
                    };
                    // `xs.map<f32>(f)`: a method's own type arguments. Taken only when a call
                    // follows the `>`, so `n.len < max` stays a comparison (spec §8.1).
                    let mut generics = Vec::new();
                    if self.at(TokenKind::Lt) {
                        let saved = self.checkpoint();
                        match self.try_parse_generic_args() {
                            Some(args) if self.at(TokenKind::LParen) => generics = args,
                            Some(_) => self.restore(saved),
                            None => {}
                        }
                    }
                    lhs = Expr {
                        span: self.span_from(start),
                        kind: ExprKind::Field { base: Box::new(lhs), name, generics },
                    };
                }
                TokenKind::LParen => {
                    let args = match self.parse_type_query_arg(&lhs) {
                        Some(ty) => vec![ty],
                        None if is_assert(&lhs) => self.parse_args(false),
                        None => self.parse_call_args(),
                    };
                    lhs = Expr {
                        span: self.span_from(start),
                        kind: ExprKind::Call { callee: Box::new(lhs), args },
                    };
                }
                TokenKind::LBracket => {
                    self.bump();
                    let index = self.parse_expr();
                    self.expect_in(TokenKind::RBracket, "to close an index");
                    lhs = Expr {
                        span: self.span_from(start),
                        kind: ExprKind::Index { base: Box::new(lhs), index: Box::new(index) },
                    };
                }
                // `p->x`: C's and C++'s `->`, which after an expression has no meaning in
                // Dazzle; `.` reads through a reference or a pointer (T-0059). Read as `.`,
                // so the rest of the expression is checked.
                TokenKind::Arrow if self.peek_at(1) == TokenKind::Ident => {
                    let span = self.peek_token().span;
                    if self.report_help(
                        codes::EXPECTED_TOKEN,
                        span,
                        "`->` is C++'s; in Dazzle `.` reads a field through a pointer too",
                        "C++'s `->`",
                        "write `p.x`: `.` reaches a field or a method through a reference or a \
                         pointer as it does on a value (spec §3.3)",
                    ) {
                        self.fix_last("write `.`", span, ".");
                    }
                    self.bump();
                    let name = self.parse_ident_or_error();
                    lhs = Expr {
                        span: self.span_from(start),
                        kind: ExprKind::Field { base: Box::new(lhs), name, generics: Vec::new() },
                    };
                }
                // `describe@(i32)(7)`: §15.3's choice of a C++ overload by its signature,
                // which is not built (T-0632). Said once, and the signature stepped over to
                // its closing `)`, so the call after it is read as a call and nothing after
                // it is out of step.
                TokenKind::At if self.peek_at(1) == TokenKind::LParen => {
                    let from = self.peek_token().span.start;
                    self.bump();
                    let mut depth = 0u32;
                    loop {
                        match self.peek() {
                            TokenKind::LParen => depth += 1,
                            TokenKind::RParen => {
                                depth -= 1;
                                if depth == 0 {
                                    self.bump();
                                    break;
                                }
                            }
                            TokenKind::Eof => break,
                            _ => {}
                        }
                        self.bump();
                    }
                    let span = self.span_from(from);
                    self.report_help(
                        codes::OVERLOAD_SIGNATURE_NOT_BUILT,
                        span,
                        "choosing a C++ overload by its signature, `@(…)`, is not built yet",
                        "a signature to choose an overload by",
                        "pass arguments whose types pick one overload, or give the one you mean a \
                         name of its own in a C++ wrapper (spec §15.3)",
                    );
                }
                // `seed ^ 0x9e37`: xor written as C writes it, left to the infix loop.
                TokenKind::Caret if self.caret_is_xor() => break,
                // Postfix `^` is dereference; xor is `^^`, so there is no ambiguity.
                TokenKind::Caret => {
                    self.bump();
                    lhs =
                        Expr { span: self.span_from(start), kind: ExprKind::Deref(Box::new(lhs)) };
                }
                _ => break,
            }
        }
        lhs
    }

    /// `(i32?)` after `sizeof` or `alignof`, at its `(`: a type that no expression spells, or
    /// `None`, with nothing taken, for a name, which the checker tells from a value (spec §5.5).
    fn parse_type_query_arg(&mut self, callee: &Expr) -> Option<Expr> {
        let ExprKind::Path(p) = &callee.kind else { return None };
        let [only] = p.segments.as_slice() else { return None };
        if !matches!(only.name.name.as_str(), "sizeof" | "alignof") || !only.generics.is_empty() {
            return None;
        }
        let saved = self.checkpoint();
        self.bump(); // `(`
        let start = self.start();
        let errors = self.diags.len();
        let ty = self.parse_type();
        let taken = self.diags.len() == errors
            && self.at(TokenKind::RParen)
            && !matches!(ty.kind, TypeKind::Path(_) | TypeKind::Error);
        if !taken {
            self.restore(saved);
            return None;
        }
        let e = Expr { span: self.span_from(start), kind: ExprKind::Type(ty) };
        self.bump(); // `)`
        Some(e)
    }

    /// The elements of `[a, b, c]` (spec §5.3), with a trailing comma allowed.
    fn parse_array_lit_elements(&mut self) -> Vec<Expr> {
        let mut elems = Vec::new();
        self.bump(); // `[`
                     // Struct literals are legal again inside brackets, so `[Vec3{1, 2, 3}]` parses
                     // even in a position where a bare `{` would have begun a block.
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RBracket) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            let key = self.parse_expr();
            // `["sword": 10]`, a map's entry (spec §14.2).
            elems.push(match self.eat(TokenKind::Colon) {
                false => key,
                true => {
                    self.skip_terminators();
                    let value = self.parse_expr();
                    let span = Span { start: key.span.start, end: value.span.end };
                    let (key, value) = (Box::new(key), Box::new(value));
                    Expr { span, kind: ExprKind::Pair { key, value } }
                }
            });
            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.skip_terminators();
        self.expect_in(TokenKind::RBracket, "to close the array literal");
        self.no_struct_literal = saved;
        elems
    }

    pub(crate) fn parse_call_args(&mut self) -> Vec<Expr> {
        self.parse_args(true)
    }

    /// `equals_names`: whether `a = b` is an argument given by its name, spelt as it was once.
    fn parse_args(&mut self, equals_names: bool) -> Vec<Expr> {
        let mut args = Vec::new();
        self.bump(); // `(`
                     // Struct literals are legal again inside parentheses.
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RParen) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            // `name: value`, an argument passed by name, written as a struct literal writes a
            // field (spec §7.2): no expression begins with an identifier and a `:`.
            // `name = value`, the spelling before (D-0072), is read the same and said, with
            // the fix: assignment is a statement, so it can be nothing else.
            // In `assert(a = b)` it is a comparison, mistyped.
            let named = self.peek_at(1) == TokenKind::Colon
                || (equals_names && self.peek_at(1) == TokenKind::Eq);
            if self.at(TokenKind::Ident) && named {
                let start = self.start();
                let name = self.parse_ident_or_error();
                if self.at(TokenKind::Eq) {
                    let eq = self.peek_token().span;
                    if self.report_help(
                        codes::NAMED_ARG_EQUALS,
                        eq,
                        format!("an argument passed by name is written `{}: value`", name.name),
                        "`=` where `:` names the argument",
                        "write it as a struct literal writes a field, `name: value` (spec §7.2); a \
                         comparison is `==`",
                    ) {
                        self.fix_last("write `:`", eq, ":");
                    }
                }
                self.bump(); // `:` or `=`
                let value = self.parse_expr();
                args.push(Expr {
                    span: self.span_from(start),
                    kind: ExprKind::Named { name, value: Box::new(value) },
                });
            } else {
                let arg = self.parse_expr();
                args.push(self.not_an_assignment(arg));
            }
            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.skip_terminators();
        self.expect_in(TokenKind::RParen, "to close the argument list");
        self.no_struct_literal = saved;
        args
    }

    // --- primary ----------------------------------------------------------

    fn parse_primary(&mut self) -> Expr {
        let start = self.start();
        let kind = match self.peek() {
            TokenKind::Int => {
                self.bump();
                ExprKind::Int(self.prev_text().to_owned())
            }
            TokenKind::Float => {
                self.bump();
                ExprKind::Float(self.prev_text().to_owned())
            }
            TokenKind::Str => {
                self.bump();
                ExprKind::Str(self.prev_text().to_owned())
            }
            TokenKind::RawStr => {
                self.bump();
                ExprKind::RawStr(self.prev_text().to_owned())
            }
            TokenKind::Char => {
                self.bump();
                ExprKind::Char(self.prev_text().to_owned())
            }
            TokenKind::True => {
                self.bump();
                ExprKind::Bool(true)
            }
            TokenKind::False => {
                self.bump();
                ExprKind::Bool(false)
            }
            TokenKind::Null => {
                self.bump();
                ExprKind::Null
            }
            TokenKind::None => {
                self.bump();
                ExprKind::None
            }
            TokenKind::If => return self.parse_if(),
            TokenKind::Switch => return self.parse_switch(),
            // `fn(a, b) { … }`: a closure (spec §7.8).
            TokenKind::Fn if self.peek_at(1) == TokenKind::LParen => {
                ExprKind::Closure(Box::new(self.parse_closure()))
            }
            // `|p| …` or `|| …`: Rust's closure, where `|` cannot begin an expression.
            TokenKind::Pipe | TokenKind::PipePipe => {
                ExprKind::Closure(Box::new(self.parse_rust_closure()))
            }
            TokenKind::LBrace => {
                let block = self.parse_block();
                ExprKind::Block(block)
            }
            // `[1, 2, 3]` — an array literal (spec §5.3). A `[` can only begin one here:
            // indexing is postfix, so it never reaches primary position.
            TokenKind::LBracket => ExprKind::ArrayLit(self.parse_array_lit_elements()),
            // `.{ x: 1 }` — a literal of the type wanted (D-0175). Never a block: a `.`
            // cannot begin one, so it is a literal wherever it is, `if` conditions included.
            TokenKind::Dot if self.peek_at(1) == TokenKind::LBrace => {
                self.bump();
                ExprKind::DotLit(self.parse_struct_lit_body())
            }
            // `.Transition{}` — variant inferred from context (spec §7.3).
            TokenKind::Dot if self.peek_at(1) == TokenKind::Ident => {
                self.bump();
                let name = self.parse_ident_or_error();
                let init = if self.at(TokenKind::LBrace) && self.no_struct_literal == 0 {
                    Some(self.parse_struct_lit_body())
                } else if self.at_literal_in_a_head() {
                    Some(self.parse_literal_in_a_head(start))
                } else {
                    None
                };
                ExprKind::DotInfer { name, init }
            }
            // A `.` whose name is not written yet, `f(.` while typing: a `.Variant` missing its
            // name, so the checker still gives it the type wanted, which the editor completes
            // from (T-0737). The name's absence is the one error.
            TokenKind::Dot => {
                self.bump();
                ExprKind::DotInfer { name: self.parse_ident_or_error(), init: None }
            }
            // `max!(a, b)` — an invocation in expression position (spec §12.5).
            _ if self.at_macro_call() => {
                return Expr {
                    span: self.span_from(start),
                    kind: ExprKind::MacroCall(self.parse_macro_call(true)),
                };
            }
            // `#location`, `#file`, `println!(…)` (spec §12.7, §12.9).
            _ if self.at_intrinsic() => self.parse_intrinsic(),
            TokenKind::LParen => {
                self.bump();
                let saved = std::mem::replace(&mut self.no_struct_literal, 0);
                let mut elems = Vec::new();
                let mut trailing_comma = false;
                loop {
                    self.skip_terminators();
                    if self.at(TokenKind::RParen) || self.at_end() {
                        break;
                    }
                    if self.stalled() {
                        continue;
                    }
                    let elem = self.parse_expr();
                    elems.push(self.not_an_assignment(elem));
                    self.skip_terminators();
                    if self.eat(TokenKind::Comma) {
                        trailing_comma = true;
                    } else {
                        trailing_comma = false;
                        break;
                    }
                }
                self.skip_terminators();
                self.expect_in(TokenKind::RParen, "to close a parenthesised expression");
                self.no_struct_literal = saved;
                if elems.len() == 1 && !trailing_comma {
                    // A plain parenthesised expression keeps the inner node, widened to
                    // include the parentheses so diagnostics point at what was written.
                    let mut e = elems.pop().unwrap();
                    e.span = self.span_from(start);
                    return e;
                }
                ExprKind::Tuple(elems)
            }
            TokenKind::SelfValue | TokenKind::SelfType | TokenKind::Ident => {
                let path = match self.peek() {
                    TokenKind::SelfValue | TokenKind::SelfType => {
                        let t = self.bump();
                        let mut segments = vec![PathSegment {
                            span: t.span,
                            name: Ident::new(t.span, t.kind.name()),
                            generics: Vec::new(),
                        }];
                        while self.eat(TokenKind::ColonColon) {
                            let seg_start = self.start();
                            let name = self.parse_ident_or_error();
                            let generics = if self.at(TokenKind::Lt) {
                                self.try_parse_generic_args().unwrap_or_default()
                            } else {
                                Vec::new()
                            };
                            segments.push(PathSegment {
                                span: self.span_from(seg_start),
                                name,
                                generics,
                            });
                        }
                        Path { span: self.span_from(start), segments }
                    }
                    _ => match self.parse_path() {
                        Some(p) => p,
                        None => return Expr { span: self.span_from(start), kind: ExprKind::Error },
                    },
                };

                if self.at(TokenKind::LBrace) && self.no_struct_literal == 0 {
                    let fields = self.parse_struct_lit_body();
                    ExprKind::StructLit { path, fields }
                } else if self.at_literal_in_a_head() {
                    let fields = self.parse_literal_in_a_head(start);
                    ExprKind::StructLit { path, fields }
                } else {
                    ExprKind::Path(path)
                }
            }
            _ => {
                let span = self.peek_token().span;
                let found = self.describe_current();
                self.error_labeled(
                    codes::EXPECTED_EXPR,
                    span,
                    format!("expected an expression, found {found}"),
                    "expected an expression here",
                );
                // Do not consume a terminator or closing brace: the caller resynchronises
                // on those, and eating one here would cascade.
                if !matches!(
                    self.peek(),
                    TokenKind::Terminator
                        | TokenKind::RBrace
                        | TokenKind::RParen
                        | TokenKind::RBracket
                        | TokenKind::Eof
                ) {
                    self.bump();
                }
                ExprKind::Error
            }
        };
        Expr { span: self.span_from(start), kind }
    }

    /// At a `{` in the head of an `if`, `while`, `for` or `switch` that can only begin a struct
    /// literal? No statement starts `name:` but a loop with a label.
    fn at_literal_in_a_head(&self) -> bool {
        if !self.at(TokenKind::LBrace) || self.no_struct_literal == 0 {
            return false;
        }
        let mut n = 1;
        while self.peek_at(n) == TokenKind::Terminator {
            n += 1;
        }
        self.peek_at(n) == TokenKind::Ident
            && self.peek_at(n + 1) == TokenKind::Colon
            && !matches!(
                self.peek_at(n + 2),
                TokenKind::While | TokenKind::Loop | TokenKind::For | TokenKind::Parallel
            )
    }

    /// The literal begun at `start`, said once to need parentheses and read as what it is, so
    /// the block after it is the head's (spec §20, T-1101).
    fn parse_literal_in_a_head(&mut self, start: u32) -> Vec<FieldInit> {
        let brace = self.peek_token().span;
        let reported = self.report_help(
            codes::EXPECTED_TOKEN,
            brace,
            "a struct literal here needs parentheses around it",
            "this would begin the block",
            "after `if`, `while`, `for` and `switch` a `{` begins the block: write \
             `(V{ x: 1 })`, or name the value with a `let` first (spec §20)",
        );
        let reports = self.diags.len();
        let fields = self.parse_struct_lit_body();
        if reported {
            let span = self.span_from(start);
            let text = format!("({})", self.src.get(span.range()).unwrap_or_default());
            self.fix_after(reports, "put it in parentheses", span, &text);
        }
        fields
    }

    fn parse_struct_lit_body(&mut self) -> Vec<FieldInit> {
        let mut fields = Vec::new();
        self.bump(); // `{`
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RBrace) || self.at_end() {
                break;
            }
            if self.stalled() {
                continue;
            }
            let f_start = self.start();
            // `name: value`, or a positional value like `Vec3{1, 2, 3}`.
            // A keyword there is a field's name refused where it is declared, and here.
            let named = self.at(TokenKind::Ident) || self.peek().is_keyword();
            let name = if named && self.peek_at(1) == TokenKind::Colon {
                let id = self.parse_ident_or_error();
                self.bump(); // `:`
                Some(id)
            } else if named && self.peek_at(1) == TokenKind::Eq {
                // `P{ x = 1 }`, as C's and other languages' field lists write it.
                let id = self.parse_ident_or_error();
                let span = self.peek_token().span;
                if self.report_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "a field is given its value with `:`",
                    "not `=`",
                    format!("write `{}: …` (spec §7.3)", id.name),
                ) {
                    self.fix_last("write `:`", span, ":");
                }
                self.bump();
                Some(id)
            } else {
                None
            };
            let value = self.parse_expr();
            let value = self.not_an_assignment(value);
            fields.push(FieldInit { span: self.span_from(f_start), name, value });
            self.skip_terminators();
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        self.skip_terminators();
        if !self.at(TokenKind::RBrace) && self.closed_in_text() {
            self.no_struct_literal = saved;
            return fields;
        }
        self.expect_in(TokenKind::RBrace, "to close a struct literal");
        self.no_struct_literal = saved;
        fields
    }

    // --- if / switch / with -----------------------------------------------

    fn parse_if(&mut self) -> Expr {
        let start = self.start();
        self.bump(); // `if`
                     // `if let name = value` (spec §9.4). A missing name or `=` is reported and the
                     // rest still parses, as for any `if`.
        let binding = if self.eat(TokenKind::Let) {
            // `v`, `mut v`, `&v` or `&mut v`. `&mut` is the reference's mode, so a `mut`
            // after a `&` is left for the name check to report.
            let mode = self.parse_bind_mode();
            let mutable = mode == BindMode::Value && self.eat(TokenKind::Mut);
            // `if let (name, args) = …`: a pattern, as `let` takes (spec §9.4, T-0455).
            let (name, pat) = if self.at(TokenKind::LParen) {
                if mode != BindMode::Value {
                    let span = self.peek_token().span;
                    self.error_help(
                        codes::EXPECTED_PATTERN,
                        span,
                        "a reference binding names one value",
                        "a pattern after `&`",
                        "refer to the whole and read its parts, `if let &p = … { p.0 }`, or take \
                         the parts by value, `if let (a, b) = …` (spec §9.4)",
                    );
                }
                let pat = self.parse_pat();
                self.refuse_second_mut(mutable, &pat);
                let name = dz_ast::Ident { span: pat.span, name: dz_ast::IF_LET_WHOLE.to_owned() };
                (name, Some(pat))
            } else if self.at_variant_in_if_let() {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_PATTERN,
                    span,
                    "`if let` takes a name, not a variant",
                    "a name for the value goes here",
                    "`if let x = value` runs where an optional has a value (spec §9.4); which \
                     variant a union holds is asked by `switch u { case Slain(k) { … } default { } \
                     }` (spec §10.3)",
                );
                self.skip_to_the_value();
                (Ident::new(span, "_"), None)
            } else {
                (self.parse_ident_or_error(), None)
            };
            if !matches!(self.prev_kind(), TokenKind::Eq) {
                self.expect_in(TokenKind::Eq, "after the `if let` binding");
            }
            Some(dz_ast::IfBinding { name, pat, mutable, mode })
        } else {
            None
        };
        let cond = self.parse_expr_no_struct();
        let then = self.parse_block();
        let else_branch = if self.eat(TokenKind::Else) {
            if self.at(TokenKind::If) {
                Some(Box::new(self.parse_if()))
            } else {
                let b_start = self.start();
                let block = self.parse_block();
                Some(Box::new(Expr { span: self.span_from(b_start), kind: ExprKind::Block(block) }))
            }
        } else {
            None
        };
        let span = self.span_from(start);
        Expr {
            span,
            kind: ExprKind::If(IfExpr { span, binding, cond: Box::new(cond), then, else_branch }),
        }
    }

    fn parse_switch(&mut self) -> Expr {
        let start = self.start();
        self.bump(); // `switch`
        let subject = self.parse_expr_no_struct();
        let mut arms = Vec::new();
        let (mut default, mut again) = (None, Vec::new());
        let mut conditional = Vec::new();

        if self.open_brace("to begin the switch body") {
            let said = std::mem::take(&mut self.said_of_arms);
            self.switches += 1;
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RBrace) || self.at_end() {
                    break;
                }
                if self.stalled() {
                    continue;
                }
                match self.parse_switch_case() {
                    SwitchCase::Arm(arm) => arms.push(arm),
                    SwitchCase::Default(d) if default.is_some() => again.push(d),
                    SwitchCase::Default(d) => default = Some(d),
                    SwitchCase::CfgIf(c) => conditional.push((arms.len(), c)),
                    SwitchCase::Error => {}
                }
            }
            self.switches -= 1;
            self.said_of_arms = said;
            self.expect_in(TokenKind::RBrace, "to close the switch body");
        }

        let span = self.span_from(start);
        let subject = Box::new(subject);
        Expr {
            span,
            kind: ExprKind::Switch(SwitchExpr { span, subject, arms, default, again, conditional }),
        }
    }

    /// One `case`, the `default`, or an `#if` with cases in its branches (spec §12.10).
    fn parse_switch_case(&mut self) -> SwitchCase {
        if self.at_cfg_if() {
            return SwitchCase::CfgIf(
                self.parse_cfg_if("a `case`", &mut |p| Some(p.parse_switch_case())),
            );
        }
        if self.at(TokenKind::Ident) && self.cur_text() == "default" {
            let at = self.peek_token().span;
            self.bump();
            return SwitchCase::Default(SwitchDefault { at, body: self.parse_arm_body("default") });
        }
        if !self.at(TokenKind::Case) {
            let span = self.peek_token().span;
            let found = self.describe_current();
            // Once for a `switch`: its arms are written alike (T-1242).
            if !std::mem::replace(&mut self.said_of_arms, true) {
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    format!("expected `case`, found {found}"),
                    "expected a `case` arm",
                    "arms are `case Variant { ... }`, `case A, B { ... }`, or `default { ... }`",
                );
            }
            self.recover_to_statement_end();
            return SwitchCase::Error;
        }
        let a_start = self.start();
        self.bump(); // `case`
        let mut patterns = Vec::new();
        loop {
            // `Name`, `Name(x)`: a variant, or a constant's name — which one is the
            // checker's call, since only the subject's type can say (spec §10.3).
            // Anything else is a constant expression: `1`, `"idle"`, `-1`, `lib::MAX`.
            // `case {` is a missing label, not a block-valued one: take the variant
            // path, whose "expected an identifier" points at the right token.
            let variant_shaped = self.at(TokenKind::LBrace)
                || self.at(TokenKind::Ident)
                    && matches!(
                        self.peek_at(1),
                        TokenKind::Comma | TokenKind::LBrace | TokenKind::LParen
                    );
            if !variant_shaped {
                let value = self.parse_expr_no_struct();
                patterns.push(CasePat::Value(value));
                if !self.eat(TokenKind::Comma) {
                    break;
                }
                continue;
            }
            let p_start = self.start();
            let name = self.parse_ident_or_error();
            let (binding, mode) = if self.eat(TokenKind::LParen) {
                let mode = self.parse_bind_mode();
                let b = self.parse_ident();
                self.expect_in(TokenKind::RParen, "to close a case binding");
                (b, mode)
            } else {
                (None, BindMode::Value)
            };
            patterns.push(CasePat::Variant(VariantPat {
                span: self.span_from(p_start),
                name,
                binding,
                mode,
                constant: None,
            }));
            if !self.eat(TokenKind::Comma) {
                break;
            }
        }
        let body = self.parse_arm_body("case Eq");
        SwitchCase::Arm(SwitchArm { span: self.span_from(a_start), patterns, body })
    }

    /// An arm's block, or `=> value`, Rust's, said once for a `switch` and read past (T-1242).
    fn parse_arm_body(&mut self, arm: &str) -> Block {
        if !self.at_fat_arrow() {
            return self.parse_block();
        }
        let start = self.start();
        let span = Span { start, end: start + 2 };
        if !std::mem::replace(&mut self.said_of_arms, true) {
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                "`=>` is Rust's; an arm of a `switch` is a block",
                "Rust's `=>`",
                format!("write `{arm} {{ … }}`, with no comma after it (spec §10.3)"),
            );
        }
        self.bump(); // `=`
        self.bump(); // `>`
        if self.at(TokenKind::LBrace) {
            let body = self.parse_block();
            self.eat(TokenKind::Comma);
            return body;
        }
        // `=>` where the `{` was: the arm's `}` is still there.
        if self.closes_more_than_it_opens() {
            return self.parse_block_body(start);
        }
        self.recover_to_statement_end();
        Block { span: self.span_from(start), stmts: Vec::new() }
    }

    /// `News::Slain(k)`, `.Slain(k)` or `Some(x)` after `if let`.
    fn at_variant_in_if_let(&self) -> bool {
        match self.peek() {
            TokenKind::Dot => self.peek_at(1) == TokenKind::Ident,
            TokenKind::Ident => {
                matches!(self.peek_at(1), TokenKind::ColonColon | TokenKind::LParen)
            }
            _ => false,
        }
    }

    /// `fn(a, b: &Enemy) -> bool { … }`, at its `fn` (spec §7.8). A parameter's type and the
    /// result may be left out, to come from the `view fn` type it is used as.
    fn parse_closure(&mut self) -> Closure {
        self.bump(); // `fn`
        let mut params = Vec::new();
        if self.expect_in(TokenKind::LParen, "in a closure") {
            let saved = std::mem::replace(&mut self.no_struct_literal, 0);
            loop {
                self.skip_terminators();
                if self.at(TokenKind::RParen) || self.at_end() {
                    break;
                }
                if self.stalled() {
                    continue;
                }
                let name = self.parse_ident_or_error();
                let ty = if self.eat(TokenKind::Colon) { Some(self.parse_type()) } else { None };
                params.push(ClosureParam { name, ty });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.no_struct_literal = saved;
            self.expect_in(TokenKind::RParen, "to close a closure's parameters");
        }
        let fallible = self.at(TokenKind::BangArrow);
        let ret = if self.eat(TokenKind::Arrow) || self.eat(TokenKind::BangArrow) {
            Some(self.parse_type())
        } else {
            None
        };
        // A closure's body is a block wherever it is written, even where a `{` would
        // otherwise end an `if`'s condition.
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        let body = self.parse_block();
        self.no_struct_literal = saved;
        Closure { params, ret, fallible, body }
    }

    /// `|a, b: &Enemy| a.hp < b.hp`, `|x| -> i32 { … }` or `|| { … }`: Rust's closure
    /// (T-0425). One diagnostic, and the closure read as the `fn(…) { … }` it means, so the
    /// rest of the program is checked: an expression body is the block `{ return … }`. The
    /// fix rewrites it so.
    fn parse_rust_closure(&mut self) -> Closure {
        let start = self.peek_token().span.start;
        let reported = self.report_help(
            codes::EXPECTED_TOKEN,
            self.peek_token().span,
            "`|p| …` is Rust's closure; Dazzle's is `fn(p) { … }`",
            "Rust's closure",
            "write `fn(a, b) { return a < b }`: the parameters in parentheses after `fn`, each \
             with a type where the `view fn` it is passed as does not give one, and the body a \
             block (spec §7.8)",
        );
        let mut params = Vec::new();
        let inner;
        if self.eat(TokenKind::PipePipe) {
            inner = Span { start: self.prev_end(), end: self.prev_end() };
        } else {
            self.bump(); // `|`
            let from = self.prev_end();
            let saved = std::mem::replace(&mut self.no_struct_literal, 0);
            while !self.at(TokenKind::Pipe) && !self.at_end() && !self.at(TokenKind::Terminator) {
                if self.stalled() {
                    continue;
                }
                let name = self.parse_ident_or_error();
                let ty = if self.eat(TokenKind::Colon) { Some(self.parse_type()) } else { None };
                params.push(ClosureParam { name, ty });
                if !self.eat(TokenKind::Comma) {
                    break;
                }
            }
            self.no_struct_literal = saved;
            inner = Span { start: from, end: self.peek_token().span.start.max(from) };
            self.expect_in(TokenKind::Pipe, "to close a closure's parameters");
        }
        let ret = if self.eat(TokenKind::Arrow) { Some(self.parse_type()) } else { None };
        let header = Span { start, end: self.prev_end() };
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        let (body, edits) = if self.at(TokenKind::LBrace) {
            (self.parse_block(), Vec::new())
        } else {
            let value = self.parse_expr();
            let span = value.span;
            let ret = Expr { span, kind: ExprKind::Return(Some(Box::new(value))) };
            let stmt = Stmt { span, docs: Vec::new(), kind: StmtKind::Expr(ret) };
            let close = Span { start: span.end, end: span.end };
            (Block { span, stmts: vec![stmt] }, vec![(close, " }".to_owned())])
        };
        self.no_struct_literal = saved;
        if reported && self.texts.is_none() {
            let params_text = self.src[inner.range()].trim();
            let ret_text = match &ret {
                Some(_) => {
                    let arrow = self.src[header.range()].rfind("->").unwrap_or(0);
                    format!(
                        " {}",
                        self.src[header.start as usize + arrow..header.end as usize].trim()
                    )
                }
                None => String::new(),
            };
            let opening = if edits.is_empty() { "" } else { " { return" };
            let mut all = vec![(header, format!("fn({params_text}){ret_text}{opening}"))];
            all.extend(edits);
            let edits = all
                .into_iter()
                .map(|(span, text)| dz_diag::Edit { file: self.file, span, text })
                .collect();
            if let Some(d) = self.diags.iter_mut().last() {
                d.fix = Some(dz_diag::Fix {
                    title: "write it as Dazzle's closure".into(),
                    edits,
                    certain: true,
                    revises_fix: false,
                });
            }
        }
        Closure { params, ret, fallible: false, body }
    }

    /// Look for `{ name ->` and consume `{ name ->` if present, leaving the block body.
    ///
    /// Returns `None` for `{ ... }`, where the binding is the implicit `it`.
    fn parse_closure_binding(&mut self) -> Option<Ident> {
        if self.at(TokenKind::LBrace)
            && self.peek_at(1) == TokenKind::Ident
            && self.peek_at(2) == TokenKind::Arrow
        {
            self.bump(); // `{`
            let id = self.parse_ident();
            self.bump(); // `->`
            return id;
        }
        None
    }

    /// Parse a block; `consumed_brace` says the opening `{` was already eaten by
    /// [`Parser::parse_closure_binding`].
    fn parse_block_after_binding(&mut self, consumed_brace: bool) -> Block {
        if consumed_brace {
            self.parse_block_body(self.prev_end())
        } else {
            self.parse_block()
        }
    }

    /// Whether the current token can begin an expression — used to decide if `return`,
    /// `break` and `..` have an operand.
    pub(crate) fn starts_expr(&self) -> bool {
        use TokenKind::*;
        matches!(
            self.peek(),
            Int | Float
                | Str
                | RawStr
                | Char
                | True
                | False
                | Null
                | None
                | Ident
                | SelfValue
                | SelfType
                | LParen
                | LBracket
                | Minus
                | Star
                | Bang
                | Tilde
                | Amp
                | Move
                | If
                | Switch
                | Hash
                | Dot
                | Return
                | Break
                | Continue
                | Unsafe
        ) || (self.peek() == LBrace && self.no_struct_literal == 0)
            // A closure, `fn(a) { … }` (spec §7.8).
            || (self.peek() == Fn && self.peek_at(1) == LParen)
    }
}
