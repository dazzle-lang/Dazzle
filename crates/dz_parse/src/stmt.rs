//! Blocks and statements (spec §10).

use dz_ast::*;
use dz_diag::codes;
use dz_lex::TokenKind;
use dz_span::Span;

use crate::{item::item_starts_here, Parser};

fn assign_op(k: TokenKind) -> Option<AssignOp> {
    Some(match k {
        TokenKind::Eq => AssignOp::Assign,
        TokenKind::PlusEq => AssignOp::Add,
        TokenKind::MinusEq => AssignOp::Sub,
        TokenKind::StarEq => AssignOp::Mul,
        TokenKind::SlashEq => AssignOp::Div,
        TokenKind::PercentEq => AssignOp::Rem,
        TokenKind::AmpEq => AssignOp::BitAnd,
        TokenKind::PipeEq => AssignOp::BitOr,
        TokenKind::CaretCaretEq => AssignOp::BitXor,
        TokenKind::ShlEq => AssignOp::Shl,
        TokenKind::ShrEq => AssignOp::Shr,
        _ => return None,
    })
}

/// An operator between two values that begins neither a statement nor a value, `|p| …` aside,
/// which nothing would call: on a line of its own it was meant to go on with the one before.
fn goes_on(k: TokenKind) -> bool {
    use TokenKind::*;
    matches!(
        k,
        AmpAmp
            | PipePipe
            | Pipe
            | CaretCaret
            | Plus
            | Slash
            | Percent
            | Shl
            | Shr
            | EqEq
            | BangEq
            | Lt
            | Gt
            | LtEq
            | GtEq
            | Or
    )
}

impl<'a> Parser<'a> {
    /// `=` where a value is wanted: C's `==` mistyped, or an assignment in an expression. Said
    /// once, and what follows read as the other side, so nothing after it is out of step (T-1242).
    pub(crate) fn not_an_assignment(&mut self, lhs: Expr) -> Expr {
        let Some(op) = assign_op(self.peek()).filter(|_| !self.at_fat_arrow()) else { return lhs };
        let span = self.peek_token().span;
        let (label, help) = match op {
            AssignOp::Assign => (
                "`=` changes a variable",
                "write `==` to compare; an assignment is a statement of its own (spec §11.1)",
            ),
            _ => (
                "this changes a variable",
                "an assignment is a statement of its own: write it on the line before (spec §11.1)",
            ),
        };
        self.error_help(
            codes::ASSIGN_IN_EXPRESSION,
            span,
            "assignment is not an expression",
            label,
            help,
        );
        self.bump();
        let rhs = self.parse_expr();
        let span = Span { start: lhs.span.start, end: rhs.span.end };
        let kind = ExprKind::Binary { op: BinaryOp::Eq, lhs: Box::new(lhs), rhs: Box::new(rhs) };
        Expr { span, kind }
    }

    /// `=>`, which Dazzle has not: two tokens, side by side.
    pub(crate) fn at_fat_arrow(&self) -> bool {
        self.at(TokenKind::Eq)
            && self.peek_at(1) == TokenKind::Gt
            && self.after_current() == Some('>')
    }

    /// Past a binding a mistake was reported in, and its `=`.
    pub(crate) fn skip_to_the_value(&mut self) {
        use TokenKind::{Eof, Eq, LBrace, Terminator};
        while !matches!(self.peek(), Eq | LBrace | Terminator | Eof) {
            self.bump();
        }
        self.eat(Eq);
    }

    pub(crate) fn parse_block(&mut self) -> Block {
        let start = self.start();
        if !self.open_brace("to begin a block") {
            return Block { span: self.span_from(start), stmts: Vec::new() };
        }
        self.parse_block_body(start)
    }

    /// Parse statements up to the closing `}`. The opening brace is already consumed.
    pub(crate) fn parse_block_body(&mut self, start: u32) -> Block {
        let mut stmts = Vec::new();
        // A block body is a fresh expression context.
        let saved = std::mem::replace(&mut self.no_struct_literal, 0);
        loop {
            self.skip_terminators();
            if self.at(TokenKind::RBrace) || self.at_end() {
                break;
            }
            // The next arm of a `switch`, where this one's `}` is missing: said once below.
            if self.at(TokenKind::Case) && self.switches > 0 {
                break;
            }
            if self.stalled() {
                continue;
            }
            stmts.push(self.parse_stmt());
        }
        self.no_struct_literal = saved;
        self.expect_in(TokenKind::RBrace, "to close a block");
        Block { span: self.span_from(start), stmts }
    }

