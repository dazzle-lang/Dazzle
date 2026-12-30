//! Recursive-descent parser with Pratt expression parsing (spec §20).
//!
//! **The parser always produces a tree.** It never returns early on an error: it reports,
//! synthesises an `Error` node, resynchronises, and continues. Spec §17.2 requires this
//! because the LSP runs this code on half-typed source on every keystroke.

use dz_ast::*;
use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_lex::{Token, TokenKind};
use dz_span::{FileId, Span};

mod cfg;
mod expr;
mod habits;
mod item;
mod macros;
mod stmt;
mod ty;

pub struct ParseResult {
    pub ast: SourceFileAst,
    pub diagnostics: Diagnostics,
}

/// Parse a token stream produced by [`dz_lex::lex`].
pub fn parse(file: FileId, src: &str, tokens: &[Token]) -> ParseResult {
    let mut p = Parser::new(file, src, tokens, None);
    let ast = p.parse_file();
    note_raw_strings_ended_early(&mut p.diags, tokens);
    ParseResult { ast, diagnostics: p.diags }
}

/// A raw string ends at the first backtick, so one holding a backtick ends early, and what
/// follows it, `` `scale by `gain` `` 's `gain`, is reported as if it were code. An error
/// right where a raw string closed, with no space between, says so (spec §2.5, T-0423).
fn note_raw_strings_ended_early(diags: &mut Diagnostics, tokens: &[Token]) {
    let ends: Vec<u32> =
        tokens.iter().filter(|t| t.kind == TokenKind::RawStr).map(|t| t.span.end).collect();
    if ends.is_empty() {
        return;
    }
    for d in diags.iter_mut() {
        let Some((_, span)) = d.primary_span() else { continue };
        if ends.binary_search(&span.start).is_ok() {
            d.notes.push(
                "a raw string ended at the backtick just before this: a raw string cannot hold \
                 a backtick, unless it is written between hashes, `` #`…`# `` (spec §2.5)"
                    .to_owned(),
            );
        }
    }
}

// --- macro expansions (spec §12) ---------------------------------------------------------
//
// An expansion is a run of tokens gathered from a macro's `expand` and from the invocation,
// so it has no single source to slice: each token comes with its own text. These entry
// points parse such a run with the same parser as a file, so expanded code gets exactly the
// diagnostics and the tree that written code would.

/// What a run of expansion tokens is parsed as.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Fragment {
    Ident,
    Literal,
    Type,
    Expr,
    Stmt,
    Block,
    /// Statements up to the end of the run.
    Code,
    Decl,
}

impl Fragment {
    /// The fragment kind a pattern names (spec §12.2).
    pub fn from_name(name: &str) -> Option<Fragment> {
        Some(match name {
            "ident" => Fragment::Ident,
            "literal" => Fragment::Literal,
            "type" => Fragment::Type,
            "expr" => Fragment::Expr,
            "stmt" => Fragment::Stmt,
            "block" => Fragment::Block,
            "code" => Fragment::Code,
            "decl" => Fragment::Decl,
            _ => return None,
        })
    }
}

/// Declarations, from an expansion's tokens.
pub fn parse_items(file: FileId, tokens: &[Token], texts: &[String]) -> (Vec<Item>, Diagnostics) {
    let mut p = Parser::new(file, "", tokens, Some(texts));
    let ast = p.parse_file();
    (ast.items, p.diags)
}

/// Statements, from an expansion's tokens.
pub fn parse_stmts(file: FileId, tokens: &[Token], texts: &[String]) -> (Vec<Stmt>, Diagnostics) {
    let mut p = Parser::new(file, "", tokens, Some(texts));
    let mut stmts = Vec::new();
    loop {
        p.skip_terminators();
        if p.at_end() {
            break;
        }
        if p.stalled() {
            continue;
        }
        if p.at(TokenKind::RBrace) {
            p.error_labeled(codes::EXPECTED_TOKEN, p.peek_token().span, "unexpected `}`", "here");
            p.bump();
            continue;
        }
        stmts.push(p.parse_stmt());
    }
    (stmts, p.diags)
}

