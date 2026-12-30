//! Formatter tests.
//!
//! "Round-trips" is pinned down as four properties, checked over every clean corpus file —
//! the formatter corpus, the parser corpus, and every whole program in `tests/run`:
//!
//! 1. **Idempotence** — `fmt(fmt(x)) == fmt(x)`.
//! 2. **Structure preservation** — formatting never changes the tree.
//! 3. **Validity** — formatted output re-parses without new errors.
//! 4. **Comment preservation** — every comment is still there, in the same order.
//!
//! Together those say the formatter only ever changes layout.

use dz_span::{SourceFile, SourceMap};

struct Run {
    map: SourceMap,
    id: dz_span::FileId,
    formatted: String,
    dump: String,
    codes: Vec<&'static str>,
    comments: Vec<String>,
}

fn run(name: &str, source: &str) -> Run {
    let mut map = SourceMap::new();
    let id = map.add(name, source.to_owned());
    let text = map.get(id).text().to_owned();
    let lexed = dz_lex::lex(id, &text);
    let parsed = dz_parse::parse(id, &text, &lexed.tokens);
    let mut codes: Vec<&'static str> = lexed.diagnostics.iter().filter_map(|d| d.code).collect();
    codes.extend(parsed.diagnostics.iter().filter_map(|d| d.code));
    let comments =
        lexed.comments.iter().map(|c| text[c.span.range()].trim_end().to_owned()).collect();
    let file: &SourceFile = map.get(id);
    let formatted = dz_fmt::format(file, &parsed.ast, &lexed.comments);
    let dump = dz_ast::dump::dump(&text, &parsed.ast);
    Run { map, id, formatted, dump, codes, comments }
}

fn fmt(source: &str) -> String {
    run("t.dz", source).formatted
}

/// Formatting `source` changes nothing, and neither does formatting it again.
#[track_caller]
fn unchanged(source: &str) {
    let r = run("t.dz", source);
    assert!(r.codes.is_empty(), "the test source itself does not parse: {:?}", r.codes);
    let out = r.formatted;
    assert_eq!(out, source, "formatting changed already-formatted source");
    assert_eq!(fmt(&out), out, "not idempotent");
}

fn corpus_files() -> Vec<std::path::PathBuf> {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut out = Vec::new();
    for dir in ["tests/parse", "tests/fmt"] {
        let Ok(entries) = std::fs::read_dir(root.join(dir)) else { continue };
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_some_and(|x| x == "dz") {
                out.push(p);
            }
        }
    }
    // Whole programs: the code the formatter will actually meet. `!->` signatures and
    // comments inside `or` blocks were once mangled here while the small corpus stayed green.
    if let Ok(entries) = std::fs::read_dir(root.join("tests/run")) {
        for e in entries.flatten() {
            let main = e.path().join("src").join("main.dz");
            if main.is_file() {
                out.push(main);
            }
        }
    }
    out.sort();
    out
}

fn corpus_name(path: &std::path::Path) -> String {
    path.components()
        .rev()
        .take(3)
        .collect::<Vec<_>>()
        .iter()
        .rev()
        .map(|c| c.as_os_str().to_string_lossy())
        .collect::<Vec<_>>()
        .join("/")
}

#[test]
fn snapshot_corpus() {
    insta::glob!("../../../tests/fmt", "*.dz", |path| {
        let source = std::fs::read_to_string(path).expect("corpus file");
        insta::assert_snapshot!(fmt(&source));
    });
}

#[test]
fn formatting_is_idempotent() {
    for path in corpus_files() {
        let name = corpus_name(&path);
        let source = std::fs::read_to_string(&path).expect("corpus file");
        let first = run(&name, &source);
        if !first.codes.is_empty() {
            continue; // files that deliberately contain errors are not formatted
        }
        let second = fmt(&first.formatted);
        assert_eq!(
            first.formatted, second,
            "formatting {name} is not idempotent; second pass differs"
        );
    }
}

