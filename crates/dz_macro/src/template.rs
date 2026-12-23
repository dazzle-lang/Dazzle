//! Writing an expansion: a macro's `expand` with its captures filled in (spec §12.3).
//!
//! The result is a run of tokens, each carrying its own text, so the real parser can read
//! it. A token the macro wrote is given the invocation's name as its span, which is where a
//! diagnostic about code the user did not write belongs (spec §12.6) and how hygiene tells
//! the macro's names from the caller's (spec §12.4). A captured token keeps its own span:
//! a mistake in a state's body is reported in the body.

use dz_ast::*;
use dz_diag::{codes, Diagnostic};
use dz_lex::TokenKind;
use dz_span::{FileId, Span};

use crate::matcher::{Binding, Captures};

pub(crate) struct Writer<'a> {
    pub file: FileId,
    /// The invocation's tokens, as matched.
    pub input: &'a [MacroToken],
    /// Where the macro's own tokens point: the invocation's `#name`.
    pub name_span: Span,
    pub out: Vec<MacroToken>,
    pub error: Option<Diagnostic>,
}

/// The `#for` variables in scope, innermost last.
type Env<'b> = Vec<(&'b str, &'b Binding)>;

impl<'a> Writer<'a> {
    pub(crate) fn write<'b>(
        &mut self,
        nodes: &'b [TemplateNode],
        top: &'b Captures,
        env: &mut Env<'b>,
    ) {
        for n in nodes {
            if self.error.is_some() {
                return;
            }
            match n {
                TemplateNode::Token(t) => self.own(t.kind, &t.text),
                TemplateNode::Var(v) => {
                    let Some((b, used)) = lookup(v, top, env) else { continue };
                    self.binding(b);
                    // `$e.len` where `$e` is an expression: the rest is Dazzle's own `.`.
                    for name in &v.path[used..] {
                        self.own(TokenKind::Dot, ".");
                        self.own(TokenKind::Ident, &name.name);
                    }
                }
                TemplateNode::For { var, list, sep, body, .. } => {
                    let Some((b, _)) = lookup(list, top, env) else { continue };
                    let elems: Vec<&Binding> = match b {
                        Binding::Many { elems, .. } => elems.iter().collect(),
                        Binding::Absent => Vec::new(),
                        other => vec![other],
                    };
                    for (i, e) in elems.iter().enumerate() {
                        if i > 0 {
                            if let Some(s) = sep {
                                self.own(s.kind, &s.text);
                            }
                        }
                        env.push((var.name.as_str(), e));
                        self.write(body, top, env);
                        env.pop();
                    }
                }
                TemplateNode::If { negated, cond, then, otherwise, .. } => {
                    let present = lookup(cond, top, env).is_some_and(|(b, _)| b.present());
                    if present != *negated {
                        self.write(then, top, env);
                    } else if let Some(o) = otherwise {
                        self.write(o, top, env);
                    }
                }
                TemplateNode::Error { at, message, .. } => {
                    let span = at
                        .as_ref()
                        .and_then(|v| lookup(v, top, env))
                        .and_then(|(b, _)| b.range())
                        .and_then(|(s, e)| crate::table::run_span(&self.input[s..e]))
                        .unwrap_or(self.name_span);
                    self.error = Some(
                        Diagnostic::error(codes::MACRO_ERROR, string_value(&message.text)).at(
                            self.file,
                            span,
                            "rejected by the macro",
                        ),
                    );
                }
            }
        }
    }

    /// A token the macro itself wrote.
    fn own(&mut self, kind: TokenKind, text: &str) {
        self.out.push(MacroToken { kind, span: self.name_span, text: text.to_owned() });
    }

    /// A capture as the invocation wrote it, each `expr` in it as one value.
    fn binding(&mut self, b: &Binding) {
        match b {
            Binding::Tokens { start, end, expr: true } => self.expr(*start, *end),
            // Its separators as they were, and each element as it would be alone.
            Binding::Many { start, end, elems } => {
                let mut at = *start;
                for elem in elems {
                    let Some((s, e)) = elem.range() else { continue };
                    self.out.extend(self.input[at..s].iter().cloned());
                    self.binding(elem);
                    at = e;
                }
                self.out.extend(self.input[at..*end].iter().cloned());
            }
            _ => {
                if let Some((s, e)) = b.range() {
                    self.out.extend(self.input[s..e].iter().cloned());
                }
            }
        }
    }

    /// An `expr` capture, in brackets where the code around it could otherwise take it apart:
    /// `$a * $a` of `1 + 2` is 9 (spec §12.3, D-0183). The brackets are empty places at the two
    /// ends of what the caller wrote, so an expression widened to hold them is still the
    /// caller's text, to a diagnostic and to `#expr_text`.
    fn expr(&mut self, start: usize, end: usize) {
        let written = &self.input[start..end];
        let (Some(first), Some(last)) = (written.first(), written.last()) else { return };
        if stands_alone(written) {
            self.out.extend(written.iter().cloned());
            return;
        }
        let bracket = |kind, at: u32, text: &str| MacroToken {
            kind,
            span: Span::at(at as usize),
            text: text.to_owned(),
        };
        self.out.push(bracket(TokenKind::LParen, first.span.start, "("));
        self.out.extend(written.iter().cloned());
        self.out.push(bracket(TokenKind::RParen, last.span.end, ")"));
    }
}