/// One expression that must use every token, from an expansion's tokens.
///
/// An `expr` macro's expansion may bind first: `let` statements, then the expression that is
/// its value (spec §12.4, T-0621), so `let a = $a` evaluates a capture once. It is read as a
/// block whose last expression is its value; only an expansion is read this way.
pub fn parse_expr(file: FileId, tokens: &[Token], texts: &[String]) -> (Expr, Diagnostics) {
    let mut p = Parser::new(file, "", tokens, Some(texts));
    p.skip_terminators();
    let e = if p.at(TokenKind::Let) {
        let start = p.start();
        let mut stmts = Vec::new();
        while p.at(TokenKind::Let) {
            stmts.push(p.parse_stmt());
            p.skip_terminators();
        }
        let value = p.parse_expr();
        stmts.push(Stmt { span: value.span, docs: Vec::new(), kind: StmtKind::Expr(value) });
        let span = p.span_from(start);
        Expr { span, kind: ExprKind::Block(Block { span, stmts }) }
    } else {
        p.parse_expr()
    };
    p.skip_terminators();
    if !p.at_end() {
        let found = p.describe_current();
        p.error_labeled(
            codes::EXPECTED_TOKEN,
            p.peek_token().span,
            format!("expected the end of the expression, found {found}"),
            "the expansion goes on past one expression",
        );
    }
    (e, p.diags)
}

/// How many tokens from `start` one fragment of `kind` takes, for matching a macro pattern
/// (spec §12.2): the real parser decides where a type or an expression ends. `Err` holds
/// what the parser reported when the tokens there are not one.
pub fn fragment_len(
    file: FileId,
    tokens: &[Token],
    texts: &[String],
    start: usize,
    kind: Fragment,
) -> Result<usize, Diagnostics> {
    let mut p = Parser::new(file, "", tokens, Some(texts));
    p.pos = start;
    match kind {
        Fragment::Ident | Fragment::Literal => {
            let k = p.peek();
            let ok = if kind == Fragment::Ident {
                k == TokenKind::Ident
            } else {
                k.is_literal() || matches!(k, TokenKind::True | TokenKind::False)
            };
            if ok {
                return Ok(1);
            }
            let what = if kind == Fragment::Ident { "a name" } else { "a literal" };
            let found = p.describe_current();
            p.error_labeled(
                codes::EXPECTED_TOKEN,
                p.peek_token().span,
                format!("expected {what}, found {found}"),
                format!("expected {what} here"),
            );
        }
        Fragment::Type => {
            p.parse_type();
        }
        Fragment::Expr => {
            p.parse_expr();
        }
        Fragment::Stmt => {
            p.parse_stmt();
            // A statement takes its terminator with it; the fragment does not.
            if p.pos > start
                && p.tokens.get(p.pos - 1).map(|t| t.kind) == Some(TokenKind::Terminator)
            {
                p.pos -= 1;
            }
        }
        Fragment::Block => {
            p.parse_block();
        }
        Fragment::Decl => {
            if p.parse_item().is_none() {
                let found = p.describe_current();
                p.error_labeled(
                    codes::EXPECTED_ITEM,
                    p.peek_token().span,
                    format!("expected a declaration, found {found}"),
                    "expected a declaration here",
                );
            }
        }
        Fragment::Code => {
            // Everything up to the bracket that closes the enclosing group.
            let mut depth = 0i32;
            let mut i = start;
            while let Some(t) = tokens.get(i) {
                match t.kind {
                    TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
                    TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                        if depth == 0 {
                            break;
                        }
                        depth -= 1;
                    }
                    TokenKind::Eof => break,
                    _ => {}
                }
                i += 1;
            }
            return Ok(i - start);
        }
    }
    if p.diags.has_errors() || p.pos == start {
        if !p.diags.has_errors() {
            let found = p.describe_current();
            p.error_labeled(
                codes::EXPECTED_TOKEN,
                p.peek_token().span,
                format!("expected {}, found {found}", fragment_name(kind)),
                "not one here",
            );
        }
        return Err(p.diags);
    }
    Ok(p.pos - start)
}

fn fragment_name(kind: Fragment) -> &'static str {
    match kind {
        Fragment::Ident => "a name",
        Fragment::Literal => "a literal",
        Fragment::Type => "a type",
        Fragment::Expr => "an expression",
        Fragment::Stmt => "a statement",
        Fragment::Block => "a block",
        Fragment::Code => "statements",
        Fragment::Decl => "a declaration",
    }
}