/// T-0711: a file whose lines all end in `\r\n`, as Git for Windows checks one out, formats
/// to what its `\n` copy does, with `\r\n` line endings, and so `dz fmt --check` passes it.
#[test]
fn a_crlf_file_keeps_its_line_endings() {
    for path in corpus_files() {
        let name = corpus_name(&path);
        let source = std::fs::read_to_string(&path).expect("corpus file").replace("\r\n", "\n");
        // A lone `\r` is a line break of its own, and a raw string's `\n` its value's.
        if source.contains('\r') || source.contains('`') {
            continue;
        }
        let lf = run(&name, &source);
        if !lf.codes.is_empty() {
            continue;
        }
        let crlf = fmt(&source.replace('\n', "\r\n"));
        assert_eq!(crlf, lf.formatted.replace('\n', "\r\n"), "{name} in CRLF");
        assert_eq!(fmt(&crlf), crlf, "{name} in CRLF is not idempotent");
    }
    unchanged("on start() {\r\n    let x = 1\r\n}\r\n");
}

/// A raw string keeps its line breaks as written (D-0159), whichever the file's are; a file
/// of mixed endings is written with `\n`, as it always was, its raw strings untouched.
#[test]
fn a_raw_string_keeps_its_line_breaks_in_any_file() {
    let crlf = "on start() {\r\n    let s = `one\r\ntwo`\r\n}\r\n";
    unchanged(crlf);
    let mixed = "on start() {\r\n    let s = `one\ntwo`\r\n}\r\n";
    assert_eq!(fmt(mixed), "on start() {\n    let s = `one\ntwo`\n}\n");
    assert_eq!(
        fmt("on start() {\n    let s = `one\r\ntwo`\n}\n"),
        "on start() {\n    let s = `one\r\ntwo`\n}\n"
    );
}

#[test]
fn formatting_preserves_the_tree() {
    for path in corpus_files() {
        let name = corpus_name(&path);
        let source = std::fs::read_to_string(&path).expect("corpus file");
        let before = run(&name, &source);
        if !before.codes.is_empty() {
            continue;
        }
        let after = run(&name, &before.formatted);
        assert!(
            after.codes.is_empty(),
            "formatted {name} no longer parses cleanly: {:?}",
            after.codes
        );
        assert_eq!(before.dump, after.dump, "formatting {name} changed the syntax tree");
        let _ = (&before.map, before.id);
    }
}

#[test]
fn formatting_keeps_every_comment_in_order() {
    for path in corpus_files() {
        let name = corpus_name(&path);
        let source = std::fs::read_to_string(&path).expect("corpus file");
        let before = run(&name, &source);
        if !before.codes.is_empty() {
            continue;
        }
        let after = run(&name, &before.formatted);
        // Block comments may be re-indented inside; compare them without leading space.
        let norm = |cs: &[String]| {
            cs.iter()
                .map(|c| c.lines().map(str::trim).collect::<Vec<_>>().join("\n"))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            norm(&before.comments),
            norm(&after.comments),
            "formatting {name} lost or reordered a comment"
        );
    }
}

#[test]
fn comments_survive_formatting() {
    let src = "\
// leading comment
fn f() {
    // inside
    let a = 1 // trailing
    /* block */
    let b = 2
}
";
    let out = fmt(src);
    for expected in ["// leading comment", "// inside", "// trailing", "/* block */"] {
        assert!(out.contains(expected), "lost {expected:?}:\n{out}");
    }
}

/// T-0082: a comment after a `{` went to the next line, inside the block, and one after a
/// `}` to a line of its own — away from what each annotates.
#[test]
fn a_comment_after_a_brace_stays_on_its_line() {
    unchanged(
        "\
struct S { // opens
    a: i32
} // closes

impl Clone for S { // opt-in
    fn clone(&mut self, other: &Self) {
        a = other.a
    }
}

fn empty() { // nothing yet
}

on start() { // entry
    while true { // forever
        break
    } // after the loop
    if a { // then
        foo()
    } else { // otherwise
        bar()
    }
    switch n { // on n
        case Odd { // odd
            return 1
        }
        default {
            return 2
        }
    }
    let x = halve(n) or { e -> // handle it
        0
    }
} // c, b and a are dropped
",
    );
}

