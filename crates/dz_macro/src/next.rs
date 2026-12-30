//! What may come next at a cursor inside a half-typed invocation, for the editor (spec §17.4
//! item 5, T-0028).
//!
//! The grammar is the macro's own `pattern` and `syntax` rules, already parsed and checked
//! (§12.1–12.3), so nothing is guessed: the invocation's tokens before the cursor are matched
//! with an `Eof` standing for the cursor, and what the matcher tests at that `Eof` is what may
//! follow. Matching never backtracks, so a prefix matches the same way however it goes on:
//! each optional part tried there and skipped, and then the first part that must be there,
//! or the end of the pattern.

use dz_ast::*;
use dz_lex::{Token, TokenKind};
use dz_parse::Fragment;
use dz_span::{FileId, Span};

use crate::matcher::Matcher;
use crate::walk::{self, Hooks};

/// What may follow the cursor in an invocation.
#[derive(Debug, Default)]
pub struct Next {
    /// The invocation, `#machine` or `trace!`, as written.
    pub spelled: String,
    /// The pattern's own words that may come next, in the order the pattern has them:
    /// `state`, and punctuation such as `(` or `}`.
    pub words: Vec<String>,
    /// The kinds of fragment that may begin there, by the names a pattern gives them:
    /// `ident`, `expr`, `code` (§12.2).
    pub fragments: Vec<&'static str>,
    /// A fragment that runs up to the cursor and may go on, as a state's `code` body: what
    /// is typed there is ordinary Dazzle.
    pub inside: Option<&'static str>,
}

impl Next {
    /// Whether ordinary code may be typed at the cursor, a fragment that holds an
    /// expression, a type, statements or declarations: there the editor's own completion
    /// applies.
    pub fn takes_code(&self) -> bool {
        let code = |f: &&str| !matches!(*f, "ident" | "literal");
        self.inside.iter().any(code) || self.fragments.iter().any(code)
    }
}

/// The name a pattern gives a fragment kind (§12.2).
pub fn fragment_name(f: Fragment) -> &'static str {
    match f {
        Fragment::Ident => "ident",
        Fragment::Literal => "literal",
        Fragment::Type => "type",
        Fragment::Expr => "expr",
        Fragment::Stmt => "stmt",
        Fragment::Block => "block",
        Fragment::Code => "code",
        Fragment::Decl => "decl",
    }
}

/// What may come next at `offset` in `src`, the text of `file`, when it is inside an
/// invocation of a macro `decl_of` knows; `None` anywhere else, or where what is typed
/// before the cursor does not match the macro's pattern already. A word the cursor is in or
/// right after is left out of the match, as it is what is being completed.
pub fn next_at(
    file: FileId,
    src: &str,
    offset: u32,
    decl_of: &dyn Fn(&MacroCall) -> Option<MacroDecl>,
) -> Option<Next> {
    let lexed = dz_lex::lex(file, src);
    let mut ast = dz_parse::parse(file, src, &lexed.tokens).ast;
    let call = invocation_at(&mut ast, src, offset)?;
    let decl = decl_of(&call)?;
    let pattern = decl.pattern.as_deref()?;

    let word = |t: &MacroToken| t.text.starts_with(|c: char| c.is_alphanumeric() || c == '_');
    let before: Vec<&MacroToken> = call
        .tokens
        .iter()
        .take_while(|t| t.span.end < offset || (t.span.end == offset && !word(t)))
        .collect();
    let mut toks: Vec<Token> = before.iter().map(|t| Token::new(t.kind, t.span)).collect();
    let mut texts: Vec<String> = before.iter().map(|t| t.text.clone()).collect();
    toks.push(Token::new(TokenKind::Eof, Span::at(offset as usize)));
    texts.push(String::new());

    let mut m = Matcher::new(file, &decl, &toks, &texts);
    m.probe = Some(toks.len() - 1);
    let _ = m.run(pattern);
    let found = m.found.into_inner();
    if !found.reached {
        return None;
    }
    Some(Next {
        spelled: macro_spelling(call.bang, &call.path_text()),
        words: found.words,
        fragments: found.fragments.into_iter().map(fragment_name).collect(),
        inside: found.inside.map(fragment_name),
    })
}

