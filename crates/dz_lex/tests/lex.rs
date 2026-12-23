//! Snapshot tests over the corpus in `tests/lex/` at the repository root (spec §17.5).
//!
//! Each `.dz` file produces one snapshot holding the token stream and the rendered
//! diagnostics. Review changes with `cargo insta review`.

use dz_span::SourceMap;

/// Lex one source file and render tokens plus diagnostics as reviewable text.
fn lex_report(name: &str, source: &str) -> String {
    let mut map = SourceMap::new();
    let id = map.add(name, source.to_owned());
    let file = map.get(id);

    let result = dz_lex::lex(id, file.text());
    let mut diags = result.diagnostics;
    diags.sort_by_position();

    let mut out = String::new();
    out.push_str("=== TOKENS ===\n");
    out.push_str(&dz_lex::dump_tokens(file, &result.tokens));
    out.push_str("\n=== DIAGNOSTICS ===\n");
    if diags.is_empty() {
        out.push_str("(none)\n");
    } else {
        out.push_str(&dz_diag::render_to_string(&map, &diags));
    }
    out
}

#[test]
fn corpus() {
    insta::glob!("../../../tests/lex", "*.dz", |path| {
        let bytes = std::fs::read(path).expect("failed to read corpus file");
        let name = format!("tests/lex/{}", path.file_name().unwrap().to_string_lossy());

        let mut map = SourceMap::new();
        let source = match map.add_bytes(&name, &bytes) {
            Ok(id) => map.get(id).text().to_owned(),
            Err(e) => {
                insta::assert_snapshot!(format!("=== ENCODING REJECTED ===\n{e}\n"));
                return;
            }
        };
        insta::assert_snapshot!(lex_report(&name, &source));
    });
}

// --- targeted unit tests -------------------------------------------------
//
// The corpus covers breadth. These pin down individual §2 rules so a regression names the
// rule it broke instead of showing a large snapshot diff.

use dz_lex::TokenKind;

fn kinds(source: &str) -> Vec<TokenKind> {
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    dz_lex::lex(id, map.get(id).text()).tokens.iter().map(|t| t.kind).collect()
}

fn error_codes(source: &str) -> Vec<&'static str> {
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    dz_lex::lex(id, map.get(id).text()).diagnostics.iter().filter_map(|d| d.code).collect()
}

