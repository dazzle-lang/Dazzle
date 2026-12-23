//! What the text around the cursor says a completion is for (spec §17.4): read off the lexer's tokens,
//! so what a string or a comment holds is never taken for code, and from the text alone, which the
//! analysis beside it may be a few keystrokes behind.

use dz_diag::codes;
use dz_lex::{CommentKind, Token, TokenKind};
use dz_span::FileId;

/// The tokens before `offset`, or `None` inside a comment or a string, where there is nothing to
/// offer. A line read as text took the `//` of `"https://…"` for a comment, and an escaped quote for
/// the end of a string (T-0859).
pub(super) fn tokens_before(text: &str, offset: usize) -> Option<Vec<Token>> {
    let before = &text[..offset];
    let lexed = dz_lex::lex(FileId(0), before);
    // An earlier string left open is the program's mistake, on a line of its own.
    let open = lexed.diagnostics.iter().any(|d| {
        d.code == Some(codes::UNTERMINATED_BLOCK_COMMENT)
            || d.code == Some(codes::UNTERMINATED_RAW_STRING)
            || d.code == Some(codes::UNTERMINATED_STRING)
                && d.primary_span()
                    .is_some_and(|(_, s)| !before[s.start as usize..].contains(['\n', '\r']))
    });
    let line = before.rfind(['\n', '\r']).map_or(0, |i| i + 1);
    let comment =
        lexed.comments.iter().any(|c| c.kind == CommentKind::Line && c.span.start as usize >= line);
    let doc = lexed
        .tokens
        .iter()
        .any(|t| t.kind == TokenKind::DocComment && t.span.start as usize >= line);
    if open || comment || doc {
        return None;
    }
    let mut tokens = lexed.tokens;
    tokens.retain(|t| !matches!(t.kind, TokenKind::Eof | TokenKind::Terminator));
    Some(tokens)
}

/// Where the last `{` still open before the end of `tokens` is, past every `(`, `[` and `{` closed
/// again. `None` when the innermost bracket still open is another.
fn open_brace(tokens: &[Token]) -> Option<usize> {
    let mut depth = 0;
    for (i, t) in tokens.iter().enumerate().rev() {
        match t.kind {
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth += 1,
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace if depth > 0 => depth -= 1,
            TokenKind::LBrace => return Some(i),
            TokenKind::LParen | TokenKind::LBracket => return None,
            _ => {}
        }
    }
    None
}

/// The struct literal whose next field is being written: `Color{ r: 1, ` at the cursor.
#[derive(Debug, PartialEq)]
pub(super) struct Literal {
    /// `Color`, or `shapes::Square`, or a union's variant, `Shape::Circle`.
    pub path: Vec<String>,
    /// The fields already written.
    pub given: Vec<String>,
}

/// `tokens` end before the name being typed.
pub(super) fn literal(text: &str, tokens: &[Token]) -> Option<Literal> {
    let last = tokens.last()?;
    if !matches!(last.kind, TokenKind::LBrace | TokenKind::Comma) {
        return None;
    }
    let open = open_brace(tokens)?;
    // Its brace is against the type, which a block's never is: `for x in List {`.
    let mut i = open.checked_sub(1)?;
    if tokens[i].span.end != tokens[open].span.start {
        return None;
    }
    if matches!(tokens[i].kind, TokenKind::Gt | TokenKind::Shr) {
        let mut depth = 0;
        loop {
            match tokens[i].kind {
                TokenKind::Gt => depth += 1,
                TokenKind::Shr => depth += 2,
                TokenKind::Lt => depth -= 1,
                _ => {}
            }
            i = i.checked_sub(1)?;
            if depth <= 0 {
                break;
            }
        }
    }
    let mut path = Vec::new();
    loop {
        if !matches!(tokens[i].kind, TokenKind::Ident | TokenKind::SelfType) {
            return None;
        }
        path.push(tokens[i].text(text).to_owned());
        if i < 2 || tokens[i - 1].kind != TokenKind::ColonColon {
            break;
        }
        i -= 2;
    }
    path.reverse();
    let mut given = Vec::new();
    let mut depth = 0;
    for w in tokens[open + 1..].windows(2) {
        match w[0].kind {
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Ident if depth == 0 && w[1].kind == TokenKind::Colon => {
                given.push(w[0].text(text).to_owned());
            }
            _ => {}
        }
    }
    Some(Literal { path, given })
}

