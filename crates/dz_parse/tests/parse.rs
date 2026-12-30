//! Parser snapshot corpus and targeted grammar tests (spec §17.5).

use dz_span::SourceMap;

fn parse_report(name: &str, source: &str) -> String {
    let mut map = SourceMap::new();
    let id = map.add(name, source.to_owned());
    let file = map.get(id);

    let lexed = dz_lex::lex(id, file.text());
    let parsed = dz_parse::parse(id, file.text(), &lexed.tokens);

    let mut diags = lexed.diagnostics;
    diags.extend(parsed.diagnostics);
    diags.sort_by_position();

    let mut out = String::new();
    out.push_str("=== AST ===\n");
    out.push_str(&dz_ast::dump::dump(file.text(), &parsed.ast));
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
    insta::glob!("../../../tests/parse", "*.dz", |path| {
        let source = std::fs::read_to_string(path).expect("failed to read corpus file");
        let name = format!("tests/parse/{}", path.file_name().unwrap().to_string_lossy());
        insta::assert_snapshot!(parse_report(&name, &source));
    });
}

// --- helpers -------------------------------------------------------------

struct Parsed {
    dump: String,
    codes: Vec<&'static str>,
}

fn parse_str(source: &str) -> Parsed {
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    let text = map.get(id).text().to_owned();
    let lexed = dz_lex::lex(id, &text);
    let parsed = dz_parse::parse(id, &text, &lexed.tokens);
    Parsed {
        dump: dz_ast::dump::dump(&text, &parsed.ast),
        codes: parsed.diagnostics.iter().filter_map(|d| d.code).collect(),
    }
}

/// The dump of the first expression in `fn f() { let x = <expr> }`, flattened to one line.
fn expr_shape(source: &str) -> String {
    let p = parse_str(&format!("fn f() {{ let x = {source} }}"));
    assert!(p.codes.is_empty(), "unexpected errors in {source:?}: {:?}", p.codes);
    p.dump
        .lines()
        .skip_while(|l| !l.trim_start().starts_with("let x"))
        .skip(1)
        .map(|l| l.trim())
        .collect::<Vec<_>>()
        .join(" ")
}

/// A map's entry, `key: value`, is an element of an array literal and nothing else (spec §14.2).
#[test]
fn an_array_literal_holds_a_map_s_entries() {
    let right = parse_str("fn f() { let m = HashMap([1 + 1: \"a\", k: g(2), (1, 2): [3: 4],]) }");
    assert!(right.codes.is_empty(), "{:?}", right.codes);
    assert_eq!(right.dump.matches("pair").count(), 4, "{}", right.dump);
    for wrong in ["fn f() { let m = [1:] }", "fn f() { let m = [1: 2: 3] }", "fn f() { g(1: 2) }"] {
        assert!(!parse_str(wrong).codes.is_empty(), "{wrong}");
    }
}

/// A field may end with a `,`, as an enum's variant may (spec §7.3, T-1571): the tree is the one
/// without them, and one after a function type's clause is the field's, not the clause's.
#[test]
fn a_field_may_end_with_a_comma() {
    let with = parse_str(
        "struct P { x: i32, pub y: i32 = 3, own z: ^u8, on: fn(a: &mut A) kills a, w: i32, }",
    );
    let without = parse_str(
        "struct P {\n x: i32\n pub y: i32 = 3\n own z: ^u8\n on: fn(a: &mut A) kills a\n w: i32\n}",
    );
    assert!(with.codes.is_empty() && without.codes.is_empty(), "{:?}", with.codes);
    assert_eq!(with.dump, without.dump);
    // In an `#if`, and after a constant and an associated type.
    let more = [
        "struct P { #if A { x: i32, y: i32, } #else { z: i32, } w: i32, }",
        "struct P { x: i32, pub const N: i32 = 3, y: i32 }",
        "trait T { type Item, fn f(&self) }",
        "enum E { A, B = 2, }",
        "union U { A { x: i32, y: i32, }, B {}, fn f(&self) {} }",
    ];
    for right in more {
        assert!(parse_str(right).codes.is_empty(), "{right}");
    }
    // One, after what has no body alone.
    for wrong in
        ["struct P { x: i32,, y: i32 }", "struct P { , x: i32 }", "struct P { fn f() {}, }"]
    {
        assert_eq!(parse_str(wrong).codes, ["DZ0202"], "{wrong}");
    }
    // Several paths of a clause still want their parentheses (T-1373).
    let clause = parse_str("struct P { on: fn(a: &mut A, b: &mut B) kills a, b }");
    assert_eq!(clause.codes, ["DZ0201"]);
}