pub(crate) struct Parser<'a> {
    pub(crate) file: FileId,
    pub(crate) src: &'a str,
    tokens: &'a [Token],
    /// Each token's text, when the tokens are an expansion's rather than one file's.
    texts: Option<&'a [String]>,
    pos: usize,
    pub(crate) diags: Diagnostics,
    /// Non-zero while parsing the head of `if`/`while`/`for`/`switch`/`with`, where a `{`
    /// starts the body rather than a struct literal.
    pub(crate) no_struct_literal: u32,
    /// The second half of a `>>` that closed a nested generic argument list.
    pending_gt: Option<Span>,
    /// Set while parsing the type after `as`, until its first path takes it: that path's
    /// `<` may be less-than, `k as i64 < max` (spec §11.1).
    pub(crate) cast_type: bool,
    /// Token index of the most recent diagnostic, used to suppress cascades.
    last_error_at: Option<usize>,
    /// The comma after a function type's clause of one path, and the clause's word: what a
    /// name right after it was probably meant to be part of ([`Parser::clause_went_on`]).
    clause_comma: Option<(usize, &'static str)>,
    /// Guards against a recovery path that fails to consume input.
    fuel: u32,
    /// Whether the `switch` being read has an arm already said to be written otherwise.
    pub(crate) said_of_arms: bool,
    /// How many `switch` bodies are open.
    pub(crate) switches: u32,
    /// How many expressions, types and statements are open around the current token.
    depth: u32,
    /// An `#if` or a macro invocation was parsed: see [`SourceFileAst::has_cfg_if`].
    pub(crate) saw_cfg_if: bool,
    pub(crate) saw_macro_call: bool,
    pub(crate) saw_local_item: bool,
    /// The operator of the binary expression `parse_expr_bp` last built itself, unwrapped:
    /// `None` when what it returned came whole from a prefix, parentheses among them. Read
    /// to refuse `a & b == c` but not `(a & b) == c` (spec §11.1).
    pub(crate) bare_op: Option<BinaryOp>,
}

/// How deep a source may nest. Far past what is written by hand or by a generator, and what
/// the later phases walk on the stack `dz` gives them.
const MAX_DEPTH: u32 = 1000;