/// The README's samples line their trailing comments up, across lines and across a `}`.
#[test]
fn trailing_comments_keep_the_column_they_were_written_at() {
    unchanged(
        "\
on start() {
    let a = Image(64, 64)
    let b = a.clone()                // a copy: runs `clone`
    let c = a                        // a move: `a` is reset to its defaults
}                                    // c, b and a are dropped, in that order
",
    );
    // One space is the least, whatever the column was.
    assert_eq!(fmt("fn f() {\n    let a = 1// x\n}\n"), "fn f() {\n    let a = 1 // x\n}\n");
}

#[test]
fn a_trailing_comment_moves_with_its_re_indented_line() {
    assert_eq!(
        fmt("fn f() {\n        let a = 1      // x\n}\n"),
        "fn f() {\n    let a = 1      // x\n}\n"
    );
}

/// Several on one line, with commas or without (spec §7.3): the comment at its end is the last
/// one's, and was the first one's (T-1571).
#[test]
fn a_comment_after_several_on_a_line_is_the_last_ones() {
    assert_eq!(
        fmt("struct P { x: i32, y: i32, // why\n    z: i32, }\n"),
        "struct P {\n    x: i32\n    y: i32                     // why\n    z: i32\n}\n"
    );
    assert_eq!(
        fmt("enum E { A, B = 2, // why\n    C }\n"),
        "enum E {\n    A\n    B = 2              // why\n    C\n}\n"
    );
    assert_eq!(
        fmt("union U { A { n: i32 }, B {} // why\n    C {} }\n"),
        "union U {\n    A { n: i32 }\n    B {}                         // why\n    C {}\n}\n"
    );
}

#[test]
fn an_aligned_run_of_comments_stays_aligned_when_one_line_grows() {
    // `a+1` becomes `a + 1`, which no longer leaves room at the column; the whole run moves.
    assert_eq!(
        fmt("fn f() {\n    let a = 1   // one\n    let bb = a+1// two\n}\n"),
        "fn f() {\n    let a = 1      // one\n    let bb = a + 1 // two\n}\n"
    );
}

#[test]
fn a_fallible_signature_keeps_its_bang() {
    // Spec §9.1: `!->` is part of the signature's meaning. Printing `->` made every
    // `or return` on the function an error.
    unchanged("fn halve(n: i32) !-> i32 {\n    return n / 2\n}\n");
    unchanged("struct S {\n    pub fn get(&self) !-> i32 {\n        return 1\n    }\n}\n");
}