// --- every error is said -------------------------------------------------

/// Invariant 1: an error node in the tree comes with a diagnostic, or the program would run
/// without what was dropped (T-0814). Held over every source file of the tests, and over the
/// parser's own corpus with each of its tokens taken out in turn.
#[test]
fn an_error_node_always_comes_with_a_diagnostic() {
    fn sources(dir: &std::path::Path, out: &mut Vec<std::path::PathBuf>) {
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = e.path();
            if path.is_dir() && !path.ends_with("build") {
                sources(&path, out);
            } else if path.extension().is_some_and(|x| x == "dz") {
                out.push(path);
            }
        }
    }
    let silent = |source: &str| {
        let mut map = SourceMap::new();
        let id = map.add("t.dz", source.to_owned());
        let lexed = dz_lex::lex(id, source);
        let parsed = dz_parse::parse(id, source, &lexed.tokens);
        lexed.diagnostics.is_empty()
            && parsed.diagnostics.is_empty()
            && dz_ast::dump::dump(source, &parsed.ast)
                .lines()
                // What a string holds is printed too.
                .any(|l| l.split('"').next().is_some_and(|l| l.contains("<error")))
    };
    let tests = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests");
    let mut files = Vec::new();
    sources(&tests, &mut files);
    assert!(files.len() > 100, "the corpora were not found");
    for path in &files {
        let source = std::fs::read_to_string(path).unwrap();
        assert!(!silent(&source), "{} has an error nobody reports", path.display());
        if path.parent().is_some_and(|d| d.ends_with("tests/parse")) {
            let mut map = SourceMap::new();
            let id = map.add("t.dz", source.clone());
            for t in dz_lex::lex(id, &source).tokens {
                let (a, b) = (t.span.start as usize, t.span.end as usize);
                let without = format!("{}{}", &source[..a], &source[b..]);
                assert!(
                    !silent(&without),
                    "{} without its {a}..{b}: {:?}",
                    path.display(),
                    &source[a..b]
                );
            }
        }
    }
}

#[test]
fn a_statement_that_starts_as_a_declaration_and_is_none_is_reported() {
    for line in ["mut x = 5", "import 5 + 7 garbage", "extern x", "import std::List"] {
        let p = parse_str(&format!("fn f() {{\n    let mut x = 1\n    {line}\n    g(x)\n}}\n"));
        assert_eq!(p.codes, vec!["DZ0201"], "{line}");
        assert!(p.dump.contains("call"), "the next statement is lost:\n{}", p.dump);
    }
    // And the ones that are declarations stay so.
    let p = parse_str("fn f() {\n    fn g() {}\n    const A = 1\n    pub struct P {}\n}\n");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
}

// --- precedence ----------------------------------------------------------

#[test]
fn arithmetic_precedence_matches_the_spec_table() {
    assert_eq!(expr_shape("1 + 2 * 3"), "binary + int 1 binary * int 2 int 3");
    assert_eq!(expr_shape("1 * 2 + 3"), "binary + binary * int 1 int 2 int 3");
    // `as` binds tighter than `*` (spec §11.1 level 3 vs 4).
    assert_eq!(expr_shape("a as i64 * b"), "binary * cast i64 path a path b");
}

