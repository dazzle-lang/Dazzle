//! The Dazzle lexer (spec §2).

mod lexer;
mod token;

pub use lexer::{lex, Comment, CommentKind, LexResult};
pub use token::{keyword, Token, TokenKind, RESERVED};

use dz_span::SourceFile;

/// Render a token stream as text, for snapshot tests and `dz lex`.
///
/// The format is line:column, token kind, and — for anything whose spelling is not implied
/// by its kind — the source text.
/// A raw string token's text without its delimiters: `` `abc` `` and `` #`a`b`# `` both give
/// what is between the backticks (spec §2.5). The opening's length, hashes and backtick, is
/// `raw_string_body_offset`. Text that is not a closed raw string comes back without
/// whatever delimiters it has, as an unterminated one does.
pub fn raw_string_body(text: &str) -> &str {
    let open = raw_string_body_offset(text);
    let hashes = open.saturating_sub(1);
    let inner = &text[open.min(text.len())..];
    let close = format!("`{}", "#".repeat(hashes));
    inner.strip_suffix(close.as_str()).unwrap_or(inner)
}

/// How many bytes open a raw string: its `#`s and its backtick.
pub fn raw_string_body_offset(text: &str) -> usize {
    let hashes = text.bytes().take_while(|b| *b == b'#').count();
    match text.as_bytes().get(hashes) {
        Some(b'`') => hashes + 1,
        _ => hashes,
    }
}

pub fn dump_tokens(file: &SourceFile, tokens: &[Token]) -> String {
    use std::fmt::Write;

    let mut out = String::new();
    for tok in tokens {
        let loc = file.location(tok.span.start as usize);
        let _ = write!(out, "{:>4}:{:<3} {}", loc.line, loc.column, tok.kind.name());

        let show_text = matches!(
            tok.kind,
            TokenKind::Ident
                | TokenKind::Int
                | TokenKind::Float
                | TokenKind::Str
                | TokenKind::RawStr
                | TokenKind::Char
                | TokenKind::DocComment
                | TokenKind::Error
        );
        if show_text {
            let text = tok.text(file.text());
            let _ = write!(out, " {}", escape_for_dump(text));
        }
        out.push('\n');
    }
    out
}

fn escape_for_dump(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('`');
    for c in text.chars() {
        match c {
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c => out.push(c),
        }
    }
    out.push('`');
    out
}