#[test]
fn comments_stay_inside_the_blocks_they_were_written_in() {
    unchanged(
        "\
fn f(n: i32) !-> i32 {
    let handled = halve(n) or { e ->
        println!(\"{}\", e.message)
        // inside the `or` block
        0
    }
    if n > 0 {
        // inside the `if`
        println!(\"positive\")
    } else {
        // inside the `else`
        println!(\"not\")
    }
    switch n {
        case Odd {
            // inside a `case`
            return 1
        }
        default {
            return 2
        }
    }
    unsafe {
        // inside `unsafe`
        return handled
    }
}
",
    );
}

/// A comment on its own line above a `case` or `default` is that arm's. Before this held,
/// one went into the next arm with a body, or past an empty arm to after the `switch`,
/// keeping its order among the comments, so `formatting_keeps_every_comment_in_order`
/// passed (T-0138, met in the roguelike's `cast_spell`).
#[test]
fn a_comment_above_an_arm_stays_above_it() {
    unchanged(
        "fn f(n: i32) {\n    switch n {\n        // the first\n        case 0 {\n            g()\n        }\n        // before an empty arm\n        case 1 {}\n        // before one with a body\n        case 2 {\n            g()\n        }\n        // before the default\n        default {}\n        // after the last arm\n    }\n}\n",
    );
}

#[test]
fn a_block_holding_only_a_comment_keeps_it() {
    unchanged("fn f(n: i32) {\n    if n > 0 {\n        // nothing to do yet\n    }\n}\n");
}

#[test]
fn a_block_comment_in_a_nested_block_does_not_drift() {
    unchanged(
        "fn f(n: i32) {\n    if n > 0 {\n        /* two\n           lines */\n        println!(\"x\")\n    }\n}\n",
    );
}

#[test]
fn a_blank_line_after_a_header_comment_survives() {
    unchanged("// What this file is for.\n\nfn f() {}\n");
    unchanged("fn f() {\n    // First, the setup.\n\n    let a = 1\n}\n");
}

#[test]
fn no_blank_line_opens_a_block() {
    assert_eq!(fmt("fn f() {\n\n    let a = 1\n}\n"), "fn f() {\n    let a = 1\n}\n");
}

#[test]
fn doc_comments_stay_attached() {
    let out = fmt("/// docs\npub fn f() {}\n");
    assert!(out.starts_with("/// docs\npub fn f()"), "{out}");
}

/// A comment between a doc comment or an attribute and what it is of came out inside the body (T-1489).
#[test]
fn a_comment_after_a_doc_comment_stays_above_the_declaration() {
    unchanged(
        "/// Docs.\n// a note\npub struct A {\n    /// Docs.\n    // a note\n    pub a: i32\n}\n\n/// Docs.\n#[inline]\n// a note\n/* and another */\nfn f() {\n    let a = 1\n}\n",
    );
    unchanged("/// Docs.\n// a note\n#[inline] // why\nfn f() {\n    let a = 1\n}\n");
    unchanged("enum E {\n    /// Docs.\n    // a note\n    A\n    // of the next\n    /// Docs.\n    B\n}\n");
}

#[test]
fn blank_lines_between_declarations_collapse_to_one() {
    let out = fmt("fn a() {}\n\n\n\n\nfn b() {}\n");
    assert_eq!(out, "fn a() {}\n\nfn b() {}\n");
}

#[test]
fn parentheses_are_reinserted_where_precedence_needs_them() {
    assert_eq!(fmt("fn f() { let x = (1 + 2) * 3 }"), "fn f() {\n    let x = (1 + 2) * 3\n}\n");
    // ...and dropped where they are redundant.
    assert_eq!(fmt("fn f() { let x = 1 + (2 * 3) }"), "fn f() {\n    let x = 1 + 2 * 3\n}\n");
}

/// Invariant 10: the output re-parses as the same tree. A `<` after a cast's type is generic
/// arguments when they close (spec §11.1), so a cast that ends a left operand of `<` keeps its
/// parentheses, alone or at the end of an operator's right operand, and the formatter puts
/// them in where they were left out; the operators after a type that read unambiguously lose
/// them as before (T-0138's roguelike, 2026-11-29; T-0518).
#[test]
fn a_cast_before_less_than_keeps_its_parentheses() {
    assert_eq!(
        fmt("fn f(n: usize, m: i32) -> bool {\n    return n as i32 < m\n}\n"),
        "fn f(n: usize, m: i32) -> bool {\n    return (n as i32) < m\n}\n"
    );
    unchanged("fn f(n: usize, m: i32) -> bool {\n    return (n as i32) < m\n}\n");
    unchanged("fn f(n: usize, m: i32) -> bool {\n    return (1 + n as i32) < m\n}\n");
    unchanged("fn f(n: usize, m: i32) -> bool {\n    return m < n as i32\n}\n");
    assert_eq!(
        fmt("fn f(n: usize, m: i32) -> bool {\n    return (n as i32) <= m\n}\n"),
        "fn f(n: usize, m: i32) -> bool {\n    return n as i32 <= m\n}\n"
    );
    assert_eq!(
        fmt("fn f(n: usize) -> i64 {\n    return (n as i64) << 2\n}\n"),
        "fn f(n: usize) -> i64 {\n    return n as i64 << 2\n}\n"
    );
}

#[test]
fn consecutive_fields_get_their_types_aligned() {
    let out = fmt("struct S {\nab: i32\nlonger_name: f32\nc: u8\n}\n");
    assert_eq!(
        out,
        "struct S {\n    ab:          i32\n    longer_name: f32\n    c:           u8\n}\n"
    );
}

#[test]
fn field_alignment_counts_the_visibility() {
    // T-0081: the width was the name's alone, so `pub` pushed its own fields' types right.
    unchanged(
        "struct S {\n    pub width:    u32\n    pub height:   u32\n    m_pixels:     u8\n    own m_buffer: u8\n}\n",
    );
}

#[test]
fn long_parameter_lists_break_one_per_line() {
    let src = "fn f(alpha: SomeVeryLongTypeName, beta: AnotherRatherLongTypeName, gamma: AndAThirdLongTypeName, delta: PlusOneMore) {}\n";
    let out = fmt(src);
    assert!(out.contains("fn f(\n"), "expected a broken parameter list:\n{out}");
    // and it must still be idempotent
    assert_eq!(fmt(&out), out);
}

#[test]
fn source_with_errors_is_reported_not_reformatted() {
    // The driver refuses to format broken files; this pins the signal it relies on.
    let r = run("t.dz", "fn broken( {\n}\n");
    assert!(!r.codes.is_empty());
}

/// A macro's body and an invocation are reproduced as written, comments and all — and a
/// comment inside one is printed there once, not again after it (spec §12).
#[test]
fn a_comment_inside_a_macro_or_an_invocation_is_kept_once() {
    unchanged(
        "macro twice -> expr {\n    // doubles\n    pattern { ( $e: expr ) }\n    expand { $e * 2 }\n}\n\n\
         #machine Door() {\n    // closed first\n    state Closed {}\n}\n\n\
         on start() {\n    trace!(\"here\") // why\n    let x = twice!(\n        // four\n        4\n    )\n}\n",
    );
}

/// T-0092: an array literal holding a comment keeps one element to a line, and each
/// comment beside the element it was written after or above the one it precedes; one with
/// none is still joined.
#[test]
fn an_array_literal_keeps_its_comments_beside_its_elements() {
    unchanged(
        "const CHORDS: [4][4]i32 = [\n    [0, 3, 7, 12],  // A minor\n    [-4, 0, 3, 8],  // F major\n    // the turnaround\n    [3, 7, 10, 15], // C major\n    [-2, 2, 5, 10], // G major\n]\n",
    );
    assert_eq!(
        fmt("const T: [2]i32 = [\n    1, // one\n    2]\n"),
        "const T: [2]i32 = [\n    1, // one\n    2,\n]\n"
    );
    assert_eq!(
        fmt("const T: [3]i32 = [\n    1,\n    2,\n    3,\n]\n"),
        "const T: [3]i32 = [1, 2, 3]\n"
    );
    // And a map's entries (spec §14.2).
    unchanged(
        "const M: HashMap<i32, i32> = [\n    1: 10, // one\n    // the second\n    2: 20,\n]\n",
    );
    assert_eq!(
        fmt("fn f() { let m = HashMap([ \"a\" :1,\n \"b\" : 1+2 ,]) }\n"),
        "fn f() {\n    let m = HashMap([\"a\": 1, \"b\": 1 + 2])\n}\n"
    );
}

/// Formatting in a project's own `[fmt]` (D-0133).
fn fmt_style(source: &str, style: dz_fmt::Style) -> String {
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    let text = map.get(id).text().to_owned();
    let lexed = dz_lex::lex(id, &text);
    let parsed = dz_parse::parse(id, &text, &lexed.tokens);
    dz_fmt::format_with(map.get(id), &parsed.ast, &lexed.comments, style)
}

/// D-0133: an arm whose body is one value stays on its `case` line when it fits; a call, a
/// `return`, a comment inside, or a line too long keeps the block's lines.
#[test]
fn a_short_arm_of_one_value_stays_on_its_case_line() {
    unchanged(
        "fn f(n: i32) -> char {\n    return switch n {\n        case 0 { 'a' }\n        case 1 { Kind::Rat }\n        case 2 { Point{ x: 1, y: n + 1 } }\n        case 3 { .Big }\n        default { 'z' }\n    }\n}\n",
    );
    // Written on three lines, a value comes up onto one.
    assert_eq!(
        fmt("fn f(n: i32) -> i32 {\n    return switch n {\n        case 0 {\n            10\n        }\n        default {\n            n as i32\n        }\n    }\n}\n"),
        "fn f(n: i32) -> i32 {\n    return switch n {\n        case 0 { 10 }\n        default { n as i32 }\n    }\n}\n"
    );
    // A call or a `return` has an effect, and keeps its own line; so does a commented body.
    unchanged(
        "fn f(n: i32) {\n    switch n {\n        case 0 {\n            println!(\"zero\")\n        }\n        case 1 {\n            return\n        }\n        case 2 {\n            // why\n            3\n        }\n        default {}\n    }\n}\n",
    );
    // Too long for the line: the block's lines.
    let long = format!(
        "fn f(n: i32) -> &str {{\n    return switch n {{\n        case 0 {{\n            \"{}\"\n        }}\n        default {{ \"b\" }}\n    }}\n}}\n",
        "a".repeat(90)
    );
    unchanged(&long);
}

/// D-0133: `[fmt]`'s `compact_arms = false` keeps every arm on its lines, and `max_width`
/// moves where lists break.
#[test]
fn a_project_says_its_width_and_whether_arms_are_compact() {
    let src = "fn f(n: i32) -> i32 {\n    return switch n {\n        case 0 { 1 }\n        default { 2 }\n    }\n}\n";
    let spread = dz_fmt::Style { compact_arms: false, ..dz_fmt::Style::default() };
    assert_eq!(
        fmt_style(src, spread),
        "fn f(n: i32) -> i32 {\n    return switch n {\n        case 0 {\n            1\n        }\n        default {\n            2\n        }\n    }\n}\n"
    );
    let narrow = dz_fmt::Style { max_width: 20, ..dz_fmt::Style::default() };
    assert_eq!(
        fmt_style("const T: [4]i32 = [1000, 2000, 3000, 4000]\n", narrow),
        "const T: [4]i32 = [\n    1000,\n    2000,\n    3000,\n    4000,\n]\n"
    );
}

/// T-0308 row 8: an array past the width breaks one element to a line, as a struct literal
/// does, and comes back onto one line when it fits.
#[test]
fn a_long_array_breaks_one_element_to_a_line() {
    let points: Vec<String> = (0..8).map(|i| format!("Point{{ x: {i}, y: -{i} }}")).collect();
    let src = format!("const N: [8]Point = [{}]\n", points.join(", "));
    let out = fmt(&src);
    assert!(out.lines().all(|l| l.chars().count() <= 100), "{out}");
    assert_eq!(out.lines().count(), 10, "{out}");
    assert_eq!(fmt(&out), out, "not idempotent");
    unchanged("const T: [3]i32 = [1, 2, 3]\n");
}

/// T-0333: an element laid over several lines, a `format!` with an `if` in it, no longer
/// keeps an array inline whatever its width: the line the array starts on is what is
/// measured. A short one stays as it was.
#[test]
fn an_array_with_an_element_over_several_lines_breaks_past_the_width() {
    let src = "fn f(a: bool) {\n    let lines = [String(\"the first line of four, and long\"), String(\"the second, as long as the first\"), format!(\"{}\", if a { \"yes\" } else { \"no\" })]\n}\n";
    let out = fmt(src);
    assert!(out.lines().all(|l| l.chars().count() <= 100), "{out}");
    assert!(out.contains("    let lines = [\n"), "{out}");
    assert_eq!(fmt(&out), out, "not idempotent");
    unchanged(
        "fn f(a: bool) {\n    let x = [1, if a {\n        2\n    } else {\n        3\n    }]\n}\n",
    );
}

/// T-0826: a comment after a closure's line is not the closure's, one beside a macro's
/// invocation is kept, a block comment in an array does not move right at each run, and one
/// after `defer` or a whole `switch` stays by it.
#[test]
fn comments_beside_an_expression_keep_their_place() {
    let source = "on start() {
    xs.sort_by(fn(a, b) { return a.hp < b.hp }) // weakest first
    let q = area(1, // the width
        bigger!(2, 3))
    let t = [
        1,
        /* one
             two
           three */
        2,
    ]
    defer // why
        g()
    switch x { case 1 { g() } } // after all
}
";
    let want = "on start() {
    xs.sort_by(fn(a, b) { return a.hp < b.hp }) // weakest first
    let q = area(1, bigger!(2, 3)) // the width
    let t = [
        1,
        /* one
             two
           three */
        2,
    ]
    // why
    defer g()
    switch x {
        case 1 {
            g()
        }
    } // after all
}
";
    let out = fmt(source);
    let squeezed: String = out.lines().map(squeeze_before_comment).collect();
    assert_eq!(squeezed, want, "{out}");
    assert_eq!(fmt(&out), out);
}