#[test]
fn prefix_operators_bind_tighter_than_as() {
    // Spec §11.1: prefix at level 2, `as` at 3, so the cast takes the whole prefix
    // expression (T-0161). `-5.5 as u8` saturates to 0 as `(-5.5) as u8`, where `-(5.5 as
    // u8)` would wrap to 251.
    assert_eq!(expr_shape("-x as u8"), "cast u8 unary - path x");
    assert_eq!(expr_shape("!a as i32"), "cast i32 unary ! path a");
    assert_eq!(expr_shape("~m as u16"), "cast u16 unary ~ path m");
    assert_eq!(expr_shape("&x as ^u8"), "cast ^u8 ref path x");
    // Postfix still binds tighter than either, and casts chain left to right.
    assert_eq!(expr_shape("-p^ as f32"), "cast f32 unary - deref path p");
    assert_eq!(expr_shape("-a.b as f32"), "cast f32 unary - field .b path a");
    assert_eq!(expr_shape("x as u8 as i32"), "cast i32 cast u8 path x");
    assert_eq!(expr_shape("a + -b as i64"), "binary + path a cast i64 unary - path b");
}

#[test]
fn logical_binds_looser_than_comparison() {
    assert_eq!(
        expr_shape("a == b && c != d"),
        "binary && binary == path a path b binary != path c path d"
    );
}

#[test]
fn bitwise_precedence_is_or_xor_and() {
    // `1 | 2 ^^ 3 & 4` groups as `1 | (2 ^^ (3 & 4))`.
    assert_eq!(expr_shape("1 | 2 ^^ 3 & 4"), "binary | int 1 binary ^^ int 2 binary & int 3 int 4");
}

/// Spec §8.1: `xs.map<f32>(f)` writes a method's own type arguments, and is taken only when
/// a call follows the `>` — so a comparison after a field is still a comparison.
#[test]
fn a_method_call_may_write_type_arguments() {
    let call = expr_shape("xs.map<f32, Vec2>(f)");
    assert!(call.starts_with("call field .map<f32, Vec2> path xs"), "{call}");
    assert_eq!(expr_shape("n.len < max"), "binary < field .len path n path max");
    assert_eq!(expr_shape("(n.len < max)"), expr_shape("n.len < max"));
    assert_eq!(expr_shape("n.len < max.len"), "binary < field .len path n field .len path max");
}

/// A range ends at the line's end (T-0051): `let r = 3..` does not take the next line for its
/// end, and the statement ends with it, though the lexer writes no terminator after `..`.
/// An end on the same line is still the range's.
#[test]
fn a_range_ends_at_the_line_end() {
    let p = parse_str("fn f() {\n    let r = 3..\n    g()\n    let s = ..\n    h()\n}");
    assert!(p.codes.is_empty(), "{:?}\n{}", p.codes, p.dump);
    let shape: Vec<&str> = p.dump.lines().map(str::trim).collect();
    // `3..` has one end missing, `..` both.
    let open = shape.iter().filter(|l| **l == "<open>").count();
    assert_eq!(open, 3, "both ranges end with their line:\n{}", p.dump);
    assert!(shape.contains(&"call") && shape.iter().any(|l| l.contains("path g")), "{}", p.dump);
    assert_eq!(expr_shape("3..n"), expr_shape("3..\u{20}n"));
    assert!(!expr_shape("3..n").contains("<open>"));
}

#[test]
fn chained_comparison_is_rejected() {
    let p = parse_str("fn f() { let x = a < b < c }");
    assert_eq!(p.codes, vec![dz_diag::codes::CHAINED_COMPARISON]);
}

/// A type ends its line: `?` and a `>>` that closes two argument lists keep the lexer from
/// writing a terminator, as tokens that may continue a line, but neither does here, so the next
/// line is a statement of its own (spec §2.2, T-0583). A shift still continues.
#[test]
fn a_type_ending_in_a_question_mark_or_two_closing_angles_ends_its_line() {
    let p = parse_str("fn f() {\n    let mut x: i32?\n    x = 5\n    let mut xs: List<Box<Node>>\n    xs.clear()\n}");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert_eq!(p.dump.matches("let").count(), 2, "{}", p.dump);
    assert_eq!(expr_shape("a >>\n    2"), "binary >> path a int 2");
}