    /// Reports a statement that starts as a declaration does, `mut x = 5`, and is none, and
    /// skips it. It was skipped with nothing said, and the program ran without it (T-0814).
    fn not_a_declaration(&mut self) {
        let span = self.peek_token().span;
        let (msg, label, help) = match self.peek() {
            TokenKind::Mut => (
                "a statement does not begin with `mut`".to_owned(),
                "`mut` goes after `let`",
                "write `x = …` to change a variable, and `let mut x = …` to make one that can be \
                 changed (spec §7.1)",
            ),
            TokenKind::Import => (
                "an `import` goes at the top of a file".to_owned(),
                "not in a function's body",
                "move it above the file's first declaration (spec §3.2)",
            ),
            _ => (
                format!("expected a statement, found {}", self.describe_current()),
                "not the start of a statement",
                "a body may declare a `fn`, a `struct`, a `union`, an `enum`, a `const` and the \
                 like beside its statements (spec §7.9)",
            ),
        };
        self.error_help(codes::EXPECTED_TOKEN, span, msg, label, help);
        self.recover_to_statement_end();
    }

    pub(crate) fn parse_stmt(&mut self) -> Stmt {
        let start = self.start();
        self.deeper(Self::parse_stmt_here).unwrap_or_else(|| {
            let span = self.span_from(start);
            let kind = StmtKind::Expr(Expr { span, kind: ExprKind::Error });
            Stmt { span, docs: Vec::new(), kind }
        })
    }