/// A `case` whose pattern is being written, `case Circle(c)` (spec §10.3).
#[derive(Debug, PartialEq)]
pub(super) struct CaseArm {
    /// The bytes the `switch`'s subject is written in.
    pub subject: (u32, u32),
    /// The variants the arms before it, and this one, name.
    pub given: Vec<String>,
}

/// `tokens` end before the name being typed.
pub(super) fn case_arm(text: &str, tokens: &[Token]) -> Option<CaseArm> {
    // `case A, B`: back over the variants already in this arm.
    let mut i = tokens.len();
    while i > 1 && tokens[i - 1].kind == TokenKind::Comma && tokens[i - 2].kind == TokenKind::Ident
    {
        i -= 2;
    }
    if i == 0 || tokens[i - 1].kind != TokenKind::Case {
        return None;
    }
    let open = open_brace(&tokens[..i - 1])?;
    let mut depth = 0;
    let mut at = open;
    let switch = loop {
        at = at.checked_sub(1)?;
        match tokens[at].kind {
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth += 1,
            TokenKind::LParen | TokenKind::LBracket | TokenKind::LBrace => depth -= 1,
            TokenKind::Switch if depth == 0 => break at,
            _ => {}
        }
        if depth < 0 {
            return None;
        }
    };
    if switch + 1 == open {
        return None;
    }
    let subject = (tokens[switch + 1].span.start, tokens[open - 1].span.end);
    let (mut given, mut depth, mut pattern) = (Vec::new(), 0, false);
    for t in &tokens[open + 1..] {
        match t.kind {
            TokenKind::LBrace => (depth, pattern) = (depth + 1, false),
            TokenKind::LParen | TokenKind::LBracket => depth += 1,
            TokenKind::RParen | TokenKind::RBracket | TokenKind::RBrace => depth -= 1,
            TokenKind::Case if depth == 0 => pattern = true,
            TokenKind::Ident if depth == 0 && pattern => given.push(t.text(text).to_owned()),
            _ => {}
        }
    }
    Some(CaseArm { subject, given })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(text: &str) -> Option<Vec<Token>> {
        tokens_before(text, text.len())
    }

    #[test]
    fn a_string_or_a_comment_is_quiet_and_what_it_holds_is_not_code() {
        for quiet in
            ["// let", "x // le", "/// Doc", "f(\"le", "f(\"a \\\" b", "/* a\n b", "f(\"a // b"]
        {
            assert!(at(quiet).is_none(), "{quiet}");
        }
        for code in
            ["f(\"https://x\", ", "let a = \"\\\"\"\nl", "// one\nle", "/* a */ le", "a / b"]
        {
            assert!(at(code).is_some(), "{code}");
        }
    }

    #[test]
    fn a_struct_literal_is_told_from_a_block() {
        let get = |text: &str| literal(text, &at(text).unwrap());
        let of = |path: &[&str], given: &[&str]| {
            let own = |x: &[&str]| x.iter().map(|s| (*s).to_owned()).collect();
            Some(Literal { path: own(path), given: own(given) })
        };
        assert_eq!(get("let c = Color{ "), of(&["Color"], &[]));
        assert_eq!(get("let c = Color{ r: f(1, 2), g: 3, "), of(&["Color"], &["r", "g"]));
        assert_eq!(get("let c = a::Pair<List<i32>>{ "), of(&["a", "Pair"], &[]));
        for block in ["fn f() -> Color { ", "Color{ r: ", "f(Color{ r: 1 }, ", "if x { "] {
            assert_eq!(get(block), None, "{block}");
        }
    }

    #[test]
    fn a_case_knows_its_switch() {
        let get = |text: &str| case_arm(text, &at(text).unwrap());
        let text = "switch f(a) { case One(x) { g(No) } case Two, ";
        let arm = get(text).unwrap();
        assert_eq!(&text[arm.subject.0 as usize..arm.subject.1 as usize], "f(a)");
        assert_eq!(arm.given.join(" "), "One Two");
        assert!(get("switch self { case ").unwrap().given.is_empty());
        for other in ["switch a { case One { x", "switch a { case One(", "f(a, "] {
            assert_eq!(get(other), None, "{other}");
        }
    }
}