/// The same where the type is a cast's, whose value the next line could go on (spec §2.2, T-1439):
/// whatever that line starts with, it is read as it is after a type that ends in one `>`, where the
/// lexer ends the line. An open range ends its line too.
#[test]
fn no_line_goes_on_a_cast_that_ended_its_own() {
    let starts = [
        "q^.clear()",
        "f(1)",
        "(f)(1)",
        "[1, 2]",
        "x = 2",
        "-x",
        "&x",
        "&mut x",
        "*x",
        "!x",
        "~x",
        "^x",
        ".y()",
        "..3",
        "3",
        "\"s\"",
        "'c'",
        "true",
        "self.x()",
        "null",
        "none",
        "move x",
        "as u8",
        "or y",
        "== y",
        "> y",
        "< y",
        ">> y",
        "&& y",
        "if x { }",
        "return",
        "}",
        "",
    ];
    let after = |value: &str, next: &str| {
        let p = parse_str(&format!("fn f() {{\n    let q = {value}\n    {next}\n}}"));
        let depth = |l: &str| l.len() - l.trim_start().len();
        let mut lines = p.dump.lines().skip_while(|l| !l.trim_start().starts_with("let q"));
        let of_let = lines.next().map_or(0, depth);
        let rest: Vec<String> =
            lines.skip_while(|l| depth(l) > of_let).map(|l| l.trim().to_owned()).collect();
        (p.codes, rest)
    };
    for next in starts {
        let expected = after("n as List<i32>", next);
        for value in [
            "n as List<List<i32>>",
            "n as ^mut List<List<i32>>",
            "a + n as List<List<i32>>",
            "n as A<B<C<D<i32>>>>",
            "n as i32?",
            "3..",
        ] {
            assert_eq!(after(value, next), expected, "`{value}` and then `{next}`");
        }
    }
    let p = parse_str("fn f() {\n    let q = n as ^mut List<List<i32>>\n    q^.clear()\n}");
    assert!(p.codes.is_empty(), "{:?}\n{}", p.codes, p.dump);
}

/// On one line, or inside parentheses that close on the next, a cast to nested arguments is a value
/// like any other (T-1439).
#[test]
fn a_cast_to_nested_arguments_is_an_operand() {
    let cast = "cast Vec<Vec<i32>> path x";
    assert_eq!(expr_shape("(x as Vec<Vec<i32>>)"), cast);
    assert_eq!(expr_shape("(\n    x as Vec<Vec<i32>>\n)"), cast);
    assert_eq!(expr_shape("f(x as Vec<Vec<i32>>, 2)"), format!("call path f {cast} int 2"));
    assert_eq!(expr_shape("f(\n    x as Vec<Vec<i32>>\n)"), format!("call path f {cast}"));
    assert_eq!(expr_shape("x as Vec<Vec<i32>> or y"), format!("or {cast} path y"));
    assert_eq!(expr_shape("x as Vec<Vec<i32>> == y"), format!("binary == {cast} path y"));
    assert_eq!(expr_shape("x as Vec<Vec<i32>> > y"), format!("binary > {cast} path y"));
    assert_eq!(expr_shape("x as Vec<Vec<i32>> ==\n    y"), format!("binary == {cast} path y"));
    // A shift that ends its line still goes on, after a cast's less-than too.
    let shift = "binary < cast T path x binary >> path a int 2";
    assert_eq!(expr_shape("x as T < a >>\n    2"), shift);
}

/// `a ^ b` is C's xor, read as `^^` with a help that names only what `^` is in Dazzle, the
/// postfix dereference: there is no prefix `^`, so offering `^x` sent a reader to a second
/// error (spec §11.1, T-0597).
#[test]
fn the_xor_help_offers_nothing_that_does_not_parse() {
    let mut map = SourceMap::new();
    let id = map.add("t.dz", "fn f() { let x = a ^ b }".to_owned());
    let text = map.get(id).text().to_owned();
    let lexed = dz_lex::lex(id, &text);
    let parsed = dz_parse::parse(id, &text, &lexed.tokens);
    let notes: Vec<&String> = parsed.diagnostics.iter().flat_map(|d| &d.notes).collect();
    assert!(notes.iter().any(|n| n.contains("`a ^^ b`")), "{notes:?}");
    assert!(!notes.iter().any(|n| n.contains("`^x`")), "{notes:?}");
}