/// Whether nothing written beside an expression can take a part of it: a name, a literal or a
/// group, with the fields, calls, indexes and `^`s after it. Anything else, `a + b`, `-a`, `&a`,
/// `if a { b }`, `P{ x: 1 }`, is bracketed: a `{` after an `if`'s condition would begin its block.
fn stands_alone(written: &[MacroToken]) -> bool {
    use TokenKind::*;
    // `..t` spreads a tuple where it is written, and only there.
    if written.first().is_some_and(|t| t.kind == DotDot) {
        return true;
    }
    let mut depth = 0i32;
    for (i, t) in written.iter().enumerate() {
        match t.kind {
            LBrace if depth == 0 => return false,
            LParen | LBracket | LBrace => depth += 1,
            RParen | RBracket | RBrace => depth -= 1,
            _ if depth > 0 => {}
            Ident | SelfValue | SelfType | True | False | None | Null => {}
            Dot | ColonColon | Hash => {}
            // `p^`, and `max!(…)`: after what they belong to, never before it.
            Caret | Bang if i > 0 => {}
            k if k.is_literal() => {}
            _ => return false,
        }
    }
    true
}

/// What `$a.b` names: a `#for` variable or a capture, then a capture inside each `syntax`
/// rule the path goes through. Returns how many of the path's names that used.
fn lookup<'b>(v: &VarRef, top: &'b Captures, env: &Env<'b>) -> Option<(&'b Binding, usize)> {
    let first = v.path[0].name.as_str();
    let mut b: &'b Binding =
        env.iter().rev().find(|(n, _)| *n == first).map(|(_, b)| *b).or_else(|| top.get(first))?;
    let mut used = 1;
    while used < v.path.len() {
        let Binding::Rule { captures, .. } = b else { break };
        let Some(next) = captures.get(&v.path[used].name) else { break };
        b = next;
        used += 1;
    }
    Some((b, used))
}

/// A string literal's value, for `#error`'s message.
fn string_value(lit: &str) -> String {
    let inner = lit.strip_prefix('"').and_then(|s| s.strip_suffix('"'));
    let Some(inner) = inner else {
        return dz_lex::raw_string_body(lit).to_owned();
    };
    let mut out = String::new();
    let mut chars = inner.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('n') => out.push('\n'),
            Some('t') => out.push('\t'),
            Some(other) => out.push(other),
            None => {}
        }
    }
    out
}

/// Line breaks as the lexer leaves them (spec §2.2): never two in a row, none at the start,
/// none after a token that continues the line, and none before a closing `)` or `]`. A
/// capture that emitted nothing, or a `#for` that ran no times, would otherwise leave gaps
/// the lexer could never have produced.
pub(crate) fn normalise(tokens: Vec<MacroToken>) -> Vec<MacroToken> {
    let mut out: Vec<MacroToken> = Vec::with_capacity(tokens.len());
    for t in tokens {
        if t.kind == TokenKind::Terminator {
            match out.last() {
                None => continue,
                Some(p) if p.kind == TokenKind::Terminator => continue,
                Some(p) if p.kind.suppresses_following_terminator() => continue,
                _ => {}
            }
        } else if matches!(t.kind, TokenKind::RParen | TokenKind::RBracket) {
            while out.last().is_some_and(|p| p.kind == TokenKind::Terminator) {
                out.pop();
            }
        }
        out.push(t);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` as the tokens of an invocation.
    fn tokens(text: &str) -> Vec<MacroToken> {
        let lexed = dz_lex::lex(FileId(0), text);
        let written = |t: &dz_lex::Token| {
            text.get(t.span.start as usize..t.span.end as usize).unwrap_or("").to_owned()
        };
        lexed
            .tokens
            .iter()
            .filter(|t| !matches!(t.kind, TokenKind::Eof | TokenKind::Terminator))
            .map(|t| MacroToken { kind: t.kind, span: t.span, text: written(t) })
            .collect()
    }

    /// Every expression an operator, a `.` or a `{` beside it could take a part of is bracketed,
    /// and one that nothing can is left as the caller wrote it (spec §12.3, D-0183).
    #[test]
    fn an_expression_is_bracketed_only_where_it_could_come_apart() {
        for alone in [
            "a",
            "4.5",
            "\"text\"",
            "self.items[i + 1]",
            "f(a + b).c",
            "lib::MAX",
            "(a + b)",
            "[1, 2 * 3]",
            "p^.next",
            "max!(a, b + 1)",
            ".Red",
            "#line",
            "..t",
        ] {
            assert!(stands_alone(&tokens(alone)), "{alone}");
        }
        for apart in [
            "a + b",
            "-a",
            "!a",
            "&a",
            "&mut a",
            "a as i64",
            "f() or 0",
            "0..n",
            "1..",
            "Point{ x: 1 }",
            "if a { b } else { c }",
            "fn(x: i32) -> i32 { return x }",
            "a == b",
        ] {
            assert!(!stands_alone(&tokens(apart)), "{apart}");
        }
    }

    /// The brackets take no place of their own, so what is reported of the expression is
    /// reported of what the caller wrote (spec §12.6).
    #[test]
    fn the_brackets_are_at_the_ends_of_what_was_written() {
        let input = tokens("a + b");
        let mut w = Writer {
            file: FileId(0),
            input: &input,
            name_span: Span::at(99),
            out: Vec::new(),
            error: None,
        };
        w.binding(&Binding::Tokens { start: 0, end: input.len(), expr: true });
        let text: Vec<&str> = w.out.iter().map(|t| t.text.as_str()).collect();
        assert_eq!(text, ["(", "a", "+", "b", ")"]);
        assert_eq!((w.out[0].span, w.out[4].span), (Span::at(0), Span::at(5)));
    }
}