/// A line with one space before its trailing comment, which keeps the column it was written at.
fn squeeze_before_comment(line: &str) -> String {
    match line.split_once("//") {
        Some((code, comment)) if !code.trim().is_empty() => {
            format!("{} //{comment}\n", code.trim_end())
        }
        _ => format!("{line}\n"),
    }
}

/// T-0826: what the formatter would damage is not written.
#[test]
fn a_formatted_file_that_would_lose_something_is_refused() {
    let checked = |source: &str, drop_comment: bool| {
        let mut map = SourceMap::new();
        let id = map.add("t.dz", source.to_owned());
        let lexed = dz_lex::lex(id, source);
        let parsed = dz_parse::parse(id, source, &lexed.tokens);
        // What a faulty formatter would do: it is not told of a comment.
        let told = if drop_comment { &lexed.comments[1..] } else { &lexed.comments[..] };
        assert!(parsed.diagnostics.is_empty());
        let style = dz_fmt::Style::default();
        dz_fmt::format_checked_against(map.get(id), &parsed.ast, told, &lexed.comments, style)
    };
    let source = "// first\non start() {\n  let x = 1 // second\n}\n";
    assert!(checked(source, false).is_ok());
    assert_eq!(checked(source, true), Err("the result loses a comment"));
}

/// T-0826: a comment may be written after any token, and the formatter must keep it, the tree
/// and its own answer. Each file of its corpus is formatted once for each token and each kind of
/// comment put after it.
#[test]
fn a_comment_after_every_token_is_kept_and_changes_nothing() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/fmt");
    let mut wrong: Vec<String> = Vec::new();
    let mut tried = 0;
    let mut files: Vec<_> = std::fs::read_dir(dir).unwrap().flatten().map(|e| e.path()).collect();
    files.sort();
    std::thread::scope(|scope| {
        let runs: Vec<_> = files
            .iter()
            .filter(|p| p.extension().is_some_and(|x| x == "dz"))
            .map(|path| scope.spawn(|| commented(path)))
            .collect();
        for r in runs {
            let (n, mut bad) = r.join().unwrap();
            tried += n;
            wrong.append(&mut bad);
        }
    });
    assert!(tried > 1000, "{tried} places are too few");
    let shown: Vec<&String> = wrong.iter().take(12).collect();
    assert!(wrong.is_empty(), "{} of {tried} went wrong:\n{shown:#?}", wrong.len());
}