#[test]
fn an_or_chain_reads_from_the_left() {
    // spec §9.4, §11.1 (D-0215). Whether each value but the last may be absent is the
    // checker's question, which has the types.
    assert_eq!(expr_shape("a() or b() or c"), expr_shape("(a() or b()) or c"));
    assert_ne!(expr_shape("a() or b() or c"), expr_shape("a() or { b() or c }"));
}

// --- the turbofish-free generic rule (spec §3.3) --------------------------

#[test]
fn generic_call_parses_without_a_turbofish() {
    assert_eq!(
        expr_shape("Buffer<f32>::with_capacity(8)"),
        "call path Buffer<f32>::with_capacity int 8"
    );
}

#[test]
fn less_than_still_parses_as_comparison() {
    assert_eq!(expr_shape("a < b"), "binary < path a path b");
    assert_eq!(
        expr_shape("(a < b) && (c > d)"),
        "binary && binary < path a path b binary > path c path d"
    );
}

/// Spec §11.1: after `as`, a `<` opens generic arguments only if they close; otherwise it
/// compares, so `k as i64 < max` needs no parentheses.
#[test]
fn a_less_than_after_a_cast_compares() {
    assert_eq!(expr_shape("k as i64 < max"), "binary < cast i64 path k path max");
    assert_eq!(expr_shape("k as i64 < n + 1"), "binary < cast i64 path k binary + path n int 1");
    assert_eq!(expr_shape("p as ^u8 < q"), "binary < cast ^u8 path p path q");
    assert_eq!(expr_shape("a + k as i64 < m"), "binary < binary + path a cast i64 path k path m");
    // An `if` head ends at the `{`, which no generic argument list could reach.
    let p = parse_str("fn f() { if k as i64 < MAX { g() } }");
    assert!(p.codes.is_empty(), "{:?}\n{}", p.codes, p.dump);
    assert!(p.dump.contains("binary <"), "{}", p.dump);
    // A `>>` written as a shift is not split to close `T<a>`.
    assert_eq!(expr_shape("x as T < a >> 2"), "binary < cast T path x binary >> path a int 2");
}

/// The other side of the same rule: generic arguments that close are still taken, nested ones
/// too, and an operand after the `>` means two comparisons on either side of a comma.
#[test]
fn generic_arguments_after_a_cast_are_still_taken() {
    assert_eq!(expr_shape("x as Wrapper<i32>"), "cast Wrapper<i32> path x");
    assert_eq!(expr_shape("x as Vec<Vec<i32>>"), "cast Vec<Vec<i32>> path x");
    assert_eq!(expr_shape("x as Vec<i32> == y"), "binary == cast Vec<i32> path x path y");
    assert_eq!(expr_shape("x as Vec<Vec<i32>> < y"), "binary < cast Vec<Vec<i32>> path x path y");
    let two = expr_shape("f(x as T < a, b > c)");
    assert_eq!(two, "call path f binary < cast T path x path a binary > path b path c");
}

#[test]
fn speculative_generic_parse_leaves_no_stray_diagnostics() {
    // The `<` here is a comparison; rolling back must not leak the type-parse errors.
    let p = parse_str("fn f() { let x = count < limit }");
    assert!(p.codes.is_empty(), "leaked diagnostics: {:?}", p.codes);
}

// --- pointers and references ---------------------------------------------

#[test]
fn caret_is_deref_in_postfix_position() {
    assert_eq!(expr_shape("p^"), "deref path p");
    assert_eq!(expr_shape("a ^^ b"), "binary ^^ path a path b");
}

#[test]
fn reference_types_parse() {
    let p =
        parse_str("fn f(a: &T, b: &mut T, c: ^T, d: own ^T, e: T?, g: ^T?, h: []T, i: [4]T) {}");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("a: &T"), "{}", p.dump);
    assert!(p.dump.contains("b: &mut T"), "{}", p.dump);
    assert!(p.dump.contains("d: own ^T"), "{}", p.dump);
    assert!(p.dump.contains("e: T?"), "{}", p.dump);
    // `?` is postfix and binds to the type name, so access sigils sit outside it: this is
    // a pointer to an optional, not an optional pointer (spec §5.6).
    assert!(p.dump.contains("g: ^T?"), "{}", p.dump);
}