impl<'a> Parser<'a> {
    fn new(
        file: FileId,
        src: &'a str,
        tokens: &'a [Token],
        texts: Option<&'a [String]>,
    ) -> Parser<'a> {
        Parser {
            file,
            src,
            tokens,
            texts,
            pos: 0,
            diags: Diagnostics::new(),
            no_struct_literal: 0,
            bare_op: None,
            pending_gt: None,
            cast_type: false,
            last_error_at: None,
            clause_comma: None,
            fuel: 0,
            said_of_arms: false,
            switches: 0,
            depth: 0,
            saw_cfg_if: false,
            saw_macro_call: false,
            saw_local_item: false,
        }
    }

    // --- nesting ----------------------------------------------------------

    /// Runs `parse` one level deeper, or `None` where the source is nested past [`MAX_DEPTH`]:
    /// reported once, and what is nested there skipped, up to the bracket that closes it, so
    /// that what is around it is read as it was written (T-0973).
    pub(crate) fn deeper<R>(&mut self, parse: impl FnOnce(&mut Self) -> R) -> Option<R> {
        if self.depth >= MAX_DEPTH {
            let span = self.peek_token().span;
            self.error_help(
                codes::NESTED_TOO_DEEPLY,
                span,
                "this is nested too deeply",
                "too deep from here",
                "name an inner part with a `let`, or move it into a function",
            );
            self.skip_nested();
            // Whatever is open around it finds its own end, or has this as the reason.
            self.last_error_at = Some(self.pos);
            return None;
        }
        self.depth += 1;
        let r = parse(self);
        self.depth -= 1;
        Some(r)
    }

    /// Skips to the end of the statement, or to a bracket closing one opened before here.
    fn skip_nested(&mut self) {
        let mut open = 0u32;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::Terminator if open == 0 => return,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => open += 1,
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    if open == 0 {
                        return;
                    }
                    open -= 1;
                }
                _ => {}
            }
            self.bump();
        }
    }

    // --- cursor -----------------------------------------------------------

    pub(crate) fn peek(&self) -> TokenKind {
        if self.pending_gt.is_some() {
            return TokenKind::Gt;
        }
        self.tokens.get(self.pos).map(|t| t.kind).unwrap_or(TokenKind::Eof)
    }

    pub(crate) fn peek_at(&self, n: usize) -> TokenKind {
        if self.pending_gt.is_some() {
            if n == 0 {
                return TokenKind::Gt;
            }
            return self.tokens.get(self.pos + n - 1).map(|t| t.kind).unwrap_or(TokenKind::Eof);
        }
        self.tokens.get(self.pos + n).map(|t| t.kind).unwrap_or(TokenKind::Eof)
    }

    pub(crate) fn peek_token(&self) -> Token {
        if let Some(span) = self.pending_gt {
            return Token::new(TokenKind::Gt, span);
        }
        self.tokens
            .get(self.pos)
            .copied()
            .unwrap_or_else(|| Token::new(TokenKind::Eof, self.eof_span()))
    }

    /// Close one level of generic arguments, splitting a `>>` if that is what the lexer
    /// produced for `Buffer<Vec<T>>`.
    ///
    /// The second `>` becomes a synthetic token that `peek`/`bump` serve transparently, so
    /// no other part of the parser has to know this happened.
    pub(crate) fn eat_gt(&mut self) -> bool {
        if self.pending_gt.is_some() {
            self.bump();
            return true;
        }
        if self.at(TokenKind::Shr) {
            let t = self.bump();
            self.pending_gt = Some(Span { start: t.span.start + 1, end: t.span.end });
            return true;
        }
        self.eat(TokenKind::Gt)
    }

    pub(crate) fn expect_gt(&mut self, context: &str) -> bool {
        if self.eat_gt() {
            return true;
        }
        let found = self.describe_current();
        let span = self.peek_token().span;
        self.error_labeled(
            codes::EXPECTED_TOKEN,
            span,
            format!("expected `>` {context}, found {found}"),
            "expected `>` here",
        );
        false
    }

    fn eof_span(&self) -> Span {
        self.tokens.last().map(|t| t.span).unwrap_or(Span::DUMMY)
    }

    pub(crate) fn at(&self, kind: TokenKind) -> bool {
        self.peek() == kind
    }

    pub(crate) fn at_end(&self) -> bool {
        self.peek() == TokenKind::Eof
    }

    pub(crate) fn bump(&mut self) -> Token {
        if let Some(span) = self.pending_gt.take() {
            self.fuel = 0;
            return Token::new(TokenKind::Gt, span);
        }
        let t = self.peek_token();
        if self.pos < self.tokens.len() {
            self.pos += 1;
        }
        self.fuel = 0;
        t
    }

    pub(crate) fn eat(&mut self, kind: TokenKind) -> bool {
        if self.at(kind) {
            self.bump();
            true
        } else {
            false
        }
    }

    /// Position for a span that starts at the current token.
    pub(crate) fn start(&self) -> u32 {
        self.peek_token().span.start
    }

    /// End of the previously consumed token, so spans do not swallow trailing trivia.
    pub(crate) fn prev_end(&self) -> u32 {
        if self.pos == 0 {
            0
        } else {
            self.tokens[self.pos - 1].span.end
        }
    }

    pub(crate) fn span_from(&self, start: u32) -> Span {
        Span { start, end: self.prev_end().max(start) }
    }

    /// The text of the token at index `i`: from the text table when parsing an expansion,
    /// whose tokens come from more than one source (spec §12), else from the file.
    fn text_at(&self, i: usize) -> &'a str {
        match self.texts {
            Some(texts) => texts.get(i).map_or("", String::as_str),
            None => self.tokens.get(i).map_or("", |t| &self.src[t.span.range()]),
        }
    }

    /// The text of the token `n` places past the current one.
    pub(crate) fn text_after(&self, n: usize) -> &'a str {
        self.text_at(self.pos + n)
    }

    /// The text of the current token.
    pub(crate) fn cur_text(&self) -> &'a str {
        if self.pending_gt.is_some() {
            return ">";
        }
        self.text_at(self.pos)
    }

    /// The character right after the current token, in the file: none in an expansion.
    pub(crate) fn after_current(&self) -> Option<char> {
        let end = self.peek_token().span.end as usize;
        self.src.get(end..).and_then(|rest| rest.chars().next())
    }

    /// The `{` of a body. Where it alone is missing, its line ends and the file has a `}` too
    /// many, the body is read as one all the same, since each of its lines and its `}` would be
    /// another error (T-1242).
    pub(crate) fn open_brace(&mut self, context: &str) -> bool {
        // `case 1:` as C and Python write it, or `if x:` as Python does.
        if self.at(TokenKind::Colon) {
            let span = self.peek_token().span;
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                format!("expected `{{` {context}, found `:`"),
                "not `:`",
                "a block goes in braces: `if x { … }`, `case 1 { … }`, and a `case` ends with its \
                 block, with no `break` (spec §10.1, §10.3)",
            );
            return false;
        }
        self.expect_in(TokenKind::LBrace, context)
            || (self.line_ended() && self.closes_more_than_it_opens())
    }

    /// Whether the line of the token just consumed ended with it.
    pub(crate) fn line_ended(&self) -> bool {
        self.at(TokenKind::Terminator) || self.prev_hid_line_end()
    }

    /// Whether the file has more `}` than `{`, asked once something is wrong.
    pub(crate) fn closes_more_than_it_opens(&self) -> bool {
        self.texts.is_none() && self.count(TokenKind::RBrace) > self.count(TokenKind::LBrace)
    }

    /// The other way round.
    pub(crate) fn opens_more_than_it_closes(&self) -> bool {
        self.texts.is_none() && self.count(TokenKind::LBrace) > self.count(TokenKind::RBrace)
    }

    fn count(&self, kind: TokenKind) -> usize {
        self.tokens.iter().filter(|t| t.kind == kind).count()
    }

    /// Whether the line before here ends in a string or a character that is not closed, which
    /// took a `)` with it (T-1242). What follows is then read from the end of that line.
    pub(crate) fn closed_in_text(&mut self) -> bool {
        let Some(at) = self.after_unclosed_text() else { return false };
        self.pos = at;
        self.last_error_at = Some(at);
        true
    }

    fn after_unclosed_text(&self) -> Option<usize> {
        if self.texts.is_some() {
            return None;
        }
        let mut at = self.pos;
        while at > 0 && self.tokens[at - 1].kind == TokenKind::Terminator {
            at -= 1;
        }
        let quote = match self.tokens.get(at.checked_sub(1)?)?.kind {
            TokenKind::Str => '"',
            TokenKind::Char => '\'',
            _ => return None,
        };
        let text = self.text_at(at - 1);
        let inside = text.strip_suffix(quote).filter(|t| !t.is_empty());
        let escaped = |t: &str| t.chars().rev().take_while(|c| *c == '\\').count() % 2 == 1;
        inside.is_none_or(escaped).then_some(at)
    }

    /// Whether a line ends between the current token and the next, read from the file: a
    /// token such as `?` keeps the lexer from writing a terminator after it (§2.2). False in
    /// an expansion, whose tokens come from more than one place.
    pub(crate) fn line_ends_after_current(&self) -> bool {
        if self.texts.is_some() || self.pending_gt.is_some() {
            return false;
        }
        match (self.tokens.get(self.pos), self.tokens.get(self.pos + 1)) {
            (Some(t), Some(next)) => self
                .src
                .get(t.span.end as usize..next.span.start as usize)
                .is_some_and(|between| between.contains(['\n', '\r'])),
            _ => true,
        }
    }

    /// Whether the token just consumed hid a line's end from the lexer, which writes no
    /// terminator after a token that may continue a line (§2.2), and a line ends after it:
    ///
    /// - a range's `..` or `..=`, so a range that ended there with no end ends its statement
    ///   too (T-0051);
    /// - a type's `?`, `let mut x: i32?`: `?` is kept on the lexer's list for Rust's `f()?`,
    ///   which is reported, and is never infix, so a type that ends with it ends its line
    ///   (T-0583);
    /// - a `>>` that closed two type argument lists, `List<Box<Node>>`, which is two `>`,
    ///   each of which ends a line (§2.2): a shift takes its operand before a statement's end
    ///   is asked for, so a `>>` consumed by then closed types (T-0583);
    /// - C's `x++` and `x--`, reported and read past (T-1550): any other `+` has taken its operand
    ///   by then.
    ///
    /// It is asked where an expression could go on too, not only where its statement ends
    /// (T-1439).
    pub(crate) fn prev_hid_line_end(&self) -> bool {
        if self.texts.is_some() || self.pending_gt.is_some() || self.pos == 0 {
            return false;
        }
        match (self.tokens.get(self.pos - 1), self.tokens.get(self.pos)) {
            (Some(prev), Some(cur))
                if matches!(
                    prev.kind,
                    TokenKind::DotDot
                        | TokenKind::DotDotEq
                        | TokenKind::Question
                        | TokenKind::Shr
                        | TokenKind::Plus
                        | TokenKind::Minus
                ) =>
            {
                self.src
                    .get(prev.span.end as usize..cur.span.start as usize)
                    .is_some_and(|between| between.contains(['\n', '\r']))
            }
            _ => false,
        }
    }

    /// C's `x++` or `x--`, just after the `x`. `a + +b` was never an expression; `a --b` is one,
    /// so a `--` is only this where it touches the value and nothing follows it on its line.
    pub(crate) fn at_step_by_one(&self) -> bool {
        if self.texts.is_some() || self.pending_gt.is_some() || self.pos == 0 {
            return false;
        }
        let token = |n: usize| self.tokens.get(self.pos + n);
        let (Some(a), Some(b)) = (token(0), token(1)) else { return false };
        if a.kind != b.kind || a.span.end != b.span.start {
            return false;
        }
        let next = token(2).map_or(TokenKind::Eof, |t| t.kind);
        let rest = token(2).map_or(b.span.end, |t| t.span.start);
        let ends_line = self
            .src
            .get(b.span.end as usize..rest as usize)
            .is_some_and(|between| between.contains(['\n', '\r']))
            || matches!(
                next,
                TokenKind::Terminator
                    | TokenKind::Eof
                    | TokenKind::RParen
                    | TokenKind::RBrace
                    | TokenKind::RBracket
            );
        match a.kind {
            TokenKind::Plus => true,
            TokenKind::Minus => ends_line && self.prev_end() == a.span.start,
            _ => false,
        }
    }

    /// The kind of the token just consumed.
    pub(crate) fn prev_kind(&self) -> TokenKind {
        self.tokens.get(self.pos.wrapping_sub(1)).map_or(TokenKind::Eof, |t| t.kind)
    }

    /// The text of the token just consumed.
    pub(crate) fn prev_text(&self) -> &'a str {
        self.text_at(self.pos.wrapping_sub(1))
    }

    // --- diagnostics ------------------------------------------------------

    /// One diagnostic per token position.
    ///
    /// Without this, a single mistake like `fn f( {` reports four times — a missing name,
    /// then a missing `:`, then a missing type, then a missing `)` — all pointing at the
    /// same character. Only the first is useful; the rest are the parser talking to
    /// itself.
    fn should_report(&mut self) -> bool {
        if self.last_error_at == Some(self.pos) {
            return false;
        }
        // The lexer makes an error token only for a character it has already reported
        // (DZ0102); "expected an expression, found `Error`" would say it a second time.
        if self.texts.is_none() && self.peek() == TokenKind::Error {
            self.last_error_at = Some(self.pos);
            return false;
        }
        self.last_error_at = Some(self.pos);
        true
    }

    pub(crate) fn error_labeled(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
    ) {
        if !self.should_report() {
            return;
        }
        self.diags.push(Diagnostic::error(code, msg.into()).at(self.file, span, label.into()));
    }

    pub(crate) fn error_help(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
    ) {
        self.report_help(code, span, msg, label, help);
    }

    /// [`Parser::error_help`], saying whether it reported — false where an earlier error
    /// at this token suppressed it — so a fix is attached only to a diagnostic that exists.
    pub(crate) fn report_help(
        &mut self,
        code: &'static str,
        span: Span,
        msg: impl Into<String>,
        label: impl Into<String>,
        help: impl Into<String>,
    ) -> bool {
        if !self.should_report() {
            return false;
        }
        self.diags.push(
            Diagnostic::error(code, msg.into())
                .at(self.file, span, label.into())
                .with_help(help.into()),
        );
        true
    }

    /// Attach a certain fix to the diagnostic just reported, replacing `span` with `text` —
    /// but only when parsing a file's own tokens. An expansion's tokens carry the spans of
    /// the invocation they came from, so an edit there would land on the wrong text. Call it
    /// only when [`Parser::report_help`] said it reported.
    pub(crate) fn fix_last(&mut self, title: impl Into<String>, span: Span, text: &str) {
        if self.texts.is_some() {
            return;
        }
        let edit = dz_diag::Edit { file: self.file, span, text: text.to_owned() };
        if let Some(d) = self.diags.iter_mut().last() {
            if d.fix.is_none() {
                d.fix = Some(dz_diag::Fix {
                    title: title.into(),
                    edits: vec![edit],
                    certain: true,
                    revises_fix: false,
                });
            }
        }
    }

    /// [`Parser::fix_last`] for a report made before what it replaces was read: `reports` is how
    /// many there were with it, and one made since is about something in there.
    pub(crate) fn fix_after(&mut self, reports: usize, title: &str, span: Span, text: &str) {
        if self.diags.len() == reports {
            self.fix_last(title, span, text);
        }
    }

    /// Describe the current token for an error message.
    pub(crate) fn describe_current(&self) -> String {
        let t = self.peek_token();
        match t.kind {
            TokenKind::Eof => "end of file".to_owned(),
            TokenKind::Terminator => "end of line".to_owned(),
            TokenKind::Ident => format!("`{}`", self.cur_text()),
            k if k.is_keyword() => format!("keyword `{}`", k.name()),
            k if k.is_literal() => format!("`{}`", self.cur_text()),
            k => format!("`{}`", k.name()),
        }
    }

    /// Consume `kind`, or report what was expected and leave the cursor where it is.
    pub(crate) fn expect_in(&mut self, kind: TokenKind, context: &str) -> bool {
        if self.eat(kind) {
            return true;
        }
        // `show("abc, 1)`: the `)` is in the string, which is reported, and the statement ends
        // with its line.
        if matches!(kind, TokenKind::RParen | TokenKind::RBracket) && self.closed_in_text() {
            return false;
        }
        let found = self.describe_current();
        let span = self.peek_token().span;
        // `f(g()?)`: Rust's `?` inside an expression (T-0059).
        if self.at(TokenKind::Question) {
            self.error_help(
                codes::EXPECTED_TOKEN,
                span,
                format!("expected `{}` {context}, found Rust's `?`", kind.name()),
                "Rust's `?`",
                "Dazzle passes a failure up with `or return`: `(g() or return)`, or bind it \
                 first, `let x = g() or return` (spec §9.5)",
            );
            return false;
        }
        self.error_labeled(
            codes::EXPECTED_TOKEN,
            span,
            format!("expected `{}` {context}, found {found}", kind.name()),
            format!("expected `{}` here", kind.name()),
        );
        false
    }

    // --- trivia -----------------------------------------------------------

    pub(crate) fn skip_terminators(&mut self) {
        while self.at(TokenKind::Terminator) {
            self.bump();
        }
    }

    /// Collect doc comments preceding a declaration.
    pub(crate) fn eat_docs(&mut self) -> Docs {
        let mut docs = Vec::new();
        loop {
            match self.peek() {
                TokenKind::DocComment => docs.push(self.bump().span),
                // Blank lines between doc lines are fine; a real token ends the run.
                TokenKind::Terminator if !docs.is_empty() => {
                    if self.peek_at(1) == TokenKind::DocComment {
                        self.bump();
                    } else {
                        break;
                    }
                }
                _ => break,
            }
        }
        docs
    }

    /// Save where the parser is so a speculative parse can be undone (see
    /// [`Parser::try_parse_generic_args`]).
    pub(crate) fn checkpoint(&self) -> Checkpoint {
        Checkpoint { pos: self.pos, diags: self.diags.len(), last_error_at: self.last_error_at }
    }

    /// Back to `at`, as if nothing had been read since: what was reported is discarded, and is
    /// not remembered as reported, or the parse that follows would keep quiet about the same
    /// token (`return a < }`, T-0814).
    pub(crate) fn restore(&mut self, at: Checkpoint) {
        self.pos = at.pos;
        self.pending_gt = None;
        self.diags.truncate(at.diags);
        self.last_error_at = at.last_error_at;
    }

    /// Detect a loop that is failing to make progress and force it forward.
    pub(crate) fn stalled(&mut self) -> bool {
        self.fuel += 1;
        if self.fuel > 64 {
            self.fuel = 0;
            if !self.at_end() {
                self.bump();
            }
            return true;
        }
        false
    }

    // --- identifiers ------------------------------------------------------

    pub(crate) fn parse_ident(&mut self) -> Option<Ident> {
        if self.at(TokenKind::Ident) {
            let t = self.bump();
            let name = self.prev_text();
            if dz_lex::RESERVED.contains(&name) {
                // Words another language spends on what Dazzle writes otherwise say what that
                // is: they are reserved so a habit is answered, not read as a name (§2.7).
                let help = match name {
                    "match" => {
                        "Dazzle's `match` is `switch` (spec §10.3); as a name, choose another"
                    }
                    "throw" | "catch" | "try" => {
                        "Dazzle has no exceptions: a function that can fail returns `error(...)`, \
                         and its caller handles it with `or` (spec §9); as a name, choose another"
                    }
                    _ => "choose a different name (spec §2.7 lists the reserved words)",
                };
                self.error_help(
                    codes::RESERVED_KEYWORD,
                    t.span,
                    format!("`{name}` is reserved for future use"),
                    "reserved word",
                    help,
                );
            }
            return Some(Ident::new(t.span, name));
        }
        if let Some(name) = self.keyword_as_name(codes::EXPECTED_TOKEN, "a name") {
            return Some(name);
        }
        let found = self.describe_current();
        let span = self.peek_token().span;
        self.error_labeled(
            codes::EXPECTED_TOKEN,
            span,
            format!("expected a name, found {found}"),
            "expected an identifier here",
        );
        None
    }

    /// A keyword where a name is wanted, and followed by what follows a name: `kills: i32`,
    /// `let own = 1` (T-1373). It is said to be the language's, and read as the name, so what
    /// follows it still parses. `None` for any other token, and for a keyword that begins
    /// something of its own on half-written code, `let` and then `return x` on the next line.
    /// A function's name is [`Parser::parse_fn_name`]'s.
    pub(crate) fn keyword_as_name(&mut self, code: &'static str, wanted: &str) -> Option<Ident> {
        let kind = self.peek();
        if !kind.is_keyword() || !matches!(self.peek_at(1), TokenKind::Colon | TokenKind::Eq) {
            return None;
        }
        let word = kind.name();
        let span = self.peek_token().span;
        self.error_help(
            code,
            span,
            format!("expected {wanted}, found keyword `{word}`"),
            "a keyword cannot be a name",
            format!("choose another name: `{word}` is a keyword (spec §2.7)"),
        );
        self.bump();
        Some(Ident::new(span, word))
    }

    /// `f: view fn(a: &mut A, b: &mut B) kills a, b`: a function type's clause takes one path,
    /// or several in parentheses, since a comma after one is the parameter list's or the next
    /// member's, so its `b` was "expected `:` after a parameter name" (spec §6.7, T-1373).
    /// `name_at` is the token after that comma. Reported, and the rest of the path read past.
    pub(crate) fn clause_went_on(&mut self, name_at: usize) -> bool {
        let Some((comma, word)) = self.clause_comma else { return false };
        let named = self.tokens.get(name_at).is_some_and(|t| t.kind == TokenKind::Ident);
        if name_at != comma + 1 || !named {
            return false;
        }
        self.pos = name_at;
        let span = self.peek_token().span;
        let name = self.cur_text().to_owned();
        self.error_help(
            codes::EXPECTED_TOKEN,
            span,
            format!("`{name}` is outside the function type's `{word}`, which ended at the comma"),
            "not part of the clause",
            format!(
                "several paths in a function type's clause are written in parentheses: \
                 `{word} (a, b)` (spec §6.7)"
            ),
        );
        while !matches!(
            self.peek(),
            TokenKind::Comma
                | TokenKind::RParen
                | TokenKind::RBrace
                | TokenKind::Terminator
                | TokenKind::Eof
        ) {
            self.bump();
        }
        true
    }

    pub(crate) fn parse_ident_or_error(&mut self) -> Ident {
        let span = self.peek_token().span;
        self.parse_ident().unwrap_or_else(|| Ident::new(span, "<error>"))
    }

    // --- recovery ---------------------------------------------------------

    /// Skip forward to something that can begin a declaration, or to `}` / EOF.
    pub(crate) fn recover_to_item(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RBrace => {
                    if depth == 0 {
                        return;
                    }
                    depth -= 1;
                    self.bump();
                }
                k if depth == 0 && (starts_item(k) || self.at_event()) => return,
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Skip to the end of the current statement. A `)` or `]` whose opening bracket was read
    /// before the mistake closes nothing here: counted, it ran on to the end of the file, and a
    /// second error said a `}` was missing (T-1003).
    pub(crate) fn recover_to_statement_end(&mut self) {
        let mut depth = 0i32;
        loop {
            match self.peek() {
                TokenKind::Eof => return,
                TokenKind::Terminator if depth == 0 => return,
                TokenKind::RBrace if depth == 0 => return,
                TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => {
                    depth += 1;
                    self.bump();
                }
                TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => {
                    depth = (depth - 1).max(0);
                    self.bump();
                }
                _ => {
                    self.bump();
                }
            }
        }
    }

    /// Whether the token `n` places on can only begin a statement, never a declaration.
    pub(crate) fn statement_at(&self, n: usize) -> bool {
        use TokenKind::*;
        matches!(
            self.peek_at(n),
            Return | Let | If | For | While | Switch | Break | Continue | Defer | SelfValue
        ) || (self.peek_at(n) == Ident
            && matches!(self.peek_at(n + 1), Eq | Dot | LBracket | PlusEq | MinusEq))
    }

    /// A statement where a declaration or a member belongs, after a body that ended: the body has
    /// a `}` too many, which closed it early (T-1003). Reported here, with the `}` that did, and
    /// the rest of the body read as its statements, up to the `}` meant to close it, so what
    /// follows is read as it was written. Only where the file has more `}` than `{`: a stray
    /// statement in a file whose braces match is not one.
    pub(crate) fn body_closed_early(&mut self, expected: &str, name: &str, body: Span) -> bool {
        let statement = self.statement_at(0);
        if !statement || !self.closes_more_than_it_opens() {
            return false;
        }
        let at = self.peek_token().span;
        let found = self.describe_current();
        let closed = Span { start: body.end.saturating_sub(1), end: body.end };
        if self.should_report() {
            self.diags.push(
                Diagnostic::error(
                    codes::EXPECTED_ITEM,
                    format!("expected {expected}, found {found}"),
                )
                .at(self.file, at, format!("a statement, after the end of `{name}`"))
                .with_label(dz_diag::Label::secondary(
                    self.file,
                    closed,
                    format!("`{name}` ends here"),
                ))
                .with_help(format!(
                    "the file has more `}}` than `{{`: if this belongs to `{name}`, a `}}` \
                         before it is one too many"
                )),
            );
        }
        let start = self.start();
        self.parse_block_body(start);
        true
    }
}

/// Where a speculative parse began: [`Parser::checkpoint`].
pub(crate) struct Checkpoint {
    pos: usize,
    diags: usize,
    last_error_at: Option<usize>,
}

/// Tokens that can begin a top-level declaration, used as resynchronisation points.
pub(crate) fn starts_item(k: TokenKind) -> bool {
    use TokenKind::*;
    // `unsafe` is not here: it begins a block as often as an `unsafe fn`, and the statement
    // parser asks this question to tell a nested declaration from a statement.
    matches!(
        k,
        Import
            | Pub
            | Fn
            | Extern
            | Mut
            | Struct
            | Union
            | Enum
            | Trait
            | Impl
            | Const
            | Static
            | Macro
            | Hash
    )
}