/// How many places of `path` a comment was put in, and what went wrong at each.
fn commented(path: &std::path::Path) -> (usize, Vec<String>) {
    let name = corpus_name(path);
    let source = std::fs::read_to_string(path).unwrap().replace("\r\n", "\n");
    let mut map = SourceMap::new();
    let id = map.add(&name, source.clone());
    let tokens = dz_lex::lex(id, &source).tokens;
    let (mut tried, mut wrong) = (0, Vec::new());
    for t in &tokens {
        for comment in [" // added\n", " /* added */", "\n/* added\n     over\n   lines */\n"] {
            let mut text = source.clone();
            text.insert_str(t.span.end as usize, comment);
            let before = run(&name, &text);
            // A line break ends a statement, so some of them are no program any more.
            if !before.codes.is_empty() {
                continue;
            }
            tried += 1;
            let after = run(&name, &before.formatted);
            let squeeze = |cs: &[String]| {
                let mut cs: Vec<String> =
                    cs.iter().map(|c| c.split_whitespace().collect::<Vec<_>>().join(" ")).collect();
                cs.sort();
                cs
            };
            let what = if !after.codes.is_empty() {
                format!("does not parse ({:?})", after.codes)
            } else if after.dump != before.dump {
                "changes the tree".to_owned()
            } else if squeeze(&after.comments) != squeeze(&before.comments) {
                "loses a comment".to_owned()
            } else if after.formatted != before.formatted {
                "is not the same formatted twice".to_owned()
            } else {
                continue;
            };
            let line = source[..t.span.end as usize].lines().count();
            let of = source.lines().nth(line - 1).unwrap_or("").trim();
            wrong.push(format!(
                "{what}: {:?} after `{}` in {name}:{line} `{of}`",
                comment.trim(),
                &source[t.span.range()]
            ));
        }
    }
    (tried, wrong)
}