/// The invocation whose tokens hold `offset`: after its name, up to its end, or past it on
/// the same line, where the next token would still be the invocation's.
fn invocation_at(ast: &mut SourceFileAst, src: &str, offset: u32) -> Option<MacroCall> {
    struct Find<'s> {
        src: &'s str,
        offset: u32,
        found: Option<MacroCall>,
    }
    impl Find<'_> {
        fn look(&mut self, call: &MacroCall) {
            let end = call.span.end;
            let past = (end..self.offset)
                .all(|i| matches!(self.src.as_bytes().get(i as usize), Some(b' ' | b'\t')));
            if call.name_span.end < self.offset && (self.offset <= end || past) {
                self.found = Some(call.clone());
            }
        }
    }
    impl Hooks for Find<'_> {
        fn stmts(&mut self, stmts: &mut Vec<Stmt>) {
            for s in stmts.iter() {
                if let StmtKind::Macro(call) = &s.kind {
                    self.look(call);
                }
            }
        }
        fn expr(&mut self, e: &mut Expr) {
            if let ExprKind::MacroCall(call) = &e.kind {
                self.look(call);
            }
        }
    }
    let mut find = Find { src, offset, found: None };
    for item in &ast.items {
        if let ItemKind::MacroInvocation(call) = &item.kind {
            find.look(call);
        }
    }
    if find.found.is_none() {
        walk::items(&mut find, &mut ast.items);
    }
    find.found
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `tests/run/machine`'s grammar, and an invocation of it cut at `|`.
    const MACHINE: &str = "macro machine -> decl {
    syntax Param {
        $name: ident : $type: type
    }
    syntax State {
        state $name: ident $( ( $fields: [,]Param ) )? {
            $body: code
        }
    }
    pattern {
        $name: ident ( $params: [,]Param ) {
            $states: []State
        }
    }
    expand {}
}

";

    fn next(invocation: &str) -> Option<Next> {
        let cut = invocation.find('|').expect("a cursor");
        let src = format!("{MACHINE}{}{}", &invocation[..cut], &invocation[cut + 1..]);
        let offset = (MACHINE.len() + cut) as u32;
        let file = FileId(0);
        let lexed = dz_lex::lex(file, &src);
        let decls = dz_parse::parse(file, &src, &lexed.tokens).ast;
        let decl_of = |call: &MacroCall| {
            decls.items.iter().find_map(|i| match &i.kind {
                ItemKind::Macro(d) if d.name.name == call.name() => Some(d.clone()),
                _ => None,
            })
        };
        next_at(file, &src, offset, &decl_of)
    }

    #[test]
    fn the_words_a_repetition_may_begin_with_and_what_ends_it() {
        let n = next("#machine Button(input: &Input) {\n    |\n}\n").expect("inside");
        assert_eq!(n.words, ["state", "}"]);
        assert!(!n.takes_code());
        let n = next("#machine Button(input: &Input) {\n    state Idle {\n    }\n    st|\n}\n")
            .unwrap();
        assert_eq!(n.words, ["state", "}"], "the word being typed is what is completed");
    }

    #[test]
    fn an_optional_part_and_what_follows_it() {
        let n = next("#machine Button(input: &Input) {\n    state Idle |\n}\n").unwrap();
        assert_eq!(n.words, ["(", "{"]);
        let n = next("#machine Button|").unwrap();
        assert_eq!(n.fragments, ["ident"], "a name of the user's own: nothing to offer");
        let n = next("#machine Button |").unwrap();
        assert_eq!(n.words, ["("]);
    }

    #[test]
    fn inside_a_code_fragment_ordinary_completion_applies() {
        let n = next("#machine Button(input: &Input) {\n    state Idle {\n        let x = 1\n        |\n    }\n}\n").unwrap();
        assert_eq!(n.inside, Some("code"));
        assert!(n.takes_code());
    }

    #[test]
    fn a_prefix_that_does_not_match_says_nothing() {
        assert!(next("#machine Button(input: &Input) {\n    banana |\n}\n").is_none());
        assert!(next("on start() {\n    let x = |1\n}\n").is_none(), "no invocation");
    }
}