#[test]
fn a_fallible_signature_is_marked_on_the_arrow() {
    // spec §9 — `!` never appears in a type, so there is no `T!` to parse.
    let p = parse_str("fn f() !-> Header { return h }");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("fn f() !-> Header"), "{}", p.dump);
}

// --- struct literal ambiguity --------------------------------------------

#[test]
fn braces_after_a_condition_start_a_block_not_a_struct_literal() {
    // `if ready { ... }` must not parse `ready { ... }` as a struct literal.
    let p = parse_str("fn f() { if ready { work() } }");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("if"), "{}", p.dump);
    assert!(!p.dump.contains("struct-lit"), "{}", p.dump);

    // Inside parentheses a struct literal is legal again.
    let p2 = parse_str("fn f() { if check(Vec3{ 1, 2, 3 }) { work() } }");
    assert!(p2.codes.is_empty(), "{:?}", p2.codes);
    assert!(p2.dump.contains("struct-lit Vec3"), "{}", p2.dump);
}

/// `if V{ x: 2 }.big() { … }`: one error, and the literal read as one, so what follows it parses
/// (spec §20, T-1101). A block whose first statement is a labelled loop is still a block.
#[test]
fn a_struct_literal_in_a_head_is_one_error() {
    for head in [
        "if V{ x: 2 }.big()",
        "while V{\n x: 0,\n y: 1 }.big()",
        "if a == .V{ x: 1 }",
        "for i in lib::V{ x: 0 }.all()",
        "switch V<i32>{ x: 0 }.kind()",
    ] {
        let body = if head.starts_with("switch") { "default { a() }" } else { "a()" };
        let p =
            parse_str(&format!("fn f() {{\n    {head} {{\n        {body}\n    }}\n    b()\n}}"));
        assert_eq!(p.codes, ["DZ0201"], "{head}: {}", p.dump);
    }
    let p = parse_str("fn f() { if ready { outer: loop { break outer } } }");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
}

// --- recovery ------------------------------------------------------------

#[test]
fn a_broken_declaration_does_not_swallow_the_next_one() {
    let p = parse_str("fn broken( {\n}\nfn good() -> i32 {\n    return 7\n}\n");
    assert!(!p.codes.is_empty(), "expected an error");
    assert!(p.dump.contains("fn good"), "recovery lost the next declaration:\n{}", p.dump);
}

#[test]
fn parsing_always_terminates_on_hostile_input() {
    for src in ["fn", "struct {", "fn f() { let", "((((", "}}}}", "fn f() { switch", "#"] {
        let p = parse_str(src);
        // The point is that this returns at all; the tree may be mostly errors.
        let _ = p.dump;
    }
}

// --- struct inheritance (spec §7.3, 18.32) -------------------------------

#[test]
fn a_base_and_its_initialiser_parse() {
    let p = parse_str("struct Button : UiElement {\n Button(w: i32) : UiElement(w) {}\n}");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("struct Button : UiElement"), "{}", p.dump);
    // The dump records the base initialiser and how many arguments it took, so a
    // constructor that silently lost one would fail here rather than at runtime.
    assert!(p.dump.contains("ctor Button(w: i32) : UiElement/1"), "{}", p.dump);
}

#[test]
fn virtual_and_override_parse_and_a_bodyless_virtual_is_allowed() {
    let p = parse_str(
        "struct S {\n virtual fn a(&self) -> i32\n override fn b(&self) {}\n \
         virtual unsafe fn c(&self) {}\n}",
    );
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("virtual fn a(&self) -> i32"), "{}", p.dump);
    assert!(p.dump.contains("override fn b(&self)"), "{}", p.dump);
    assert!(p.dump.contains("virtual unsafe fn c(&self)"), "{}", p.dump);
}