/// T-0759: `\x80` and up are refused, as Rust refuses them, in a string and a character
/// alike; a run of them is one error, whose help decodes it. `\x00` to `\x7F` are allowed.
#[test]
fn a_hex_escape_above_7f_is_refused_once_per_run() {
    use dz_diag::codes::UNKNOWN_ESCAPE;
    assert!(error_codes(r#""\x1B[0m \x7F""#).is_empty());
    assert_eq!(error_codes(r#""\xEE\x83\x97 icon""#), vec![UNKNOWN_ESCAPE]);
    assert_eq!(error_codes(r#"'\xEE'"#), vec![UNKNOWN_ESCAPE]);
    assert_eq!(error_codes(r#""\xE9 and \xFF\xFE""#), vec![UNKNOWN_ESCAPE, UNKNOWN_ESCAPE]);
    let mut map = SourceMap::new();
    let file = map.add("icon.dz", r#""\xEE\x83\x97""#.to_owned());
    let out = dz_lex::lex(file, map.get(file).text());
    let d = out.diagnostics.iter().next().unwrap();
    let help = d.notes.join(
        "
",
    );
    assert!(help.contains("U+E0D7") && help.contains(r"\u{e0d7}"), "{help}");
    assert_eq!(d.labels[0].span, dz_span::Span::new(1, 13), "the run, from its backslash");
    // The string is still one token, so the stream stays complete.
    assert_eq!(kinds(r#""\xEE\x83\x97""#), vec![TokenKind::Str, TokenKind::Eof]);
}

#[test]
fn caret_is_a_pointer_and_xor_is_doubled() {
    use TokenKind::*;
    assert_eq!(kinds("^ ^^"), vec![Caret, CaretCaret, Eof]);
}

#[test]
fn range_wins_over_float_when_no_digit_follows_the_dot() {
    use TokenKind::*;
    assert_eq!(kinds("0..10"), vec![Int, DotDot, Int, Eof]);
    assert_eq!(kinds("0..=10"), vec![Int, DotDotEq, Int, Eof]);
    // `4.hello` is a field access, not a malformed float.
    assert_eq!(kinds("4.hello"), vec![Int, Dot, Ident, Eof]);
    assert!(error_codes("0..10").is_empty());
}

#[test]
fn multiple_dots_are_one_error_over_the_whole_literal() {
    assert_eq!(error_codes("1.2.3.466"), vec![dz_diag::codes::INVALID_NUMBER]);
    assert_eq!(kinds("1.2.3.466"), vec![TokenKind::Float, TokenKind::Eof]);
}

#[test]
fn hex_digits_are_not_mistaken_for_suffixes() {
    // `f` is a hex digit here, not an f32 suffix.
    assert!(error_codes("0xff").is_empty());
    assert!(error_codes("0xFFu32").is_empty());
    assert_eq!(error_codes("0b102"), vec![dz_diag::codes::INVALID_DIGIT]);
}

#[test]
fn newlines_terminate_but_operators_suppress() {
    use TokenKind::*;
    // A newline after `=` does not terminate the statement.
    assert_eq!(kinds("let a =\n1"), vec![Let, Ident, Eq, Int, Eof]);
    // A newline between two statements does.
    assert_eq!(kinds("a\nb"), vec![Ident, Terminator, Ident, Eof]);
    // Consecutive terminators collapse, and a leading one is dropped.
    assert_eq!(kinds("\n\n;;a"), vec![Ident, Eof]);
    // A terminator immediately before a closing bracket is not one.
    assert_eq!(kinds("f(a,\nb\n)"), vec![Ident, LParen, Ident, Comma, Ident, RParen, Eof]);
}

/// A line that plainly goes on is one thing, a `;` somebody wrote another: `let x: i32?; next()`
/// is two statements, and so are they after `>>` and `..` (T-0962).
#[test]
fn a_written_semicolon_ends_a_statement_where_a_line_break_would_not() {
    use TokenKind::*;
    assert_eq!(kinds("i32?; b"), vec![Ident, Question, Terminator, Ident, Eof]);
    assert_eq!(kinds("i32?\nb"), vec![Ident, Question, Ident, Eof]);
    assert_eq!(kinds("B<i32>>; b"), vec![Ident, Lt, Ident, Shr, Terminator, Ident, Eof]);
    assert_eq!(kinds("3..; b"), vec![Int, DotDot, Terminator, Ident, Eof]);
    // Nothing to end after an opening bracket, or before a closing one.
    assert_eq!(kinds("{; b"), vec![LBrace, Ident, Eof]);
    assert_eq!(kinds("(i32?;)"), vec![LParen, Ident, Question, RParen, Eof]);
}

#[test]
fn block_comments_nest() {
    assert!(error_codes("/* a /* b */ c */").is_empty());
    assert_eq!(error_codes("/* a /* b */"), vec![dz_diag::codes::UNTERMINATED_BLOCK_COMMENT]);
}

#[test]
fn doc_comments_are_kept_but_plain_comments_are_not() {
    use TokenKind::*;
    assert_eq!(kinds("/// doc\na"), vec![DocComment, Terminator, Ident, Eof]);
    assert_eq!(kinds("// plain\na"), vec![Ident, Eof]);
    assert_eq!(kinds("//// plain\na"), vec![Ident, Eof]);
}

#[test]
fn unterminated_string_recovers_at_the_line_break() {
    use TokenKind::*;
    // The rest of the file must still lex — this was a bug in an early design sketch.
    assert_eq!(kinds("\"oops\nlet a = 1"), vec![Str, Terminator, Let, Ident, Eq, Int, Eof]);
    assert_eq!(error_codes("\"oops\nlet a = 1"), vec![dz_diag::codes::UNTERMINATED_STRING]);
}

#[test]
fn spans_index_the_original_bytes_under_crlf() {
    let source = "let a = 1\r\nlet b = 2\r\n";
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    let file = map.get(id);
    let tokens = dz_lex::lex(id, file.text()).tokens;

    // The second `let` must report line 2, column 1, and its span must slice to "let".
    let second_let = tokens.iter().filter(|t| t.kind == TokenKind::Let).nth(1).unwrap();
    let loc = file.location(second_let.span.start as usize);
    assert_eq!((loc.line, loc.column), (2, 1));
    assert_eq!(second_let.text(file.text()), "let");
}

#[test]
fn keywords_are_distinguished_from_identifiers() {
    use TokenKind::*;
    assert_eq!(kinds("let letx"), vec![Let, Ident, Eof]);
    assert_eq!(kinds("self Self"), vec![SelfValue, SelfType, Eof]);
    // Reserved words still lex as identifiers for now (spec §2.7); `unsafe` stopped
    // being one when it became a keyword (spec §5.2).
    assert_eq!(kinds("async"), vec![Ident, Eof]);
    assert_eq!(kinds("unsafe"), vec![Unsafe, Eof]);
}

/// `kills` is a keyword and `@` its own token, so `self@items` is three tokens (spec §2.7,
/// §6.7).
#[test]
fn a_kills_clause_lexes_as_keyword_and_tie_path() {
    use TokenKind::*;
    assert_eq!(kinds("kills self@items"), vec![Kills, SelfValue, At, Ident, Eof]);
    assert_eq!(kinds("killsx"), vec![Ident, Eof]);
}

#[test]
fn every_input_ends_with_exactly_one_eof() {
    for src in ["", "\n", "a", "\"unterminated", "/* unterminated", "0x"] {
        let k = kinds(src);
        assert_eq!(k.last(), Some(&TokenKind::Eof), "input {src:?}");
        assert_eq!(k.iter().filter(|k| **k == TokenKind::Eof).count(), 1, "input {src:?}");
    }
}

/// Spec §2.5, D-0159: a raw string between hashes holds a backtick, and ends only at a
/// backtick followed by as many `#` as opened it. `#[` and `#name` are untouched.
#[test]
fn a_raw_string_between_hashes_holds_a_backtick() {
    use TokenKind::*;
    assert_eq!(kinds("#`a `b` c`#"), vec![RawStr, Eof]);
    assert_eq!(kinds("##`a `# b`##"), vec![RawStr, Eof]);
    assert_eq!(kinds("#``#"), vec![RawStr, Eof]);
    assert_eq!(kinds("#[inline]")[0], Hash);
    assert_eq!(kinds("#name")[0], Hash);
    assert_eq!(error_codes("#`never closed`"), vec![dz_diag::codes::UNTERMINATED_RAW_STRING]);
    assert_eq!(dz_lex::raw_string_body("##`a `# b`##"), "a `# b");
    assert_eq!(dz_lex::raw_string_body("`plain`"), "plain");
    assert_eq!(dz_lex::raw_string_body("#``#"), "");
}

/// §2.4: an identifier not in NFC form is a warning, and its fix writes the NFC form; one in
/// NFC, or ASCII, is nothing. The two `café`s stay two names (T-0631).
#[test]
fn an_identifier_not_in_nfc_form_is_a_warning_with_its_nfc_as_the_fix() {
    let nfd = "let cafe\u{301} = 1";
    assert_eq!(error_codes(nfd), vec!["DZ0113"]);
    let mut map = SourceMap::new();
    let id = map.add("t.dz", nfd.to_owned());
    let lexed = dz_lex::lex(id, map.get(id).text());
    let d = lexed.diagnostics.iter().next().unwrap();
    assert_eq!(d.severity, dz_diag::Severity::Warning);
    let fix = d.fix.as_ref().expect("a fix");
    assert!(fix.certain);
    assert_eq!(fix.edits[0].text, "caf\u{e9}");
    assert_eq!((fix.edits[0].span.start, fix.edits[0].span.end), (4, 10));
    // One warning a name, its fix writing every use.
    let twice = "let cafe\u{301} = 1\nlet b = cafe\u{301}";
    assert_eq!(error_codes(twice), vec!["DZ0113"]);
    let id = map.add("u.dz", twice.to_owned());
    let lexed = dz_lex::lex(id, map.get(id).text());
    let fix = lexed.diagnostics.iter().next().unwrap().fix.clone().unwrap();
    assert_eq!(fix.edits.len(), 2);
    assert!(error_codes("let caf\u{e9} = 1").is_empty());
    assert!(error_codes("let cafe = 1").is_empty());
}