    fn parse_stmt_here(&mut self) -> Stmt {
        let start = self.start();
        let docs = self.eat_docs();
        self.skip_terminators();

        // `#if FLAG { … }` among statements (spec §12.10). Its closing `}` ends it, as a
        // block's does.
        if self.at_cfg_if() {
            let c = self.parse_cfg_if("a statement", &mut |p| Some(p.parse_stmt()));
            return Stmt { span: self.span_from(start), docs, kind: StmtKind::CfgIf(c) };
        }
        let kind = match self.peek() {
            // `#for f in T::fields { … }` (spec §13.6).
            TokenKind::Hash if self.peek_at(1) == TokenKind::For => {
                StmtKind::FieldFor(self.parse_field_for())
            }
            TokenKind::Let => StmtKind::Let(self.parse_let()),
            TokenKind::While => StmtKind::While(self.parse_while(None)),
            TokenKind::Loop => StmtKind::While(self.parse_loop(None)),
            TokenKind::For
                if self.peek_at(1) == TokenKind::LParen
                    && (self.peek_at(2) == TokenKind::Let
                        || (self.peek_at(2) == TokenKind::Ident
                            && self.peek_at(3) == TokenKind::Ident)) =>
            {
                let span = self.peek_token().span;
                self.loop_of_c(span);
                StmtKind::Error
            }
            TokenKind::For => StmtKind::For(self.parse_for(None)),
            // `parallel for …` and `parallel { … }`, each with a `(n)` after the word or not (spec §22.3).
            TokenKind::Parallel => self.parse_parallel(None),
            // `or { ignore; return }`: the checker holds it to an `or` clause (spec §9.4).
            TokenKind::Ignore => {
                self.bump();
                StmtKind::Ignore
            }
            TokenKind::Defer => {
                self.bump();
                // The inner statement consumes its own terminator, so return directly
                // rather than falling through to `expect_statement_end`.
                let inner = self.parse_stmt();
                // What a deferred declaration names is gone as it is made, and the C had no
                // form for it.
                let what = match &inner.kind {
                    StmtKind::Let(_) => Some("a `let`"),
                    StmtKind::Item(_) => Some("a declaration"),
                    StmtKind::Defer(_) => Some("another `defer`"),
                    _ => None,
                };
                if let Some(what) = what {
                    self.report_help(
                        codes::EXPECTED_TOKEN,
                        inner.span,
                        format!("`defer` cannot run {what}"),
                        "nothing after this could use it",
                        "`defer` runs a statement as the scope ends: a call, an assignment, or a \
                         block, `defer { … }`, which may declare what it needs (spec §10.5)",
                    );
                }
                return Stmt {
                    span: self.span_from(start),
                    docs,
                    kind: StmtKind::Defer(Box::new(inner)),
                };
            }
            // `outer: while ...` / `outer: loop ...` / `outer: for ...` (spec §10.2)
            TokenKind::Ident
                if self.peek_at(1) == TokenKind::Colon
                    && (matches!(
                        self.peek_at(2),
                        TokenKind::While | TokenKind::Loop | TokenKind::For
                    ) || (self.peek_at(2) == TokenKind::Parallel
                        && matches!(self.peek_at(3), TokenKind::For | TokenKind::LParen))) =>
            {
                let label = self.parse_ident();
                self.bump(); // `:`
                if self.at(TokenKind::While) {
                    StmtKind::While(self.parse_while(label))
                } else if self.at(TokenKind::Loop) {
                    StmtKind::While(self.parse_loop(label))
                } else if self.at(TokenKind::Parallel) {
                    self.parse_parallel(label)
                } else {
                    StmtKind::For(self.parse_for(label))
                }
            }
            // `fn(a) { … }(1)` begins with a closure, not a nested function, which has a name
            // (spec §7.8).
            k if item_starts_here(k)
                && !self.at(TokenKind::Hash)
                && !(k == TokenKind::Fn && self.peek_at(1) == TokenKind::LParen) =>
            {
                match self.parse_item() {
                    Some(item) => {
                        self.saw_local_item = true;
                        StmtKind::Item(Box::new(item))
                    }
                    None => {
                        self.not_a_declaration();
                        StmtKind::Error
                    }
                }
            }
            // `#profile("physics") { … }` (spec §12.7, §16.7).
            TokenKind::Hash if self.at_profile() => StmtKind::Profile(self.parse_profile()),
            // `#record Size(…)` — a `decl` macro in a body, to the end of the line (spec
            // §12.5). `#location` is an intrinsic, and so an expression.
            TokenKind::Hash if self.at_macro_call() => {
                StmtKind::Macro(self.parse_macro_call(false))
            }
            // `log!("warn", …)` as the whole statement, which a `stmt` macro is; anything
            // after it, `max!(a, b).abs()`, makes it an expression's start instead.
            _ if self.at_macro_call() && self.at_bang_name() && self.bang_call_is_statement() => {
                StmtKind::Macro(self.parse_macro_call(false))
            }
            // `#[attr] fn ...` nested in a body, but `#location` is an expression.
            TokenKind::Hash if self.peek_at(1) == TokenKind::LBracket => match self.parse_item() {
                Some(item) => {
                    self.saw_local_item = true;
                    StmtKind::Item(Box::new(item))
                }
                None => {
                    self.not_a_declaration();
                    StmtKind::Error
                }
            },
            // Habits from C++ and Rust, each named with its Dazzle spelling (T-0059).
            TokenKind::Ident
                if self.cur_text() == "auto" && self.peek_at(1) == TokenKind::Ident =>
            {
                let span = self.peek_token().span;
                if self.report_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "`auto` is C++'s; Dazzle declares a variable with `let`",
                    "C++'s `auto`",
                    "write `let x = …`, or `let mut x = …` to assign it again; its type is the \
                     value's (spec §7.1)",
                ) {
                    self.fix_last("write `let`", span, "let");
                }
                StmtKind::Let(self.parse_let())
            }
            TokenKind::Ident if self.cur_text() == "match" && self.match_habit_here() => {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "`match` is Rust's; Dazzle's is `switch`",
                    "Rust's `match`",
                    "write `switch x { case 1 { … } case 2, 3 { … } default { … } }`: an arm \
                     is `case` and its values, then a block (spec §10.3)",
                );
                self.recover_to_statement_end();
                StmtKind::Error
            }
            TokenKind::Ident
                if self.cur_text() == "try" && self.peek_at(1) == TokenKind::LBrace =>
            {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "Dazzle has no `try`: a call that can fail is handled where it is made",
                    "C++'s `try`",
                    "write `or` after the call: `let f = File::open(path) or { e -> … }` to \
                     handle its error, `or return` to pass it up, or `or fallback` (spec §9.4)",
                );
                self.bump(); // `try`
                self.parse_block();
                // `catch (e) { … }`, on this line or the next, goes with it.
                let catch_next = |p: &Self, at: usize| {
                    p.peek_at(at) == TokenKind::Ident && p.text_after(at) == "catch"
                };
                if catch_next(self, 0) || (self.at(TokenKind::Terminator) && catch_next(self, 1)) {
                    self.skip_terminators();
                    self.recover_to_statement_end();
                }
                StmtKind::Error
            }
            TokenKind::Ident
                if self.cur_text() == "foreach" && self.peek_at(1) == TokenKind::LParen =>
            {
                let span = self.peek_token().span;
                self.loop_of_c(span);
                StmtKind::Error
            }
            // `++i`, a line of its own.
            TokenKind::Plus if self.at_step_by_one() => {
                self.refuse_step_by_one();
                self.recover_to_statement_end();
                StmtKind::Error
            }
            // A line that goes on with the one before it: `let ok = a`, then `&& b` (T-1242).
            k if goes_on(k) => {
                let span = self.peek_token().span;
                let op = k.name();
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    format!("a line does not begin with `{op}`"),
                    "the statement ended with the line before",
                    format!(
                        "write `{op}` at the end of the line before: a line that ends with an \
                         operator goes on to the next (spec §2.2)"
                    ),
                );
                self.bump();
                self.parse_expr();
                StmtKind::Error
            }
            _ => {
                let expr = self.parse_expr();
                if let Some(op) = assign_op(self.peek()) {
                    self.bump();
                    let value = self.parse_expr();
                    StmtKind::Assign { target: expr, op, value }
                } else {
                    StmtKind::Expr(expr)
                }
            }
        };

        let span = self.span_from(start);
        self.expect_statement_end();
        Stmt { span, docs, kind }
    }

    /// `match x {` or `match self.state {`: Rust's `match`, a word with no meaning in Dazzle,
    /// followed by a subject and a `{` on the same line. A function called `match` is
    /// `match(…)`, which this is not.
    fn match_habit_here(&self) -> bool {
        if !matches!(self.peek_at(1), TokenKind::Ident | TokenKind::SelfValue) {
            return false;
        }
        (2..64)
            .map(|n| self.peek_at(n))
            .take_while(|k| !matches!(k, TokenKind::Terminator | TokenKind::Eof))
            .any(|k| k == TokenKind::LBrace)
    }

    /// A statement ends at a terminator, a `}`, or end of file.
    fn expect_statement_end(&mut self) {
        match self.peek() {
            TokenKind::Terminator => {
                self.bump();
            }
            TokenKind::RBrace | TokenKind::Eof => {}
            // `let r = 3..` and `let xs: List<Box<Node>>` end with their line, where the
            // lexer, seeing a token that may continue one, wrote no terminator (T-0051, T-0583).
            _ if self.prev_hid_line_end() => {}
            // `let x = f()?`: Rust's `?` (T-0059).
            // `let x = c ? a : b`: C's conditional.
            TokenKind::Question if self.colon_on_this_line() => {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "`c ? a : b` is C's; in Dazzle an `if` is a value",
                    "C's `?`",
                    "write `if c { a } else { b }` (spec §10.1)",
                );
                self.recover_to_statement_end();
                self.eat(TokenKind::Terminator);
            }
            TokenKind::Question => {
                let span = self.peek_token().span;
                let ends = self.line_ends_after_current()
                    || matches!(
                        self.peek_at(1),
                        TokenKind::Terminator | TokenKind::RBrace | TokenKind::Eof
                    );
                if self.report_help(
                    codes::EXPECTED_TOKEN,
                    span,
                    "`?` is Rust's; Dazzle passes a failure up with `or return`",
                    "Rust's `?`",
                    "write `f() or return`, which returns the error from a `!->` function and \
                     `none` from one returning `T?`; inside an expression, `(f() or return).x` \
                     (spec §9.5)",
                ) && ends
                {
                    self.fix_last("write `or return`", span, " or return");
                }
                // The statement ends with the line, which the `?` hid from the lexer.
                self.bump();
                if !ends {
                    self.recover_to_statement_end();
                }
                self.eat(TokenKind::Terminator);
            }
            _ => {
                let span = self.peek_token().span;
                let found = self.describe_current();
                // Assignment is a statement, so `a = b = c` gets a targeted message.
                if assign_op(self.peek()).is_some() {
                    self.error_help(
                        codes::ASSIGN_IN_EXPRESSION,
                        span,
                        "assignment is not an expression",
                        "a second assignment cannot appear here",
                        "assignment is a statement (spec §11.1) — split this into two lines, or \
                         write `==` to compare",
                    );
                } else {
                    // `int x = 5` and `func f()`: the word before is another language's.
                    let word =
                        if self.prev_kind() == TokenKind::Ident { self.prev_text() } else { "" };
                    let help = if self.at(TokenKind::Colon) && self.peek_at(1) == TokenKind::Eq {
                        "a new variable is `let x = …` (spec §7.1)"
                    } else {
                        let here = if self.at(TokenKind::Ident) { self.cur_text() } else { "" };
                        let here = matches!(here, "and" | "elif").then_some(here).unwrap_or(word);
                        crate::habits::instead_of(here).unwrap_or(
                            "statements are separated by newlines; `;` is optional (spec §2.2)",
                        )
                    };
                    self.error_help(
                        codes::EXPECTED_TOKEN,
                        span,
                        format!("expected end of statement, found {found}"),
                        "expected a newline or `;` here",
                        help,
                    );
                }
                self.recover_to_statement_end();
                self.eat(TokenKind::Terminator);
            }
        }
    }

    /// Whether a `:` follows before the line ends: the second half of C's `c ? a : b`.
    fn colon_on_this_line(&self) -> bool {
        (1..)
            .map(|n| self.peek_at(n))
            .take_while(|k| {
                !matches!(k, TokenKind::Terminator | TokenKind::Eof | TokenKind::LBrace)
            })
            .any(|k| k == TokenKind::Colon)
    }

    fn parse_let(&mut self) -> LetStmt {
        let start = self.start();
        self.bump(); // `let`
        let mutable = self.eat(TokenKind::Mut);
        let pat = self.parse_pat();
        self.refuse_second_mut(mutable, &pat);
        let ty = if self.eat(TokenKind::Colon) { Some(self.parse_type()) } else { None };
        let init = if self.eat(TokenKind::Eq) { Some(self.parse_expr()) } else { None };

        if ty.is_none() && init.is_none() {
            let span = self.span_from(start);
            self.error_help(
                codes::EXPECTED_TYPE,
                span,
                "`let` needs a type or an initialiser",
                "neither a type nor a value is given",
                "write `let x: T` to default-initialise (spec §6.2), or `let x = value`",
            );
        }

        LetStmt { span: self.span_from(start), mutable, pat, ty, init }
    }

    /// `let mut (a, mut b)`: the first `mut` is every name's already (spec §7.1).
    pub(crate) fn refuse_second_mut(&mut self, mutable: bool, pat: &Pat) {
        let Some(name) = pat.marked().filter(|_| mutable) else { return };
        self.error_help(
            codes::EXPECTED_PATTERN,
            name.span,
            "this name is `mut` already",
            "the `mut` before the whole pattern marks it too",
            "write one or the other: `let mut (a, b)`, where every name can be changed, or \
             `let (a, mut b)`, where one can (spec §7.1)",
        );
    }

    /// One name or part of a tuple pattern, which may be `mut` by itself: `mut b` in `(a, mut b)`
    /// (spec §7.1, D-0229).
    fn parse_pat_element(&mut self) -> Pat {
        let marked = self.at(TokenKind::Mut).then(|| self.bump().span);
        let mut pat = self.parse_pat();
        let Some(span) = marked else { return pat };
        match pat.kind {
            PatKind::Ident(_) => pat.mutable = true,
            // Reported where it was read.
            PatKind::Error => {}
            PatKind::Wild | PatKind::Tuple(_) => self.error_help(
                codes::EXPECTED_PATTERN,
                span,
                "`mut` marks one name",
                "no name follows",
                "inside a tuple `mut` is written before each name that can be changed: `let (a, \
                 (mut b, c)) = …` (spec §7.1)",
            ),
        }
        pat
    }

    pub(crate) fn parse_pat(&mut self) -> Pat {
        let start = self.start();
        let kind = match self.peek() {
            TokenKind::Ident => {
                if self.cur_text() == "_" {
                    self.bump();
                    PatKind::Wild
                } else {
                    PatKind::Ident(self.parse_ident_or_error())
                }
            }
            // `let (x, y) = point()`
            TokenKind::LParen => {
                self.bump();
                let mut elems = Vec::new();
                loop {
                    self.skip_terminators();
                    if self.at(TokenKind::RParen) || self.at_end() {
                        break;
                    }
                    if self.stalled() {
                        continue;
                    }
                    elems.push(self.parse_pat_element());
                    if !self.eat(TokenKind::Comma) {
                        break;
                    }
                }
                self.expect_in(TokenKind::RParen, "to close a tuple pattern");
                PatKind::Tuple(elems)
            }
            // A `&` here is someone reaching for a reference binding, which `if let`, `for`
            // and `case` have (§10.3, §10.4, §18.61) and a plain `let` does not. The bare
            // "expected a name" left them with no way to find the form that does work —
            // and there is no `or` clause that binds by reference, since `or` only ever
            // appears in a `let`, so `if let … else` is the whole answer.
            TokenKind::Amp => {
                let span = self.peek_token().span;
                self.error_help(
                    codes::EXPECTED_PATTERN,
                    span,
                    "expected a binding name, found `&`",
                    "a `let` binding is always by value",
                    "reference bindings are written in `if let`, `for` and `case`: \
                     `if let &name = value { … } else { … }` refers to the value where it \
                     lives, and its `else` can diverge the way an `or` clause would \
                     (spec §9.4, D-0061)",
                );
                PatKind::Error
            }
            // `for mut x in xs`: the name is read as it stands, so what follows is still a
            // pattern (T-1003).
            TokenKind::Mut => {
                let span = self.bump().span;
                self.error_help(
                    codes::EXPECTED_PATTERN,
                    span,
                    "`mut` is not written here",
                    "not before this name",
                    "it follows `let`, or stands before one name of a tuple there, `let (a, mut b) \
                     = …`; a `for` binds a name that cannot be changed, so bind it again: `let mut \
                     x = x` (spec §7.1, §10.4)",
                );
                return self.parse_pat();
            }
            _ => {
                if let Some(name) = self.keyword_as_name(codes::EXPECTED_PATTERN, "a binding name")
                {
                    return Pat {
                        span: self.span_from(start),
                        mutable: false,
                        kind: PatKind::Ident(name),
                    };
                }
                let span = self.peek_token().span;
                let found = self.describe_current();
                self.error_labeled(
                    codes::EXPECTED_PATTERN,
                    span,
                    format!("expected a binding name, found {found}"),
                    "expected a name, `_`, or a tuple pattern",
                );
                PatKind::Error
            }
        };
        Pat { span: self.span_from(start), mutable: false, kind }
    }

    fn parse_while(&mut self, label: Option<Ident>) -> WhileStmt {
        let start = label.as_ref().map(|l| l.span.start).unwrap_or_else(|| self.start());
        let keyword = self.bump().span; // `while`
                                        // `while let e = q.pop()`: Rust's and Swift's (T-1242). Its name is read past.
        if self.at(TokenKind::Let) {
            let span = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                "Dazzle has no `while let`",
                "a loop's condition is a `bool`",
                "write `loop { let e = q.pop() or break … }`: the loop ends where there is no \
                 value (spec §9.4, §10.2)",
            );
            self.bump();
            self.skip_to_the_value();
        }
        let cond = self.parse_expr_no_struct();
        let body = self.parse_block();
        WhileStmt { span: self.span_from(start), label, cond, body, is_loop: false, keyword }
    }

    /// `loop { … }` (spec §10.2, D-0102): a `while` whose condition is a `true` spanning
    /// the keyword, so every phase that walks a `while` walks it unchanged, and `is_loop`
    /// for the two that must tell them apart: the formatter, and definite return.
    fn parse_loop(&mut self, label: Option<Ident>) -> WhileStmt {
        let start = label.as_ref().map(|l| l.span.start).unwrap_or_else(|| self.start());
        let keyword = self.peek_token().span;
        self.bump(); // `loop`
        let cond = Expr { span: keyword, kind: ExprKind::Bool(true) };
        let body = self.parse_block();
        WhileStmt { span: self.span_from(start), label, cond, body, is_loop: true, keyword }
    }

    /// `for (int i = 0; i < n; i++) { … }` and `foreach (x in xs) { … }`, read past.
    fn loop_of_c(&mut self, span: Span) {
        self.error_help(
            codes::EXPECTED_TOKEN,
            span,
            "Dazzle's `for` goes over a range or a collection",
            "not C's `for`",
            "write `for i in 0..n { … }`, or `for x in xs { … }`; any other loop is a `while` \
             (spec §10.2, §10.4)",
        );
        self.bump(); // `for`
        let mut open = 0usize;
        loop {
            match self.peek() {
                TokenKind::LParen => open += 1,
                TokenKind::RParen => open -= 1,
                TokenKind::Eof | TokenKind::LBrace | TokenKind::RBrace => break,
                _ => {}
            }
            self.bump();
            if open == 0 {
                break;
            }
        }
        if self.at(TokenKind::LBrace) {
            self.parse_block();
        }
    }

    /// `parallel for …` or `parallel { … }`, and with the most threads that run it,
    /// `parallel(n) for …` (spec §22.3, D-0288).
    fn parse_parallel(&mut self, label: Option<Ident>) -> StmtKind {
        let start = label.as_ref().map(|l| l.span.start).unwrap_or_else(|| self.start());
        let word = self.bump().span;
        let at_most = self.eat(TokenKind::LParen).then(|| {
            let n = self.parse_expr();
            self.expect_in(TokenKind::RParen, "after the most threads `parallel` may use");
            Box::new(n)
        });
        if self.at(TokenKind::For) {
            return StmtKind::For(ForStmt {
                parallel: Some(word),
                at_most,
                ..self.parse_for_from(label, start)
            });
        }
        if let Some(l) = label {
            self.report_help(
                codes::EXPECTED_TOKEN,
                l.span,
                "a `parallel` block takes no label",
                "no `break` or `continue` is about it",
                "a label names a loop, for a `break` or a `continue` in a loop within it (spec §10.2)",
            );
        }
        StmtKind::Parallel { at_most, body: self.parse_block() }
    }

    fn parse_for(&mut self, label: Option<Ident>) -> ForStmt {
        let start = label.as_ref().map(|l| l.span.start).unwrap_or_else(|| self.start());
        let mut f = self.parse_for_from(label, start);
        if let Some(all) = f.into.take() {
            self.report_help(
                codes::EXPECTED_TOKEN,
                all.span,
                "`into` is for a `parallel for`",
                "the passes of a plain `for` run one after another",
                "write to it in the body, or split the passes between threads with `parallel for` \
                 (spec §22.3)",
            );
        }
        f
    }

    /// A `for` from its keyword on, in a statement that began at `start`.
    fn parse_for_from(&mut self, label: Option<Ident>, start: u32) -> ForStmt {
        self.bump(); // `for`
        let mut bindings = vec![self.parse_for_binding()];
        while self.eat(TokenKind::Comma) {
            bindings.push(self.parse_for_binding());
        }
        self.expect_in(TokenKind::In, "in a `for` loop");
        let iter = self.parse_expr_no_struct();
        let into = self.parse_for_into();
        let body = self.parse_block();
        ForStmt {
            span: self.span_from(start),
            label,
            parallel: None,
            at_most: None,
            bindings,
            iter,
            into,
            body,
        }
    }

    /// `into all` after what a `parallel for` goes over (spec §22.3, D-0289). `into` is a keyword
    /// only there.
    fn parse_for_into(&mut self) -> Option<Box<Expr>> {
        if !(self.at(TokenKind::Ident) && self.cur_text() == "into") {
            return None;
        }
        let word = self.bump().span;
        let Some(name) = self.at(TokenKind::Ident).then(|| self.parse_ident()).flatten() else {
            let t = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                if self.at(TokenKind::LBrace) { word } else { t },
                "expected a name after `into`",
                "what is each thread's put together in?",
                "`into` names a variable that the body adds to, `parallel for &u in units into \
                 totals { totals.hits += u.hits }` (spec §22.3)",
            );
            return None;
        };
        let span = name.span;
        if self.at(TokenKind::Dot) || self.at(TokenKind::LBracket) {
            self.error_help(
                codes::EXPECTED_TOKEN,
                self.peek_token().span,
                "`into` takes a name",
                "a part of a value",
                "the body has one of its own by that name: gather in a variable, and put it here after \
                 the loop, or loop in a function that is given this as a `&mut` (spec §22.3)",
            );
            use TokenKind::{Dot, Ident, Int, LBracket, RBracket};
            while [Dot, Ident, Int, LBracket, RBracket].into_iter().any(|k| self.at(k)) {
                self.bump();
            }
        }
        Some(Box::new(Expr { span, kind: ExprKind::Path(name.into()) }))
    }

    /// `#for f: Serialize in Self::fields { … }` (spec §13.6, D-0197).
    fn parse_field_for(&mut self) -> FieldForStmt {
        let start = self.start();
        self.bump(); // `#`
        self.bump(); // `for`
        let keyword = self.span_from(start);
        let name = self.parse_ident_or_error();
        let mut bounds = Vec::new();
        if self.eat(TokenKind::Colon) {
            while let Some(p) = self.parse_type_path() {
                bounds.push(p);
                if !self.eat(TokenKind::Plus) {
                    break;
                }
            }
        }
        self.expect_in(TokenKind::In, "in a `#for` loop");
        let (ty, fields) = self.parse_type_fields();
        let body = self.parse_block();
        FieldForStmt { span: self.span_from(start), keyword, name, bounds, ty, fields, body }
    }

    /// `Self::fields` or `T::fields`: the type, and where `fields` is written.
    fn parse_type_fields(&mut self) -> (Type, Span) {
        let start = self.start();
        if self.at(TokenKind::SelfType) {
            let span = self.bump().span;
            if self.eat(TokenKind::ColonColon) && self.at(TokenKind::Ident) {
                let name = self.bump().span;
                if self.prev_text() == "fields" && !self.at(TokenKind::ColonColon) {
                    return (Type { span, kind: TypeKind::SelfType }, name);
                }
            }
        } else if self.at(TokenKind::Ident) {
            if let Some(mut p) = self.parse_type_path() {
                if p.segments.len() > 1
                    && p.segments
                        .last()
                        .is_some_and(|s| s.name.name == "fields" && s.generics.is_empty())
                {
                    let fields = p.segments.pop().map_or(p.span, |s| s.span);
                    p.span.end = p.segments.last().map_or(p.span.end, |s| s.span.end);
                    return (Type { span: p.span, kind: TypeKind::Path(p) }, fields);
                }
            }
        }
        // What is there instead is read to the `{`, so the body is still a body.
        if !self.at(TokenKind::LBrace) && self.start() == start {
            self.parse_expr_no_struct();
        }
        let span =
            if self.start() == start { self.peek_token().span } else { self.span_from(start) };
        self.error_help(
            codes::EXPECTED_TOKEN,
            span,
            "`#for` goes over the fields of a type",
            "expected `T::fields` here",
            "write `#for f in T::fields { … }`, or `Self::fields` in a trait or a method; a \
             loop over values is `for x in xs { … }` (spec §13.6)",
        );
        (Type { span, kind: TypeKind::Error }, span)
    }

    /// `e`, `&e` or `&mut e` (spec §10.4).
    fn parse_for_binding(&mut self) -> ForBinding {
        let start = self.start();
        let mode = self.parse_bind_mode();
        let pat = self.parse_pat();
        ForBinding { span: self.span_from(start), mode, pat }
    }

    /// The `&` or `&mut` in front of a `for` or `case` binding, if any.
    pub(crate) fn parse_bind_mode(&mut self) -> BindMode {
        if !self.eat(TokenKind::Amp) {
            return BindMode::Value;
        }
        if self.eat(TokenKind::Mut) {
            BindMode::RefMut
        } else {
            BindMode::Ref
        }
    }
}