#[test]
fn protected_is_a_member_visibility_only() {
    // spec §4: it means "and the types that inherit from this one", which only a member
    // of a type can mean — at module scope there is nothing to inherit from.
    let ok = parse_str("struct S {\n protected n: i32\n protected fn m(&self) {}\n}");
    assert!(ok.codes.is_empty(), "{:?}", ok.codes);
    assert!(ok.dump.contains("protected fn m(&self)"), "{}", ok.dump);

    let bad = parse_str("protected fn f() {}");
    assert!(
        bad.codes.contains(&dz_diag::codes::EXPECTED_TOKEN),
        "expected a diagnostic, got {:?}",
        bad.codes
    );
}

#[test]
fn every_corpus_file_that_should_be_clean_is_clean() {
    for name in ["items.dz", "expressions.dz", "statements.dz"] {
        let path = concat_path(name);
        let source = std::fs::read_to_string(&path).expect("corpus file");
        let mut map = SourceMap::new();
        let id = map.add(name, source);
        let text = map.get(id).text().to_owned();
        let lexed = dz_lex::lex(id, &text);
        let parsed = dz_parse::parse(id, &text, &lexed.tokens);
        let codes: Vec<&str> = parsed.diagnostics.iter().filter_map(|d| d.code).collect();
        assert!(codes.is_empty(), "{name} should parse cleanly, got {codes:?}");
    }
}

fn concat_path(name: &str) -> std::path::PathBuf {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/parse").join(name)
}

// --- ties and kills clauses (spec §6.7) -----------------------------------

/// In a function type, a comma after a bare path begins the next parameter: more than one
/// path needs parentheses there, and a declaration's list does not.
#[test]
fn a_comma_after_a_kills_path_in_a_function_type_begins_the_next_parameter() {
    let p = parse_str("fn each(f: fn(xs: &mut List<i32>) kills xs@items, n: i32) {}\n");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(
        p.dump.contains("fn each(f: fn(xs: &mut List<i32>) kills xs@items, n: i32)"),
        "{}",
        p.dump
    );
    let p = parse_str("fn f(a: &mut A, b: &mut B) kills a@x, b@y {}\n");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("kills a@x, b@y"), "{}", p.dump);
}

/// A function type's result says where it points as a declaration's does: one path, or
/// several in parentheses. A comma after a single path begins the next parameter, and the
/// `in` belongs to the function type, not to the parameter holding it (spec §6.7).
#[test]
fn a_function_types_result_takes_in() {
    let p = parse_str("fn each(f: fn(xs: &List<i32>) -> ^i32 in xs, n: i32) {}\n");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("fn each(f: fn(xs: &List<i32>) -> ^i32 in xs, n: i32)"), "{}", p.dump);
    let p = parse_str("fn f(g: fn(a: &T, b: &T) -> &T in (a, b) kills a@x) {}\n");
    assert!(p.codes.is_empty(), "{:?}", p.codes);
    assert!(p.dump.contains("fn(a: &T, b: &T) -> &T in (a, b) kills a@x"), "{}", p.dump);
}

/// `kills` is a keyword, so it can no longer name anything (spec §2.7).
#[test]
fn kills_is_not_a_name() {
    assert!(!parse_str("fn f() { let kills = 1 }\n").codes.is_empty());
}

/// Spec §2.5, T-0423: a raw string ends at its first backtick, so the text after one it held
/// is parsed as code; the error there says the string ended, and how to hold a backtick.
#[test]
fn an_error_where_a_raw_string_ended_early_says_so() {
    let source = "const S: &str = `scale by `gain`, then clamp`\\n";
    let mut map = SourceMap::new();
    let id = map.add("t.dz", source.to_owned());
    let text = map.get(id).text().to_owned();
    let lexed = dz_lex::lex(id, &text);
    let parsed = dz_parse::parse(id, &text, &lexed.tokens);
    let first = parsed.diagnostics.iter().next().expect("an error");
    assert!(first.notes.iter().any(|n| n.contains("#`…`#")), "{:?}", first.notes);
    let clean = dz_parse::parse(id, "fn f() {}\\n", &dz_lex::lex(id, "fn f() {}\\n").tokens);
    assert!(clean.diagnostics.iter().all(|d| d.notes.is_empty()));
}
