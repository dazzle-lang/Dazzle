//! Editor queries against a real program: `tests/run/generics`, which has generics, traits,
//! `impl` blocks, default methods and bare field access — everything a name can mean.

use std::path::{Path, PathBuf};

use dz_driver::{analyse, analyse_with, Analysis, Mode};
use dz_lex::TokenKind;
use dz_lsp::ide::{self, CompletionKind, DeclKind};
use dz_span::{FileId, Span};

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/generics")
}

fn main_file(a: &Analysis) -> FileId {
    a.map.iter().find(|f| f.path().ends_with("main.dz")).expect("main.dz").id()
}

fn generics() -> (Analysis, FileId) {
    let a = analyse(&root());
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let file = main_file(&a);
    (a, file)
}

/// The fixture with `edit` applied to its unsaved buffer, analysed the way the server does.
fn edited(edit: impl Fn(&str) -> String) -> (Analysis, FileId, String) {
    let original = std::fs::read_to_string(root().join("src").join("main.dz")).unwrap();
    let text = edit(&original);
    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
    let a = analyse_with(&root(), &overlay, Mode::Editor);
    let file = main_file(&a);
    (a, file, text)
}

/// Insert `typed` as a new line just above the line holding `needle`.
fn typed_above(needle: &str, typed: &str) -> impl Fn(&str) -> String {
    let (needle, typed) = (needle.to_owned(), typed.to_owned());
    move |text: &str| {
        let i = text.find(&needle).expect("needle");
        let line = text[..i].rfind('\n').map_or(0, |n| n + 1);
        format!("{}    {typed}\n{}", &text[..line], &text[line..])
    }
}

/// The offset `within` bytes into the first occurrence of `needle`.
fn offset_in(text: &str, needle: &str, within: usize) -> u32 {
    let start = text.find(needle).unwrap_or_else(|| panic!("`{needle}` is not in the text"));
    (start + within) as u32
}

fn at(a: &Analysis, file: FileId, needle: &str, within: usize) -> u32 {
    offset_in(a.map.get(file).text(), needle, within)
}

fn info(a: &Analysis, file: FileId, needle: &str, within: usize) -> ide::Info {
    ide::info_at(a, file, at(a, file, needle, within))
        .unwrap_or_else(|| panic!("nothing known at `{needle}`+{within}"))
}

fn definition_text(a: &Analysis, info: &ide::Info) -> (u32, String) {
    let (file, span) = info.definition.expect("a definition");
    (span.start, a.map.get(file).text()[span.range()].to_owned())
}

fn labels(items: &[ide::Completion]) -> Vec<&str> {
    items.iter().map(|c| c.label.as_str()).collect()
}

// --- hover and definition ------------------------------------------------------------------

/// A standard-library name leads into the file declaring it: the server shows that file from
/// a copy on disk, but the query itself must find the declaration (spec §14.4).
#[test]
fn definition_of_a_std_name_is_its_declaration_in_std() {
    for (fixture, needle, within, declared, file_name) in [
        ("containers", "String>()", 0, "String", "<std>/text/string.dz"),
        ("containers", "List<i32>()", 0, "List", "<std>/collections/list.dz"),
    ] {
        let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run").join(fixture);
        let a = analyse(&dir);
        assert!(!a.diags.has_errors(), "the fixture must check cleanly");
        let f = main_file(&a);
        let i = info(&a, f, needle, within);
        let (file, _) = i.definition.unwrap_or_else(|| panic!("no definition for `{needle}`"));
        let want = ide::embedded_file(&a, file_name).expect("std was parsed");
        assert_eq!(file, want, "`{needle}` did not lead to {file_name}");
        assert_eq!(definition_text(&a, &i).1, declared, "at `{needle}`");
    }
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/containers"));
    // And from inside the standard library, once a file of it is open — across its files.
    let string = ide::embedded_file(&a, "<std>/text/string.dz").expect("std was parsed");
    let i = info(&a, string, "m_word: ^mut Allocator", 13);
    assert_eq!(definition_text(&a, &i).1, "Allocator");
}

/// The math leads into its own files too (spec §14.4): the type, a method on it, and a method
/// on a number, which comes from `Float`.
#[test]
fn definition_of_a_std_math_name_is_in_its_file() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/math"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    for (needle, within, declared, file_name) in [
        ("Vec3{ x: 1, y: 0, z: 0 }", 0, "Vec3", "<std>/math/vec3.dz"),
        ("a.length()", 2, "length", "<std>/math/vec2.dz"),
        ("x.sqrt()", 2, "sqrt", "<std>/math/float.dz"),
        ("Mat4::translation", 6, "translation", "<std>/math/mat4.dz"),
    ] {
        let i = info(&a, f, needle, within);
        let (file, _) = i.definition.unwrap_or_else(|| panic!("no definition for `{needle}`"));
        let want = ide::embedded_file(&a, file_name).expect("std was parsed");
        assert_eq!(a.map.get(file).path(), a.map.get(want).path(), "at `{needle}`");
        assert_eq!(definition_text(&a, &i).1, declared, "at `{needle}`");
    }
}

/// A method declared among a union's variants is one of its declarations, as a struct's is of the
/// struct: the outline, hover, definition, references and rename all missed it (T-0857).
#[test]
fn a_unions_methods_are_known() {
    let src = "union Shape {\n    Circle{ r: f32 }\n    Dot{}\n\n    /// How much it covers.\n    \
               pub fn area(&self) -> f32 {\n        switch self {\n            \
               case Circle(c) { return c.r * c.r * 3.0 }\n            \
               case Dot { return 0.0 }\n        }\n    }\n}\n\n\
               on start() {\n    let s = Shape::Dot{}\n    println!(\"{}\", s.area())\n}\n";
    let (a, f) = program("union-methods", src);
    let parsed = ide::parse(Path::new("main.dz"), src);
    let outline = ide::decls(src, &parsed.ast);
    let names: Vec<&str> = outline[0].children.iter().map(|d| d.name.as_str()).collect();
    assert_eq!(names, ["Circle", "Dot", "area"]);
    let call = info(&a, f, "s.area()", 3);
    let hover = call.hover.clone().unwrap();
    assert!(hover.contains("fn area(&self) -> f32"), "{hover}");
    assert!(hover.contains("How much it covers."), "{hover}");
    assert_eq!(definition_text(&a, &call).0, at(&a, f, "area", 0));
    for offset in [at(&a, f, "area", 1), at(&a, f, "s.area()", 3)] {
        assert_eq!(ide::references(&a, f, offset, true).len(), 2);
        assert_eq!(ide::rename(&a, f, offset, "covers").unwrap().len(), 2);
    }
}

#[test]
fn hover_on_a_call_shows_the_declared_signature() {
    let (a, f) = generics();
    let hover = info(&a, f, "largest(3, 9)", 2).hover.unwrap();
    assert!(hover.contains("fn largest<T: Ord>(a: T, b: T) -> T"), "{hover}");
}

#[test]
fn hover_on_a_local_shows_its_inferred_type() {
    let (a, f) = generics();
    let hover = info(&a, f, "copied.len()", 1).hover.unwrap();
    assert!(hover.contains("let copied: Buffer<i32>"), "{hover}");
}

#[test]
fn hover_on_a_declaration_shows_its_header() {
    let (a, f) = generics();
    let hover = info(&a, f, "struct Pair<T>", 8).hover.unwrap();
    assert!(hover.contains("struct Pair<T>"), "{hover}");
}

#[test]
fn hover_on_a_trait_in_an_impl_header_is_the_trait() {
    let (a, f) = generics();
    let hover = info(&a, f, "impl Ord for Score", 5).hover.unwrap();
    assert!(hover.contains("trait Ord"), "{hover}");
}

#[test]
fn definition_of_a_method_call_is_the_method_in_its_struct() {
    let (a, f) = generics();
    let (start, text) = definition_text(&a, &info(&a, f, "ints.push(10)", 6));
    assert_eq!(text, "push");
    let src = a.map.get(f).text();
    let body =
        src.find("struct Buffer<T>").unwrap() as u32..src.find("impl<T: Clone>").unwrap() as u32;
    assert!(body.contains(&start), "`push` should be the one declared in `struct Buffer`");
}

#[test]
fn definition_of_an_inherited_default_method_is_the_trait_default() {
    let (a, f) = generics();
    let (start, text) = definition_text(&a, &info(&a, f, "c.shout()", 3));
    assert_eq!(text, "shout");
    let src = a.map.get(f).text();
    assert!(start > src.find("trait Describe {").unwrap() as u32);
}

#[test]
fn definition_of_a_field_is_its_name() {
    let (a, f) = generics();
    let (start, text) = definition_text(&a, &info(&a, f, "p.first, p.second", 3));
    assert_eq!(text, "first");
    assert_eq!(start, at(&a, f, "first:  T", 0));
}

#[test]
fn definition_of_a_bare_field_inside_a_method_is_the_field() {
    let (a, f) = generics();
    let (start, text) = definition_text(&a, &info(&a, f, "m_len == m_cap", 1));
    assert_eq!(text, "m_len");
    assert_eq!(start, at(&a, f, "m_len:  usize", 0));
}

#[test]
fn definition_of_a_type_in_a_signature_is_the_type() {
    let (a, f) = generics();
    let (start, text) = definition_text(&a, &info(&a, f, "rhs: &Score) -> bool", 7));
    assert_eq!(text, "Score");
    assert_eq!(start, at(&a, f, "struct Score", 7));
}

#[test]
fn a_type_argument_is_not_mistaken_for_the_call_around_it() {
    let (a, f) = generics();
    let (_, text) = definition_text(&a, &info(&a, f, "Buffer<Tracked>(3)", 9));
    assert_eq!(text, "Tracked");
}

#[test]
fn a_local_goes_to_its_binding() {
    let (a, f) = generics();
    let (start, _) = definition_text(&a, &info(&a, f, "seen += n", 0));
    assert_eq!(start, at(&a, f, "seen = 0", 0));
}

#[test]
fn queries_still_answer_beside_a_syntax_error() {
    let (a, f, text) = edited(typed_above("println!(\"done\")", "let broken = ("));
    assert!(!a.parsed_cleanly);
    assert!(
        a.diags
            .iter()
            .all(|d| d.code.is_some_and(|c| c.starts_with("DZ01") || c.starts_with("DZ02"))),
        "only syntax errors are shown while there is one"
    );
    let hover = ide::info_at(&a, f, offset_in(&text, "largest(3, 9)", 2)).unwrap().hover.unwrap();
    assert!(hover.contains("fn largest"), "{hover}");
    let copied = ide::info_at(&a, f, offset_in(&text, "copied.len()", 1)).unwrap().hover.unwrap();
    assert!(copied.contains("Buffer<i32>"), "{copied}");
}

// --- closures (spec §7.8) ------------------------------------------------------------------

fn closures() -> (Analysis, FileId) {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/closures");
    let a = analyse(&dir);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let file = main_file(&a);
    (a, file)
}

/// The editor shows what a closure captures, and how, on its `fn`.
#[test]
fn hover_on_a_closure_shows_its_type_and_captures() {
    let (a, f) = closures();
    let hover = info(&a, f, "fn(x) { total += x }", 0).hover.unwrap();
    assert!(hover.contains("view fn(i32)"), "{hover}");
    assert!(hover.contains("captures `&mut total`"), "{hover}");
    let hover = info(&a, f, "fn(x) { return x + step }", 0).hover.unwrap();
    assert!(hover.contains("captures `&step`"), "{hover}");
}

/// A captured name inside the closure is the binding around it.
#[test]
fn a_captured_name_is_the_binding_around_the_closure() {
    let (a, f) = closures();
    let step = info(&a, f, "x + step }", 4);
    let hover = step.hover.as_deref().unwrap_or_default();
    assert!(hover.contains("captured by the closure as `&step`"), "{hover}");
    let (start, text) = definition_text(&a, &step);
    assert_eq!(text, "step");
    assert_eq!(start, at(&a, f, "let step = 3", 4));
    // The closure's own parameter is its own.
    let hover = info(&a, f, "total += x }", 9).hover.unwrap();
    assert!(hover.contains("x: i32"), "{hover}");
}

// --- references and rename -----------------------------------------------------------------

/// How many times `name` is written as a name (not in a string or comment) in the fixture.
fn written(a: &Analysis, f: FileId, name: &str) -> usize {
    let text = a.map.get(f).text();
    dz_lex::lex(f, text)
        .tokens
        .iter()
        .filter(|t| t.kind == TokenKind::Ident && t.text(text) == name)
        .count()
}

#[test]
fn references_find_every_use_of_each_kind_of_name() {
    let (a, f) = generics();
    // A field used bare, through `other.`, in `impl` bodies; a generic function; a struct
    // with its constructor; a local; a trait method implemented twice and called three ways.
    for name in ["m_len", "largest", "Countdown", "seen", "label", "Score"] {
        let first = at(&a, f, name, 0);
        let refs = ide::references(&a, f, first, true);
        assert_eq!(refs.len(), written(&a, f, name), "references to `{name}`: {refs:?}");
    }
}

#[test]
fn references_can_leave_out_the_declaration() {
    let (a, f) = generics();
    let all = ide::references(&a, f, at(&a, f, "seen += n", 0), true);
    let uses = ide::references(&a, f, at(&a, f, "seen += n", 0), false);
    assert_eq!(uses.len() + 1, all.len());
}

#[test]
fn rename_changes_every_reference() {
    let (a, f) = generics();
    let spans = ide::rename(&a, f, at(&a, f, "seen += n", 0), "total_seen").unwrap();
    assert_eq!(spans.len(), 3);
}

#[test]
fn rename_refuses_keywords_bad_names_and_the_prelude() {
    let (a, f) = generics();
    let seen = at(&a, f, "seen += n", 0);
    assert!(ide::rename(&a, f, seen, "fn").is_err());
    assert!(ide::rename(&a, f, seen, "1st").is_err());
    assert!(ide::rename(&a, f, seen, "two words").is_err());
    let ordering = at(&a, f, "-> Ordering", 3);
    assert!(ide::prepare_rename(&a, f, ordering).unwrap_err().contains("prelude"));
    let self_param = at(&a, f, "return self.name()", 7);
    assert!(ide::prepare_rename(&a, f, self_param).is_err());
}

// --- completion ----------------------------------------------------------------------------

#[test]
fn completion_offers_locals_items_keywords_and_builtins() {
    let (a, f) = generics();
    let text = a.map.get(f).text();
    let offset = at(&a, f, "println!(\"done\")", 0) as usize;
    let items = ide::complete(Some((&a, f)), None, text, offset);
    let got = labels(&items);
    for want in ["ints", "seen", "largest", "Buffer", "Ordering", "println", "let", "i32"] {
        assert!(got.contains(&want), "{want} missing");
    }
    let seen = items.iter().find(|c| c.label == "seen").unwrap();
    assert_eq!(seen.kind, CompletionKind::Variable);
    assert_eq!(seen.detail.as_deref(), Some("i32"));
}

/// Complete right after `typed`, in the fixture with `typed` inserted above `needle` and
/// analysed as it now stands — what the server does when a `.` is typed.
fn complete_after(needle: &str, typed: &str) -> Vec<String> {
    let (a, f, text) = edited(typed_above(needle, typed));
    // The end of the inserted line: the newline just before `needle`'s line. (Searching for
    // `typed` itself could find it in a comment first.)
    let offset = text[..text.find(needle).unwrap()].rfind('\n').unwrap();
    ide::complete(Some((&a, f)), None, &text, offset).into_iter().map(|c| c.label).collect()
}

/// After `#`, only what `#` invokes: the intrinsics, and the `decl` and `stmt` macros in
/// scope. The formatting macros are `println!`, so a bare `println` writes that instead
/// (spec §12.5, §12.7, §12.9).
#[test]
fn completion_after_a_hash_offers_intrinsics_and_println_writes_its_bang() {
    let got = complete_after("println!(\"pair", "#");
    for want in ["location", "file", "profile"] {
        assert!(got.iter().any(|l| l == want), "{want} missing from {got:?}");
    }
    for unwanted in ["println", "format", "let", "ints"] {
        assert!(!got.iter().any(|l| l == unwanted), "{unwanted} offered after `#`: {got:?}");
    }

    let (a, f, text) = edited(typed_above("println!(\"pair", "prin"));
    let offset = text[..text.find("println!(\"pair").unwrap()].rfind('\n').unwrap();
    let items = ide::complete(Some((&a, f)), None, &text, offset);
    let println = items.iter().find(|c| c.label == "println").expect("println offered");
    assert_eq!(println.insert.as_deref(), Some("println!"));
}

/// `#profile` is declared nowhere, so its hover is the compiler's own (spec §16.7), and what is in
/// its block is told as in any other.
#[test]
fn hover_on_a_profile_block_and_inside_it() {
    let (a, f, text) = edited(typed_above(
        "println!(\"pair",
        "#profile(\"zone\") {\n        let inside = 41 + 1\n        println!(\"{}\", inside)\n    }",
    ));
    let at = |needle: &str| {
        let offset = text.find(needle).unwrap_or_else(|| panic!("no {needle}")) + 1;
        ide::info_at(&a, f, offset as u32).and_then(|i| i.hover).unwrap_or_default()
    };
    let hover = at("#profile(");
    assert!(hover.contains("#profile(name: const &str) { … }"), "{hover}");
    let hover = at("inside = 41");
    assert!(hover.contains("inside: i32"), "{hover}");
}

#[test]
fn completion_after_a_dot_offers_fields_not_keywords() {
    let got = complete_after("println!(\"pair", "p.");
    assert!(got.iter().any(|l| l == "first") && got.iter().any(|l| l == "second"), "{got:?}");
    assert!(!got.iter().any(|l| l == "let"), "no keywords after a dot");
}

#[test]
fn completion_after_a_dot_offers_methods_but_not_private_fields() {
    let got = complete_after("println!(\"ints: len", "ints.");
    for want in ["push", "len", "at"] {
        assert!(got.iter().any(|l| l == want), "{want} missing from {got:?}");
    }
    assert!(!got.iter().any(|l| l == "m_data"), "private fields stay private outside the struct");
}

#[test]
fn completion_types_a_call_as_the_receiver() {
    let got = complete_after("println!(\"done", "largest(Score(12), Score(4)).");
    for want in ["value", "cmp", "eq"] {
        assert!(got.iter().any(|l| l == want), "{want} missing from {got:?}");
    }
    let got = complete_after("println!(\"done", "Countdown(3).");
    for want in ["valid", "get", "advance"] {
        assert!(got.iter().any(|l| l == want), "{want} missing from {got:?}");
    }
}

#[test]
fn completion_by_name_works_from_an_older_analysis() {
    // The analysis has not seen the edit: the receiver is found by name instead.
    let (a, f) = generics();
    let text = a.map.get(f).text();
    let i = text.find("println!(\"pair").unwrap();
    let edit = format!("{}p.\n    {}", &text[..i], &text[i..]);
    let got = ide::complete(None, Some((&a, f)), &edit, i + 2);
    assert!(labels(&got).contains(&"first"), "{:?}", labels(&got));
}

/// The server analyses the project before completing only after a `.`, where the receiver
/// may exist only in what was just typed. A path, a `#` or a name is answered from the
/// latest analysis, a few keystrokes old: analysing first was a whole project's analysis
/// for every keystroke of a name.
#[test]
fn completion_needs_an_analysis_of_the_text_only_after_a_dot() {
    for (text, needs) in [
        ("p.", true),
        ("p.fir", true),
        ("make().", true),
        ("let x = se", false),
        ("i32::", false),
        ("i32::is_", false),
        ("#", false),
        ("0..", false),
        ("1.", false),
        ("// p.", false),
        ("println!(\"p.", false),
    ] {
        assert_eq!(ide::completion_needs_current(text, text.len()), needs, "{text:?}");
    }
}

/// What the server now does for a name: the analysis it passes as current has not seen the
/// letters just typed, and the locals in scope are still offered.
#[test]
fn completion_of_a_name_works_from_an_analysis_keystrokes_old() {
    let (a, f) = generics();
    let text = a.map.get(f).text();
    let i = text.find("println!(\"done\")").unwrap();
    let edit = format!("{}se{}", &text[..i], &text[i..]);
    let got = ide::complete(Some((&a, f)), None, &edit, i + 2);
    assert!(labels(&got).contains(&"seen"), "{:?}", labels(&got));
}

/// A `.` that begins a value completes from the type wanted there: an enum's or a union's
/// variants, a struct's constants of its own type (spec §7.3, §7.4, D-0175, T-0737). In a
/// call's argument, a typed `let`, an assignment, a `return` and a struct literal's field,
/// with nothing typed after the dot or part of the name.
#[test]
fn completion_after_a_leading_dot_offers_what_the_type_wanted_names() {
    let dir = std::env::temp_dir().join(format!("dz_lsp_leading_dot_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname    = \"dots\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    let program = "\
struct Color {
    pub r: u8 = 0
    pub g: u8 = 0
    pub b: u8 = 0

    pub const WHITE: Color = Color{ r: 255, g: 255, b: 255 }
    pub const RED: Color = Color{ r: 255 }
    pub const LEVELS: i32 = 3
}

enum Mode {
    Idle
    Running
}

union Shape {
    Circle{ radius: f32 }
    Dot
}

struct Brush {
    pub color: Color
    pub mode: Mode? = none
}

fn draw_color(c: Color) {}

fn pick() -> Shape {
    return .Dot
}

on start() {
    let mut m: Mode = .Idle
    draw_color(.RED)
    // here
}
";
    std::fs::write(dir.join("src").join("main.dz"), program).unwrap();
    // `typed` then the cursor, then what an editor closes after it, before `insert_at`.
    let complete = |typed: &str, insert_at: &str| -> Vec<String> {
        let (typed, closed) = typed.split_once('|').unwrap_or((typed, ""));
        let at = program.find(insert_at).unwrap();
        let text = format!("{}{typed}{closed}{}", &program[..at], &program[at..]);
        let main = Path::new("src").join("main.dz");
        let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
        let a = analyse_with(&dir, &overlay, Mode::Editor);
        let f = main_file(&a);
        let offset = at + typed.len();
        ide::complete(Some((&a, f)), None, &text, offset).into_iter().map(|c| c.label).collect()
    };
    let colors = |got: &[String]| {
        got.iter().any(|l| l == "WHITE")
            && got.iter().any(|l| l == "RED")
            && !got.iter().any(|l| l == "LEVELS")
            && !got.iter().any(|l| l == "let")
    };
    for typed in ["draw_color(.|)", "draw_color(.WH|)", "let c: Color = .", "let c: Color = .W"] {
        let got = complete(&format!("\n    {typed}"), "\n    // here");
        assert!(colors(&got), "{typed}: {got:?}");
    }
    let got = complete("\n    m = .", "\n    // here");
    assert_eq!(got, ["Idle", "Running"], "an assignment");
    let got = complete("\n    let b = Brush{ color: .WHITE, mode: .| }", "\n    // here");
    assert_eq!(got, ["Idle", "Running"], "an optional field wants its value's type");
    let got = complete("\n    let b = Brush{ color: .| }", "\n    // here");
    assert!(colors(&got), "a struct literal's field: {got:?}");
    let got = complete("\n    return .C", "\n    return .Dot");
    assert_eq!(got, ["Circle", "Dot"], "a return");
    // After an expression, `.` is still a member's.
    let got = complete("\n    let w = Color::WHITE\n    let n = w.", "\n    // here");
    assert!(got.iter().any(|l| l == "r") && !got.iter().any(|l| l == "WHITE"), "{got:?}");
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn completion_after_type_colons_offers_type_queries() {
    let got = complete_after("println!(\"done", "i32::");
    assert!(got.iter().any(|l| l == "is_trivially_copyable"));
    assert!(got.iter().any(|l| l == "MAX") && got.iter().any(|l| l == "MIN"), "{got:?}");
    let got = complete_after("println!(\"done", "f32::");
    assert!(!got.iter().any(|l| l == "MAX"), "{got:?}");
}

/// What is offered at `¦` in `src`, a program of its own analysed as it stands there: the label,
/// and what choosing it writes when that is something else.
fn offered(src: &str) -> Vec<(String, Option<String>)> {
    let offset = src.find('¦').expect("a cursor");
    let text = src.replace('¦', "");
    let dir = std::env::temp_dir().join(format!(
        "dz_offered_{}_{offset}_{}",
        std::process::id(),
        text.len()
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n\
                [dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    std::fs::write(dir.join("src/main.dz"), &text).unwrap();
    let a = analyse_with(&dir, &|_: &Path| None, Mode::Editor);
    let f = main_file(&a);
    let got = ide::complete(Some((&a, f)), None, &text, offset);
    std::fs::remove_dir_all(&dir).ok();
    got.into_iter().map(|c| (c.label, c.insert)).collect()
}

#[track_caller]
fn offers(src: &str, wanted: &[&str], unwanted: &[&str]) {
    let got: Vec<String> = offered(src).into_iter().map(|(label, _)| label).collect();
    for w in wanted {
        assert!(got.iter().any(|g| g == w), "`{w}` is missing from {got:?}");
    }
    for w in unwanted {
        assert!(!got.iter().any(|g| g == w), "`{w}` is offered in {got:?}");
    }
}

/// `io` of `std` is a module, and holds what is public in it (D-0283).
#[test]
fn completion_goes_into_a_module_of_std() {
    offers("on start() {\n    i¦\n}\n", &["io"], &[]);
    offers("on start() {\n    io::¦\n}\n", &["read_line", "flush"], &["input_read", "File"]);
    offers("on start() {\n    std::io::¦\n}\n", &["read_line", "flush"], &["input_read"]);
}

/// Text, numbers and lists have methods with no struct to hold them (T-0859).
#[test]
fn completion_after_a_dot_on_a_built_in_type() {
    let text = ["trim", "split_whitespace", "len"];
    offers("on start() {\n    \"a b\".¦\n}\n", &text, &["let", "sin"]);
    offers("fn f(s: &str) {\n    s.¦\n}\n\non start() {}\n", &text, &["let"]);
    offers("on start() {\n    let x = 1.5\n    x.¦\n}\n", &["sin", "sqrt", "clamp"], &["let"]);
    offers("on start() {\n    let y = 1.5.¦\n}\n", &["sin"], &["let"]);
    offers("on start() {\n    let n = 5\n    n.¦\n}\n", &["abs", "min"], &["sin"]);
    offers("on start() {\n    let n = [1, 2]\n    n.¦\n}\n", &["len", "get"], &["sin", "join"]);
    assert!(offered("on start() {\n    let y = 1.¦\n}\n").is_empty(), "a number being typed");
}

const LAMP: &str = "struct Lamp {\n    m_lit: bool = false\n    pub watts: i32 = 40\n\n    \
                    pub fn bright(watts: i32) -> Lamp {\n        return Lamp{ watts: watts }\n    }\n\n    \
                    pub fn light(&mut self) {\n        self.wire()\n    }\n\n    \
                    fn wire(&mut self) {\n        m_lit = true\n    }\n}\n\n\
                    impl Lamp {\n    fn fuse(&self) {}\n}\n\n";

/// A value offers what may be called on it from there (T-0859).
#[test]
fn completion_after_a_dot_leaves_out_private_and_associated_functions() {
    let outside = format!("{LAMP}on start() {{\n    let mut l = Lamp{{}}\n    l.¦\n}}\n");
    offers(&outside, &["light", "watts"], &["wire", "fuse", "m_lit", "bright"]);
    let inside = format!("{LAMP}on start() {{}}\n").replace("self.wire()", "self.¦");
    offers(&inside, &["light", "watts", "wire", "fuse", "m_lit"], &["bright"]);
    let in_static = format!("{LAMP}on start() {{}}\n").replace(
        "return Lamp{ watts: watts }",
        "let l = Lamp{ watts: watts }\n        l.¦\n        return l",
    );
    offers(&in_static, &["wire", "m_lit"], &["bright"]);
}

/// Where a literal's next field goes, those it has not given yet (spec §17.4).
#[test]
fn completion_offers_a_struct_literals_fields() {
    let brush = "pub struct Brush {\n    pub color: i32 = 0\n    pub width: f32 = 1\n    \
                 secret: i32 = 0\n}\n\nunion Shape {\n    Circle{ radius: f32 }\n    Dot{}\n}\n\n";
    let main = |body: &str| format!("{brush}on start() {{\n    {body}\n}}\n");
    offers(&main("let b = Brush{ ¦ }"), &["color", "width"], &["secret", "radius"]);
    offers(&main("let b = Brush{ color: 1, wi¦ }"), &["width"], &["color", "secret"]);
    offers(&main("let s = Shape::Circle{ ¦ }"), &["radius"], &["color"]);
    offers(&main("let b = Brush{ color: ¦ }"), &["Shape"], &["width", "on start"]);
}

/// A `case` offers the variants no arm names yet (spec §17.4).
#[test]
fn completion_offers_a_switchs_missing_cases() {
    let shape = "union Shape {\n    Circle{ r: f32 }\n    Dot{}\n    Line{}\n}\n\n\
                 fn name(s: &Shape) {\n    switch s {\n        case Dot { let far = 1 }\n";
    let rest = "\n    }\n}\n\non start() {}\n";
    for typed in ["case ¦", "case L¦"] {
        offers(&format!("{shape}        {typed}{rest}"), &["Circle", "Line"], &["Dot", "let"]);
    }
    offers(&format!("{shape}        case Line, ¦{rest}"), &["Circle"], &["Line", "Dot"]);
}

/// A name is offered where it means something: not once its block has ended, nor one a macro
/// made up; and a type parameter is one (T-0859).
#[test]
fn completion_offers_what_is_in_scope() {
    let src = "fn pick<Thing: Clone>(xs: List<Thing>) {\n    for &first in xs {\n        \
               let inner = first.clone()\n        println!(\"{}\", 1)\n    }\n    \
               let after = 1\n    println!(\"https://x {}\", ¦after)\n}\n\non start() {}\n";
    offers(src, &["after", "xs", "Thing"], &["first", "inner"]);
    let got = offered(src);
    assert!(!got.iter().any(|(label, _)| label.contains('·')), "a macro's own name: {got:?}");
    offers(&src.replace("¦", "").replace("first.clone()", "¦first.clone()"), &["first", "xs"], &[]);
}

#[test]
fn completion_is_quiet_inside_comments_and_strings() {
    let (a, f) = generics();
    assert!(ide::complete(Some((&a, f)), None, "// let", 6).is_empty());
    assert!(ide::complete(Some((&a, f)), None, "println!(\"le", 12).is_empty());
}

#[test]
fn every_completed_keyword_is_a_keyword() {
    for k in ide::KEYWORDS {
        assert!(dz_lex::keyword(k).is_some(), "`{k}` is not a keyword");
    }
}

// --- signature help, inlay hints, symbols, formatting --------------------------------------

#[test]
fn signature_help_tracks_the_argument_under_the_cursor() {
    let (a, f) = generics();
    let sig = ide::signature_help(&a, f, at(&a, f, "largest(3, 9)", 11)).unwrap();
    assert_eq!(sig.label, "fn largest<T: Ord>(a: T, b: T) -> T in (a@home, b@home)");
    let params: Vec<&str> = sig.params.iter().map(|&(s, e)| &sig.label[s..e]).collect();
    assert_eq!(params, ["a: T", "b: T"]);
    assert_eq!(sig.active, 1);
}

/// A local holding a function shows its own type, not the function around it (T-0870).
#[test]
fn signature_help_on_a_local_function_value_shows_its_type() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/closures"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let main = offset_in(a.map.get(f).text(), "let times = ", 0);
    let rest = &a.map.get(f).text()[main as usize..];
    let call = main + offset_in(rest, "times(", 6);
    let sig = ide::signature_help(&a, f, call).unwrap();
    assert_eq!(sig.label, "times: view fn(i32) -> i32");
    assert_eq!((sig.params.len(), sig.active), (1, 0));
}

/// Every argument past the fixed ones is the variadic parameter's, however many there are
/// (spec §7.2).
#[test]
fn signature_help_stays_on_a_variadic_parameter() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/variadic"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let sig = ide::signature_help(&a, f, at(&a, f, "tell(\"mixed\", c, n, Cat", 17)).unwrap();
    let params: Vec<&str> = sig.params.iter().map(|&(s, e)| &sig.label[s..e]).collect();
    assert_eq!(params, ["prefix: &str", "things: ..&Describe"]);
    assert_eq!(sig.active, 1, "the third argument is still `things`");
}

#[test]
fn signature_help_follows_an_argument_passed_by_name() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/formatting"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let call = "total(\"d\", 4, offset: 1, scale: 3)";
    let active = |col: usize| ide::signature_help(&a, f, at(&a, f, call, col)).unwrap().active;
    // label, xs, scale, offset, loc
    assert_eq!(active(12), 1, "`4` is a variadic argument");
    assert_eq!(active(16), 3, "`offset: 1` is `offset`, though it comes first");
    assert_eq!(active(28), 2, "`scale: 3` is `scale`");
}

#[test]
fn signature_help_leaves_out_the_receiver() {
    let (a, f) = generics();
    let sig = ide::signature_help(&a, f, at(&a, f, "ints.push(10)", 10)).unwrap();
    let params: Vec<&str> = sig.params.iter().map(|&(s, e)| &sig.label[s..e]).collect();
    assert_eq!(params, ["v: T"]);
    assert_eq!(sig.active, 0);
}

#[test]
fn inlay_hints_show_inferred_types_only() {
    let (a, f) = generics();
    let text = a.map.get(f).text();
    let hints = ide::inlay_hints(&a, f, dz_span::Span::new(0, text.len()));
    let hint_at = |needle: &str, name: &str| {
        let end = offset_in(text, needle, 0) + name.len() as u32;
        hints.iter().find(|h| h.offset == end).map(|h| h.label.clone())
    };
    assert_eq!(hint_at("copied = ints", "copied").as_deref(), Some(": Buffer<i32>"));
    assert_eq!(hint_at("seen = 0", "seen").as_deref(), Some(": i32"));
    assert_eq!(hint_at("grid: [SLOTS]i32", "grid"), None, "a written type gets no hint");
}

/// A hint must show a name you could actually type at that position (spec §3.3).
///
/// An imported header's type is only ever reachable as `mini::MiniVec2` in the file that
/// wrote `import cpp "mini.h" as mini` — a bare `MiniVec2` names nothing there, so
/// offering it in a hint offers something that would not compile.
#[test]
fn inlay_hints_qualify_an_imported_type_the_way_the_file_must_write_it() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop");
    let a = analyse(&dir);
    if a.diags.has_errors() {
        // `import cpp` needs libclang; without it there is nothing to assert about.
        eprintln!("skipping: the C interop fixture did not analyse (libclang missing?)");
        return;
    }
    let file = main_file(&a);
    let text = a.map.get(file).text();
    let hints = ide::inlay_hints(&a, file, dz_span::Span::new(0, text.len()));

    let end = offset_in(text, "a = mini::MiniVec2{", 0) + 1;
    let label = hints.iter().find(|h| h.offset == end).map(|h| h.label.clone());
    assert_eq!(label.as_deref(), Some(": mini::MiniVec2"), "{hints:?}");
}

/// What a call may end is part of its signature (spec §6.7), and so is what it sends where
/// (D-0097), so every place that shows one shows its `kills` and `sends` clauses: hover,
/// signature help, and a method's completion detail.
#[test]
fn a_call_shows_what_it_kills() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/containers"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let push = "names.push(String(\"ada\"))";

    let hover = info(&a, f, push, 6).hover.unwrap();
    assert!(hover.contains("fn push(&mut self, v: T") && hover.contains(") kills self@items"));

    let sig = ide::signature_help(&a, f, at(&a, f, push, 11)).unwrap();
    assert!(sig.label.ends_with("kills self@items sends v to self"), "{}", sig.label);

    let text = a.map.get(f).text();
    let offset = at(&a, f, push, 6) as usize;
    let items = ide::complete(Some((&a, f)), None, text, offset);
    let detail = |name: &str| {
        items.iter().find(|c| c.label == name).and_then(|c| c.detail.clone()).unwrap_or_default()
    };
    assert_eq!(
        detail("push"),
        "fn push(v: T, loc: SourceLocation) kills self@items sends v to self"
    );
    assert_eq!(detail("clear"), "fn clear() kills self@items, self[*]");
    assert_eq!(detail("len"), "fn len() -> usize", "a function that kills nothing says nothing");
}

/// A function that writes no clause, over a body that kills, is shown the clause it needs
/// where it goes — the one its `DZ0415` fix inserts.
#[test]
fn inlay_hints_show_the_clause_a_body_needs() {
    let (a, f, text) = edited(|t: &str| {
        format!(
            "{t}\nfn grow(xs: &mut Buffer<i32>, ys: &mut List<i32>) {{\n    ys.push(1)\n    \
             ys.push(2)\n}}\n\nfn fine(ys: &mut List<i32>) kills ys@items {{\n    ys.push(1)\n}}\n"
        )
    });
    let hints = ide::inlay_hints(&a, f, dz_span::Span::new(0, text.len()));
    let clauses: Vec<(u32, &str)> = hints
        .iter()
        .filter(|h| h.kind == ide::HintKind::Clause)
        .map(|h| (h.offset, h.label.as_str()))
        .collect();
    let brace = offset_in(&text, "List<i32>) {", 11);
    assert_eq!(clauses, [(brace, "kills ys@items")], "one hint, before `grow`'s body: {hints:?}");
}

/// A `kills` clause is the most a function may kill, and `dz fix` writes the parameter
/// whole from four paths (spec §6.7, D-0142), so the editor shows what the body does kill
/// after a clause that says more (T-0320). It follows the calls the body makes: `two` kills
/// what `one`'s body does, not what `one`'s clause says. Up to three paths are spelt out,
/// more are counted with the list in the tip, and a clause that says exactly what dies has
/// no hint. Nothing here is a diagnostic: a wide clause is allowed.
#[test]
fn inlay_hints_show_what_a_body_kills_after_a_wider_clause() {
    let (a, f, text) = edited(|t: &str| {
        format!(
            "{t}\nstruct Pile {{\n    pub a: List<i32>\n    pub b: List<i32>\n    \
             pub c: List<i32>\n    pub d: List<i32>\n    pub e: List<i32>\n\n    \
             pub fn four(&mut self) kills self {{\n        a.push(1)\n        b.push(1)\n        \
             c.push(1)\n        d.push(1)\n    }}\n\n    \
             pub fn one(&mut self) kills self {{\n        a.push(1)\n    }}\n\n    \
             pub fn two(&mut self) kills self {{\n        self.one()\n        b.push(1)\n    }}\n\n    \
             pub fn idle(&mut self) -> usize kills self {{\n        return a.len()\n    }}\n\n    \
             pub fn exact(&mut self) kills self.a@items {{\n        a.push(1)\n    }}\n\n    \
             pub fn deep(&mut self, n: i32) kills self {{\n        if n > 0 {{\n            \
             self.deep(n - 1)\n        }}\n        c.push(1)\n    }}\n}}\n"
        )
    });
    assert!(!a.diags.has_errors(), "the program must check cleanly");
    let before = a.diags.len();
    let hints = ide::inlay_hints(&a, f, dz_span::Span::new(0, text.len()));
    let shown: Vec<(u32, &str)> = hints
        .iter()
        .filter(|h| h.kind == ide::HintKind::BodyKills)
        .map(|h| (h.offset, h.label.as_str()))
        .collect();
    let after = |name: &str| {
        let sig = format!("fn {name}(&mut self");
        let start = text.find(&sig).unwrap_or_else(|| panic!("`{sig}` is not in the text"));
        (start + text[start..].find("kills self").unwrap() + "kills self".len()) as u32
    };
    assert_eq!(
        shown,
        [
            (after("four"), "body kills 4 paths"),
            (after("one"), "body kills self.a@items"),
            (after("two"), "body kills self.a@items, self.b@items"),
            (after("idle"), "body kills nothing"),
            // It calls itself, and kills no more for it (T-0330, row 1).
            (after("deep"), "body kills self.c@items"),
        ],
        "{hints:?}"
    );
    // The server keeps what the walk found between requests for one analysis (T-0330, row
    // 4): asked in two halves and then again, through one cache, the hints are the same.
    let mut cache = dz_flow::ties::BodyKillsCache::default();
    let half = after("two") as usize;
    let mut cached = ide::inlay_hints_with(&a, f, dz_span::Span::new(0, half), &mut cache);
    cached.extend(ide::inlay_hints_with(
        &a,
        f,
        dz_span::Span::new(half + 1, text.len()),
        &mut cache,
    ));
    let again = ide::inlay_hints_with(&a, f, dz_span::Span::new(0, text.len()), &mut cache);
    let labels = |hs: &[ide::Hint]| -> Vec<(u32, String)> {
        hs.iter()
            .filter(|h| h.kind == ide::HintKind::BodyKills)
            .map(|h| (h.offset, h.label.clone()))
            .collect()
    };
    assert_eq!(labels(&cached), labels(&hints));
    assert_eq!(labels(&again), labels(&hints));
    let tip = |label: &str| {
        let h = hints.iter().find(|h| h.label == label).unwrap();
        h.tip.clone().unwrap_or_default()
    };
    assert!(
        tip("body kills 4 paths")
            .contains("`self.a@items, self.b@items, self.c@items, self.d@items`"),
        "the tip has the whole list: {hints:?}"
    );
    assert!(tip("body kills nothing").contains("kills nothing a caller can see"), "{hints:?}");
    assert_eq!(a.diags.len(), before, "a hint is not a finding");
    assert!(
        !a.diags.iter().any(|d| d.message.contains("Pile") || d.message.contains("kills")),
        "a clause wider than its body is no diagnostic"
    );
}

/// Each allocation shows where its memory goes, after the call: the label `dz placements`
/// prints, from the one analysis codegen reads (spec §14.6).
fn regions_fixture() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/regions")
}

/// What hovering `within` bytes into the `nth` (from 0) `needle` of `text` says.
fn hover_nth(
    a: &Analysis,
    f: FileId,
    text: &str,
    needle: &str,
    nth: usize,
    within: usize,
) -> String {
    let mut from = 0;
    for _ in 0..nth {
        from += text[from..].find(needle).unwrap() + needle.len();
    }
    let at = (from + text[from..].find(needle).unwrap() + within) as u32;
    ide::info_at(a, f, at).and_then(|i| i.hover).unwrap_or_default()
}

#[test]
fn hover_shows_where_each_allocation_goes() {
    let a = analyse(&regions_fixture());
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let text = a.map.get(f).text();
    // No inline hint says it: the code reads as it is written (T-0117).
    let hints = ide::inlay_hints(&a, f, Span::new(0, text.len()));
    assert!(hints.iter().all(|h| !h.label.starts_with("region:")), "{hints:?}");

    // On the variable an allocation initialises, and on the call's own name.
    let region = "**Memory:** region: `sum_squares` — freed all at once when that scope ends.";
    let skipped = "Its drop does not run: the region's release frees it.";
    for hover in [
        hover_nth(&a, f, text, "xs = List<i32>()", 0, 0),
        hover_nth(&a, f, text, "List<i32>()", 0, 1),
    ] {
        assert!(hover.contains(region), "{hover}");
        assert!(hover.contains(skipped), "{hover}");
    }
    // A type argument is not the allocation.
    let arg = hover_nth(&a, f, text, "List<i32>()", 0, 6);
    assert!(!arg.contains("**Memory:**"), "{arg}");

    // Its keys are copies, built on the heap, so the map's drop still runs.
    let counts = hover_nth(&a, f, text, "counts = HashMap", 0, 0);
    assert!(counts.contains("**Memory:** region: `distinct`"), "{counts}");
    assert!(!counts.contains(skipped), "{counts}");

    let returned = hover_nth(&a, f, text, "xs = List<i32>()", 1, 0);
    assert!(
        returned.contains("**Memory:** result: where `evens`'s caller keeps it — built in"),
        "{returned}"
    );
}

/// A function added to the regions fixture that keeps two of its by-value parameters, one
/// returned and one sent into a list it is lent, and drops a third.
const KEEPS_SOME: &str = "
fn keep_some(
    names: &mut List<String>,
    name: String,
    kept: List<i32>,
    dropped: List<i32>
) -> List<i32> in kept@home kills names@items sends name to names {
    names.push(name)
    println!(\"{}\", dropped.len())
    return kept
}
";

#[test]
fn hover_says_which_by_value_parameters_stay_in_the_call() {
    let main = Path::new("src").join("main.dz");
    let original = std::fs::read_to_string(regions_fixture().join(&main)).unwrap();
    let text = format!("{original}{KEEPS_SOME}");
    let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
    // The editor's path, which places memory only when a hover asks (T-0023).
    let a = analyse_with(&regions_fixture(), &overlay, Mode::Editor);
    assert!(!a.diags.has_errors(), "{:?}", a.diags);
    let f = main_file(&a);
    let says = |name: &str| {
        format!("`{name}`: stays in the call; what a caller passes keeps the caller's region")
    };

    // `weigh` only reads its list and drops it: on the function, at its declaration and at
    // a call, and on the parameter, where it is bound and where it is used.
    for hover in [
        hover_nth(&a, f, &text, "fn weigh(", 0, 3),
        hover_nth(&a, f, &text, "weigh(xs)", 0, 0),
        hover_nth(&a, f, &text, "fn weigh(xs", 0, 9),
        // `sum_squares` reads a list of its own the same way, first.
        hover_nth(&a, f, &text, "in xs {\n        total += x", 1, 3),
    ] {
        assert!(hover.contains(&says("xs")), "{hover}");
    }
    // Under the parameter's type and its size (T-0071), as a section of its own.
    let on_param = hover_nth(&a, f, &text, "fn weigh(xs", 0, 9);
    let head = "```dazzle\nxs: List<i32>\n```\n\nsize ";
    assert!(on_param.starts_with(head), "{on_param}");
    assert!(on_param.contains(&format!("\n\n---\n\n{}", says("xs"))), "{on_param}");

    // A function that keeps what it is given says so in its clauses, and nothing more.
    let keep_some = hover_nth(&a, f, &text, "fn keep_some", 0, 3);
    assert!(keep_some.contains(&says("dropped")), "{keep_some}");
    let added = text.find(KEEPS_SOME).unwrap();
    for kept in ["kept", "name", "names"] {
        assert!(!keep_some.contains(&says(kept)), "{keep_some}");
        let at = added + KEEPS_SOME.find(&format!("    {kept}: ")).unwrap() + 4;
        let on_kept = ide::info_at(&a, f, at as u32).and_then(|i| i.hover).unwrap_or_default();
        assert!(on_kept.starts_with(&format!("```dazzle\n{kept}: ")), "{on_kept}");
        assert!(!on_kept.contains("stays in the call"), "{on_kept}");
    }
    // A function with no parameter taken by value has nothing to say.
    let none = hover_nth(&a, f, &text, "fn sum_squares", 0, 3);
    assert!(none.starts_with("```dazzle\nfn sum_squares"), "{none}");
    assert!(!none.contains("stays in the call"), "{none}");
}

/// The line each place is on, 1-based, and its text there: what a reader of the result sees.
fn lines_of(a: &Analysis, places: &[(FileId, Span)]) -> Vec<(usize, String)> {
    let mut out: Vec<(usize, String)> = places
        .iter()
        .map(|(f, s)| {
            let text = a.map.get(*f).text();
            (text[..s.start as usize].lines().count().max(1), text[s.range()].to_owned())
        })
        .collect();
    out.sort();
    out
}

#[test]
fn implementations_of_a_trait_and_of_its_functions() {
    let (a, f) = generics();
    // A trait: its `impl`s.
    let impls = ide::implementations(&a, f, at(&a, f, "trait Describe {", 7));
    assert_eq!(lines_of(&a, &impls), [(188, "Describe".to_owned())], "{impls:?}");
    // A trait function with no default: each implementation of it.
    let weigh = ide::implementations(&a, f, at(&a, f, "fn weigh(&self, by: By)", 4));
    assert_eq!(
        lines_of(&a, &weigh),
        [(225, "weigh".to_owned()), (231, "weigh".to_owned())],
        "{weigh:?}"
    );
    // A use of a trait's function finds the same.
    let used = ide::implementations(&a, f, at(&a, f, "a.weigh(2.5)", 2));
    assert_eq!(lines_of(&a, &used), lines_of(&a, &weigh));
    // A plain function has none.
    assert!(ide::implementations(&a, f, at(&a, f, "fn largest", 4)).is_empty());
}

#[test]
fn implementations_of_a_base_and_of_its_virtual_methods() {
    let a = analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/inherit"));
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    // A struct: everything that inherits it, however far down.
    let below = ide::implementations(&a, f, at(&a, f, "pub struct Widget {", 11));
    let names: Vec<String> = lines_of(&a, &below).into_iter().map(|(_, n)| n).collect();
    assert_eq!(names, ["Panel", "Dialog"], "{below:?}");
    // A `virtual` method, with no body or with one: its overrides.
    let area = ide::implementations(&a, f, at(&a, f, "pub virtual fn area", 15));
    assert_eq!(lines_of(&a, &area), [(134, "area".to_owned()), (148, "area".to_owned())]);
    let label = ide::implementations(&a, f, at(&a, f, "pub virtual fn label", 15));
    assert_eq!(lines_of(&a, &label), [(139, "label".to_owned())]);
}

#[test]
fn call_hierarchy_in_and_out() {
    let (a, f) = generics();
    let item = ide::call_item_at(&a, f, at(&a, f, "fn largest", 4)).expect("an item");
    assert_eq!((item.name.as_str(), item.kind), ("largest", ide::CallKind::Function));

    // `on start` calls it twice; asked from a call, it is the same function.
    let incoming = ide::incoming_calls(&a, f, at(&a, f, "fn largest", 4));
    let callers: Vec<(&str, usize)> =
        incoming.iter().map(|(c, spans)| (c.name.as_str(), spans.len())).collect();
    assert_eq!(callers, [("on start", 2)], "{incoming:?}");
    assert_eq!(ide::call_item_at(&a, f, at(&a, f, "largest(3, 9)", 1)), Some(item));

    // An implementation is called through its trait: `shout`'s default calls `name`.
    let incoming = ide::incoming_calls(&a, f, at(&a, f, "fn name(&self) -> &str {", 4));
    let callers: Vec<&str> = incoming.iter().map(|(c, _)| c.name.as_str()).collect();
    assert_eq!(callers, ["Describe::shout"], "{incoming:?}");

    // `weigh_both` calls the trait's function twice: its declaration, not an `impl`'s.
    let outgoing = ide::outgoing_calls(&a, f, at(&a, f, "fn weigh_both", 4));
    let callees: Vec<(&str, usize, usize)> = outgoing
        .iter()
        .map(|(c, spans)| {
            (c.name.as_str(), lines_of(&a, &[(c.file, c.name_span)])[0].0, spans.len())
        })
        .collect();
    assert_eq!(callees, [("Weigh::weigh", 221, 2)], "{outgoing:?}");
}

#[test]
fn hover_says_nothing_of_memory_when_the_project_has_no_regions() {
    // A copy of the fixture whose manifest turns regions off.
    let dir = std::env::temp_dir().join(format!("dz_lsp_no_regions_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = std::fs::read_to_string(regions_fixture().join("dazzle.toml")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        manifest.replace(
            "[build]",
            "[build]
regions = false",
        ),
    )
    .unwrap();
    std::fs::copy(regions_fixture().join("src/main.dz"), dir.join("src/main.dz")).unwrap();

    let a = analyse(&dir);
    assert!(!a.diags.has_errors(), "the copy must check cleanly");
    let f = main_file(&a);
    let text = a.map.get(f).text().to_owned();
    let hover = hover_nth(&a, f, &text, "xs = List<i32>()", 0, 0);
    let _ = std::fs::remove_dir_all(&dir);
    assert!(hover.contains("let mut xs: List<i32>"), "{hover}");
    assert!(!hover.contains("**Memory:**"), "{hover}");
}

#[test]
fn inlay_hints_name_the_fields_of_a_positional_literal() {
    let (a, f, text) = edited(typed_above("ints.push(10)", "let hinted = Vec2{ 1.5, 2.5 }"));
    let hints = ide::inlay_hints(&a, f, dz_span::Span::new(0, text.len()));
    let field_at = |needle: &str, within: usize| {
        let at = offset_in(&text, needle, within);
        hints
            .iter()
            .find(|h| h.offset == at && h.kind == ide::HintKind::Field)
            .map(|h| h.label.clone())
    };
    assert_eq!(field_at("Vec2{ 1.5, 2.5 }", 6).as_deref(), Some("x:"), "{hints:?}");
    assert_eq!(field_at("Vec2{ 1.5, 2.5 }", 11).as_deref(), Some("y:"), "{hints:?}");
    // `Vec2{ x: 1.0, y: 2.0 }` already names them.
    assert_eq!(field_at("Vec2{ x: 1.0, y: 2.0 }", 9), None, "a named field gets no hint");
}

#[test]
fn semantic_tokens_classify_names_by_what_they_are() {
    use dz_lsp::ide::TokenClass as C;
    let (a, f) = generics();
    let text = a.map.get(f).text();
    let tokens = ide::semantic_tokens(&a, f);
    let class_at = |needle: &str, within: usize| {
        let off = offset_in(text, needle, within);
        tokens
            .iter()
            .find(|t| t.span.start <= off && off < t.span.end)
            .map(|t| (t.class, t.declaration, t.readonly))
    };
    assert_eq!(class_at("a: T, b: T) -> T", 0), Some((C::Parameter, true, false)));
    assert_eq!(class_at("return a\n    }\n    return b", 7), Some((C::Parameter, false, false)));
    assert_eq!(class_at("let mut seen", 8), Some((C::Variable, true, false)));
    assert_eq!(class_at("seen += n", 0), Some((C::Variable, false, false)));
    assert_eq!(class_at("m_len == m_cap", 0), Some((C::Property, false, false)));
    assert_eq!(class_at("ints.push(10)", 5), Some((C::Method, false, false)));
    assert_eq!(class_at("return .Less", 8), Some((C::EnumMember, false, false)));
    assert_eq!(class_at("Tracked(1)", 0), Some((C::Struct, false, false)));
    assert_eq!(class_at("SLOTS, HALF, grid", 0), Some((C::Variable, false, true)));
    assert_eq!(class_at("fn largest", 3), Some((C::Function, true, false)));
    assert_eq!(class_at("impl Ord for", 5), Some((C::Interface, false, false)));
    // What the compiler does not resolve — a builtin type — is left to the grammar.
    assert_eq!(class_at("-> i32 {", 3), None);
}

#[test]
fn members_of_std_error_hover_and_colour() {
    // `Error` is `std`'s struct (spec §9.2, T-0617), in scope with no import: `e.message`
    // is its field, a `String`.
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/failure");
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = main_file(&a);
    let hover = info(&a, f, "e.message)", 3).hover.unwrap();
    assert!(hover.contains("message: String"), "{hover}");
    let off = at(&a, f, "e.message)", 3);
    let tokens = ide::semantic_tokens(&a, f);
    let message = tokens.iter().find(|t| t.span.start <= off && off < t.span.end);
    assert_eq!(message.map(|t| t.class), Some(ide::TokenClass::Property));
}

#[test]
fn the_outline_nests_members_under_their_type() {
    let (a, f) = generics();
    let ast = &a.files.values().flatten().find(|p| p.file == f).unwrap().ast;
    let decls = ide::decls(a.map.get(f).text(), ast);
    let buffer = decls.iter().find(|d| d.name == "Buffer").unwrap();
    assert_eq!(buffer.kind, DeclKind::Struct);
    let members: Vec<&str> = buffer.children.iter().map(|c| c.name.as_str()).collect();
    for m in ["m_data", "Buffer", "push", "len", "at"] {
        assert!(members.contains(&m), "{m} missing from {members:?}");
    }
    assert!(decls.iter().any(|d| d.kind == DeclKind::Impl && d.name == "impl Ord for Score"));
}

#[test]
fn workspace_symbols_match_fuzzily_and_name_their_container() {
    let (a, _) = generics();
    let found = ide::workspace_symbols(&a, "cntdwn");
    assert!(found.iter().any(|m| m.name == "Countdown"));
    let push = ide::workspace_symbols(&a, "push");
    assert!(push.iter().any(|m| m.name == "push" && m.container.as_deref() == Some("Buffer")));
    assert!(ide::workspace_symbols(&a, "Ordering").is_empty(), "the prelude is not the project's");
}

// --- imported C and C++ names (spec §15.2) -------------------------------------------------

fn cppinterop() -> (Analysis, FileId) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cppinterop");
    let a = analyse(&root);
    let file = main_file(&a);
    (a, file)
}

#[test]
fn hover_on_an_imported_function_shows_its_signature_and_the_header_s_docs() {
    // The M7a deferral: an imported name is not written in Dazzle anywhere, so hover has no
    // source to quote. It is rebuilt from the types the checker gave it instead, and the
    // header's own comment is rendered through Doxygen (spec §15.2).
    let (a, f) = cppinterop();
    if a.diags.has_errors() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    let hover = info(&a, f, "area_of(shp", 2).hover.unwrap();
    // The signature, in Dazzle's types rather than C's.
    assert!(hover.contains("fn area_of(kind: Kind, size: i32) -> i32"), "{hover}");
    // Where it really comes from, since the file it is declared in is a C++ header.
    assert!(hover.contains("::shapes::area_of"), "{hover}");
    // The comment, with its Doxygen commands laid out.
    assert!(hover.contains("The area of a shape of the given kind."), "{hover}");
    assert!(hover.contains("**Parameters**"), "{hover}");
    assert!(hover.contains("- `kind` — which shape to measure"), "{hover}");
    assert!(hover.contains("**Returns** the area, in whole units"), "{hover}");
    assert!(hover.contains("**Note:** This is not a real geometry library."), "{hover}");
    // And none of the markup survives as markup.
    assert!(!hover.contains("@param"), "{hover}");
}

#[test]
fn hover_on_an_imported_type_shows_its_fields() {
    let (a, f) = cppinterop();
    if a.diags.has_errors() {
        return;
    }
    let hover = info(&a, f, "Point{ x: 1", 0).hover.unwrap();
    assert!(hover.contains("struct Point"), "{hover}");
    assert!(hover.contains("x: i32"), "{hover}");
}

/// T-0013: an imported name's definition is its declaration in the header it came from.
#[test]
fn definition_of_an_imported_function_is_in_its_header() {
    let (a, f) = cppinterop();
    if a.diags.has_errors() {
        return;
    }
    let found = info(&a, f, "area_of(shp", 2);
    let (file, span) = found.definition.expect("a definition");
    let path = a.map.get(file).path().to_owned();
    assert!(path.extension().is_some_and(|e| e == "hpp" || e == "h"), "{path:?}");
    assert_eq!(&a.map.get(file).text()[span.range()], "area_of", "{path:?}");
}

#[test]
fn a_module_alias_is_coloured_as_a_namespace_not_a_variable() {
    // `rl::SetTargetFPS(60)` — the head of a qualified path is a module, which has no
    // symbol of its own, so without this it reads as a variable (spec §15.2).
    let (a, f) = cppinterop();
    if a.diags.has_errors() {
        return;
    }
    let text = a.map.get(f).text().to_owned();
    let tokens = ide::semantic_tokens(&a, f);
    let head = offset_in(&text, "shp::shapes::Point{ x: 1", 0);
    let token = tokens
        .iter()
        .find(|t| t.span.start == head)
        .unwrap_or_else(|| panic!("no token at the head of the path"));
    assert_eq!(token.class, ide::TokenClass::Namespace);
    // And the C++ namespace after it is one too.
    let ns = offset_in(&text, "shapes::Point{ x: 1", 0);
    let token = tokens.iter().find(|t| t.span.start == ns).expect("no token on the namespace");
    assert_eq!(token.class, ide::TokenClass::Namespace);
}

/// Complete at the end of `typed`, appended as a new line at the end of `main` in the
/// cppinterop fixture.
fn complete_in_cppinterop(typed: &str) -> Vec<String> {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cppinterop");
    let original = std::fs::read_to_string(root.join("src").join("main.dz")).unwrap();
    // Just before the final `}` of `main`.
    let close = original.rfind('}').unwrap();
    let text = format!("{}    {typed}\n{}", &original[..close], &original[close..]);
    let offset = original[..close].len() + 4 + typed.len();
    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
    let a = analyse_with(&root, &overlay, Mode::Editor);
    let file = main_file(&a);
    ide::complete(Some((&a, file)), None, &text, offset).into_iter().map(|c| c.label).collect()
}

#[test]
fn completion_after_a_path_walks_every_segment_written_before_it() {
    // `rl::MouseButton::` — the type is in the module the path names, not in this file's
    // own scope, so completing on the last segment alone found nothing (spec §15.2).
    let variants = complete_in_cppinterop("let k = shp::shapes::Kind::");
    if variants.is_empty() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    assert!(variants.iter().any(|l| l == "Round"), "{variants:?}");
    assert!(variants.iter().any(|l| l == "Square"), "{variants:?}");

    // A C++ namespace lists what it holds, each with its own kind.
    let inside = complete_in_cppinterop("let x = shp::shapes::");
    for want in ["Point", "Kind", "area_of", "Counter", "Buffer", "geom"] {
        assert!(inside.iter().any(|l| l == want), "`{want}` missing from {inside:?}");
    }
    // And a nested one goes a segment deeper.
    let nested = complete_in_cppinterop("let y = shp::shapes::geom::");
    assert!(nested.iter().any(|l| l == "manhattan"), "{nested:?}");

    // The module itself still offers what it exports at the top level.
    let top = complete_in_cppinterop("let z = shp::");
    assert!(top.iter().any(|l| l == "shapes"), "{top:?}");
    assert!(top.iter().any(|l| l == "IntPair"), "{top:?}");
}

#[test]
fn signature_help_on_an_imported_call_names_the_parameter_being_typed() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cppinterop");
    let a = analyse(&root);
    if a.diags.has_errors() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    let f = main_file(&a);
    let text = a.map.get(f).text();
    // Inside the parentheses of `area_of(shp::shapes::Kind::Round, 5)`.
    let open = text.find("area_of(shp").unwrap() + "area_of(".len();
    let sig = ide::signature_help(&a, f, open as u32).expect("signature help on an imported call");
    assert!(sig.label.contains("fn area_of(kind: Kind, size: i32) -> i32"), "{}", sig.label);
    assert_eq!(sig.params.len(), 2, "{:?}", sig.params);
    // The first parameter is the one being typed, and it is named with its type.
    assert_eq!(sig.active, 0);
    assert_eq!(&sig.label[sig.params[0].0..sig.params[0].1], "kind: Kind");
    assert_eq!(&sig.label[sig.params[1].0..sig.params[1].1], "size: i32");
    // The header's documentation comes with it, rendered.
    assert!(sig.docs.contains("- `kind` — which shape to measure"), "{}", sig.docs);

    // After the comma it is the second.
    let comma = text[open..].find(", 5").unwrap() + open + 2;
    let sig = ide::signature_help(&a, f, comma as u32).expect("signature help after the comma");
    assert_eq!(sig.active, 1);
    // Each parameter carries its own `@param`, shown while its argument is typed.
    assert_eq!(sig.param_docs[0], "which shape to measure", "{:?}", sig.param_docs);
}

const DOCUMENTED: &str = r#"/// Put a string in at a byte offset.
/// @param at the byte to put it at: where a character starts, or the end
/// @param s the text to put in
fn insert_str_at(at: usize, s: &str) -> usize {
    return at + s.len()
}

on start() {
    let n = insert_str_at(3, "x")
    println!("{}", n)
}
"#;

/// Signature help gives each parameter the `@param` that names it, so the one being typed
/// shows what it is for (D-0171).
#[test]
fn signature_help_gives_each_parameter_its_param_line() {
    let (a, f) = program("documented", DOCUMENTED);
    assert!(!a.diags.has_errors());
    let open = DOCUMENTED.find("insert_str_at(3").unwrap() + "insert_str_at(".len();
    let sig = ide::signature_help(&a, f, open as u32).expect("signature help");
    assert_eq!(
        sig.param_docs,
        ["the byte to put it at: where a character starts, or the end", "the text to put in"]
    );
    // The whole comment is still there, laid out.
    assert!(sig.docs.starts_with("Put a string in at a byte offset."), "{}", sig.docs);
    assert!(sig.docs.contains("- `s` — the text to put in"), "{}", sig.docs);
}

/// `text` with `|` marking the cursor, and the stub offered there.
fn stub_at(text: &str) -> Option<ide::DocStub> {
    let at = text.find('|').unwrap();
    let text = text.replacen('|', "", 1);
    ide::doc_stub(&text, at)
}

/// Typing `///` above a function offers a comment with a line for each parameter and one
/// for the result, replacing the `///` (D-0171).
#[test]
fn typing_three_slashes_above_a_function_offers_its_doc_comment() {
    let stub = stub_at("///|\nfn area(w: i32, h: i32) -> i32 {\n    return w * h\n}\n").unwrap();
    assert_eq!((stub.start, stub.end), (0, 3));
    assert_eq!(stub.snippet, "/// ${1}\n/// @param w ${2}\n/// @param h ${3}\n/// @return ${4}");
    assert_eq!(ide::snippet_as_text(&stub.snippet), "///\n/// @param w\n/// @param h\n/// @return");

    // A method, indented as it is: the receiver and a `#location` default are left out,
    // and a constructor has no result.
    let method = "struct Bag {\n    n: i32 = 0\n\n    ///|\n    pub fn add(&mut self, k: i32, loc: SourceLocation = #location) {}\n\n    /// \n    pub Bag(n: i32) {}\n}\n";
    let stub = stub_at(method).unwrap();
    assert_eq!(stub.snippet, "/// ${1}\n    /// @param k ${2}");
    let ctor = "struct Bag {\n    n: i32 = 0\n\n    ///|\n    pub Bag(n: i32) {}\n}\n";
    assert_eq!(stub_at(ctor).unwrap().snippet, "/// ${1}\n    /// @param n ${2}");
}

/// Anywhere else, `///` offers nothing: above a comment already written, above a function
/// with nothing to document, with text after it, or four slashes.
#[test]
fn three_slashes_offer_nothing_where_there_is_nothing_to_stub() {
    let none = [
        "///|\n/// Already written.\nfn f(a: i32) {}\n",
        "///|\non start() {}\n",
        "///| more\nfn f(a: i32) {}\n",
        "////|\nfn f(a: i32) {}\n",
        "///|\nstruct S {}\n",
        "fn f(a: i32) -> i32 {\n    return a /|\n}\n",
    ];
    for text in none {
        assert_eq!(stub_at(text), None, "{text}");
    }
}

#[test]
fn doxygen_commands_render_as_markdown() {
    // Both spellings, the tags that carry layout, and a passthrough for everything else.
    let rendered = ide::doxygen(
        "\\brief Opens a window.\n\
         @param width  how wide\n\
         @param[out] out where it goes\n\
         @returns whether it worked\n\
         @see CloseWindow\n\
         @warning Call this once.",
    );
    assert!(rendered.starts_with("Opens a window."), "{rendered}");
    assert!(rendered.contains("- `width` — how wide"), "{rendered}");
    // `[out]` is Doxygen's bookkeeping, not part of the name.
    assert!(rendered.contains("- `out` — where it goes"), "{rendered}");
    assert!(rendered.contains("**Returns** whether it worked"), "{rendered}");
    assert!(rendered.contains("**See:** CloseWindow"), "{rendered}");
    assert!(rendered.contains("**Warning:** Call this once."), "{rendered}");

    // A comment with no commands is passed through exactly.
    assert_eq!(ide::doxygen("Just prose.\n\nTwo paragraphs."), "Just prose.\n\nTwo paragraphs.");

    // A continuation line belongs to the parameter above it.
    let wrapped = ide::doxygen("@param n the count\n  of things");
    assert!(wrapped.contains("- `n` — the count of things"), "{wrapped}");
}

#[test]
fn formatting_refuses_broken_source_and_is_idempotent() {
    let path = Path::new("t.dz");
    assert!(ide::format(&ide::parse(path, "on start( {")).is_none());
    let (a, f) = generics();
    let once = ide::format(&ide::parse(path, a.map.get(f).text())).unwrap();
    let twice = ide::format(&ide::parse(path, &once)).unwrap();
    assert_eq!(once, twice);
}

// --- what a manifest names (spec §3.2, §17.4) ----------------------------------------------

fn opened_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/workspace/opened")
}

/// Complete at the end of `typed`, added as a line at the end of `noise` in the `opened`
/// fixture's `clean.dz`.
fn complete_in_opened(typed: &str) -> ide::CompletionSet {
    let root = opened_root();
    let original = std::fs::read_to_string(root.join("src").join("clean.dz")).unwrap();
    let close = original.rfind('}').unwrap();
    let text = format!("{}    {typed}\n{}", &original[..close], &original[close..]);
    let offset = original[..close].len() + 4 + typed.len();
    let clean = Path::new("src").join("clean.dz");
    let overlay = |p: &Path| p.ends_with(&clean).then(|| text.clone());
    let a = analyse_with(&root, &overlay, Mode::Editor);
    let file = a.map.iter().find(|f| f.path().ends_with("clean.dz")).expect("clean.dz").id();
    ide::completion(Some((&a, file)), None, &text, offset)
}

#[test]
fn completion_offers_what_opened_dependencies_export_bare() {
    let set = complete_in_opened("let g = gra");
    let gravity = set.items.iter().find(|c| c.label == "gravity").expect("phys's gravity, bare");
    assert_eq!(gravity.insert, None, "an opened dependency's name is written as it is");
    // `[names]`, a `via` key opened, and the standard library, all bare too.
    let labels = labels(&complete_in_opened("let x = ").items).join(" ");
    for want in ["Color", "Meters", "String", "Body", "phys", "audio"] {
        assert!(labels.split(' ').any(|l| l == want), "`{want}` missing from {labels}");
    }
}

#[test]
fn completion_writes_a_name_of_a_dependency_that_is_not_opened_with_its_key() {
    let set = complete_in_opened("let n = pla");
    let play = set.items.iter().find(|c| c.label == "play_sound").expect("audio's play_sound");
    assert_eq!(play.insert.as_deref(), Some("audio::play_sound"));
    assert_eq!(play.source.as_deref(), Some("audio"));
    // Fuzzy, the way the editor filters: the first letter, then the rest in order.
    assert!(complete_in_opened("let n = psnd").items.iter().any(|c| c.label == "play_sound"));
    assert!(!complete_in_opened("let n = snd").items.iter().any(|c| c.label == "play_sound"));
    // Nothing typed yet: none of them, and the editor is told to ask again.
    let empty = complete_in_opened("let n = ");
    assert!(empty.incomplete);
    assert!(!empty.items.iter().any(|c| c.source.is_some()), "a prefix narrows them first");
}

#[test]
fn completion_offers_a_shared_name_only_with_each_key() {
    // `Vec3` is exported by std, geo and phys, all opened: bare it is DZ0310.
    let set = complete_in_opened("let v = Vec");
    let vec3: Vec<Option<&str>> =
        set.items.iter().filter(|c| c.label == "Vec3").map(|c| c.insert.as_deref()).collect();
    assert!(!vec3.contains(&None), "a bare `Vec3` would not compile: {vec3:?}");
    for want in ["std::Vec3", "geo::Vec3", "phys::Vec3"] {
        assert!(vec3.contains(&Some(want)), "`{want}` missing from {vec3:?}");
    }
}

#[test]
fn completion_after_a_key_walks_public_dependencies() {
    let labels: Vec<String> =
        complete_in_opened("let m = phys::").items.into_iter().map(|c| c.label).collect();
    assert!(labels.iter().any(|l| l == "fall"), "{labels:?}");
    assert!(labels.iter().any(|l| l == "units"), "a public dependency is offered: {labels:?}");
    let inner: Vec<String> =
        complete_in_opened("let m = phys::units::").items.into_iter().map(|c| c.label).collect();
    assert!(inner.iter().any(|l| l == "Meters"), "{inner:?}");
}

#[test]
fn a_manifest_links_its_dependencies() {
    let root = opened_root();
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let links = ide::manifest_links(&a, &root.join("dazzle.toml"));
    let text = std::fs::read_to_string(root.join("dazzle.toml")).unwrap();
    let geo = links
        .iter()
        .find(|(_, span, _, _)| &text[span.range()] == "\"libs/geo\"")
        .expect("a link on geo's path");
    assert!(geo.2.ends_with(Path::new("geo").join("dazzle.toml")), "{:?}", geo.2);
    // `std` is carried by the compiler and has no manifest to open.
    assert!(!links.iter().any(|(_, span, _, _)| &text[span.range()] == "std"));
}

/// A dependency key has no declaration, but going to it opens what it names: a project's
/// manifest, through public dependencies too (spec §3.2, §17.4).
#[test]
fn definition_of_a_dependency_key_is_its_manifest() {
    let root = opened_root();
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let f = a.map.iter().find(|s| s.path().ends_with("clean.dz")).expect("clean.dz").id();
    for (needle, within, manifest_dir) in [
        ("phys::fall(t)", 0, "phys"),
        ("phys::units::Meters", 6, "units"),
        ("audio::play", 0, "audio"),
    ] {
        let i = info(&a, f, needle, within);
        let (file, _) = i.definition.unwrap_or_else(|| panic!("no definition at `{needle}`"));
        let path = a.map.get(file).path();
        assert!(
            path.ends_with(Path::new(manifest_dir).join("dazzle.toml")),
            "`{needle}` → {path:?}"
        );
        assert!(i.hover.unwrap().starts_with("**dependency**"), "at `{needle}`");
    }
    // The standard library has no file to open, but still says what the key is.
    let i = info(&a, f, "std::PI", 0);
    assert!(i.definition.is_none());
    assert!(i.hover.unwrap().contains("the standard library"));
}

/// A `cpp` dependency's key goes to its header (spec §15.1, §17.4).
#[test]
fn definition_of_a_cpp_dependency_key_is_its_header() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop");
    let a = analyse(&root);
    if a.diags.has_errors() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    let f = main_file(&a);
    let i = info(&a, f, "mini::", 0);
    let (file, _) = i.definition.expect("a definition for `mini`");
    assert!(a.map.get(file).path().ends_with("mini.h"), "{:?}", a.map.get(file).path());
    assert!(i.hover.unwrap().contains("`mini.h`"));
}

/// A header's name for a number says which number it is here, on hover and in completion
/// (spec §15.2, D-0239).
#[test]
fn a_c_number_s_name_says_what_it_is() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop");
    let a = analyse(&root);
    if a.diags.has_errors() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    let f = main_file(&a);
    let i = info(&a, f, "mini::MiniOffset", "mini::".len());
    let (file, _) = i.definition.expect("a definition for `MiniOffset`");
    assert!(a.map.get(file).path().ends_with("mini.h"));
    let hover = i.hover.unwrap();
    // Which of the two is the target's own.
    let shown = ["type MiniOffset = i32", "type MiniOffset = i64"];
    assert!(shown.iter().any(|s| hover.contains(s)), "{hover}");
    assert!(hover.contains("A name for a number"), "{hover}");
    let text = a.map.get(f).text();
    let at = offset_in(text, "mini::MiniOffset", "mini::Mini".len());
    let found = ide::complete(Some((&a, f)), None, text, at as usize);
    let c = found.iter().find(|c| c.label == "MiniOffset").expect("`MiniOffset` is offered");
    assert!(matches!(c.kind, ide::CompletionKind::Type), "{:?}", c.kind);
}

/// Append a declaration to the fixture's buffer, and give back the analysis and the text.
fn with_appended(extra: &str) -> (Analysis, FileId, String) {
    let extra = extra.to_owned();
    edited(move |text| format!("{text}\n{extra}"))
}

/// Apply a fix's edits to `text`, rightmost first so earlier offsets stay valid.
fn apply(text: &str, fix: &dz_diag::Fix) -> String {
    let mut edits: Vec<_> = fix.edits.iter().collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.span.start));
    let mut out = text.to_owned();
    for e in edits {
        out.replace_range(e.span.start as usize..e.span.end as usize, &e.text);
    }
    out
}

/// A `switch` missing arms offers to write them, and **what it writes type-checks** — the
/// property that matters, since an editor applies a fix without the user reading it.
#[test]
fn a_non_exhaustive_switch_offers_the_missing_arms() {
    let source = "enum Colour {\n    Red\n    Green\n    Blue\n}\n\n\
                  fn pick(c: Colour) {\n    switch c {\n        case Red {}\n    }\n}\n";
    let (a, file, text) = with_appended(source);

    let switch = text.find("switch c").expect("the switch");
    let fixes = ide::code_actions(&a, file, Span::new(switch, switch));
    let fix = match fixes.as_slice() {
        [one] => one,
        other => panic!("expected exactly one fix, got {}", other.len()),
    };
    assert_eq!(fix.title, "add the missing arms");

    let fixed = apply(&text, fix);
    let tail = fixed[fixed.find("enum Colour").unwrap()..].to_owned();
    assert!(fixed.contains("case Green {}") && fixed.contains("case Blue {}"), "{tail}");
    // Indented one step past the `switch`, which is itself indented inside `pick`.
    assert!(fixed.contains("\n        case Green {}\n"), "wrong indent:\n{tail}");

    // The real assertion: re-analysing the fixed buffer is clean.
    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| fixed.clone());
    let after = analyse_with(&root(), &overlay, Mode::Editor);
    let codes: Vec<&str> = after.diags.iter().filter_map(|d| d.code).collect();
    assert!(
        !codes.contains(&dz_diag::codes::NON_EXHAUSTIVE_SWITCH),
        "the fix left the switch non-exhaustive: {codes:?}"
    );
    assert!(!after.diags.has_errors(), "{}", dz_diag::render_to_string(&after.map, &after.diags));
}

/// A union variant carrying a payload needs a binding, and the arm written for it uses `_`
/// so the fix does not trade one diagnostic for an unused-variable warning.
#[test]
fn a_fixed_union_switch_binds_its_payload_with_a_wildcard() {
    let source = "union Shot {\n    Hit { at: i32 }\n    Miss {}\n}\n\n\
                  fn score(s: &Shot) {\n    switch s {\n    }\n}\n";
    let (a, file, text) = with_appended(source);

    let switch = text.find("switch s").expect("the switch");
    let fixes = ide::code_actions(&a, file, Span::new(switch, switch));
    let fix = fixes.first().expect("a fix");
    let fixed = apply(&text, fix);
    let tail = &fixed[fixed.find("union Shot").unwrap()..];
    assert!(fixed.contains("case Hit(_) {}"), "payload arm:\n{tail}");
    assert!(fixed.contains("case Miss {}"), "payload-less arm:\n{tail}");

    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| fixed.clone());
    let after = analyse_with(&root(), &overlay, Mode::Editor);
    assert!(!after.diags.has_errors(), "{}", dz_diag::render_to_string(&after.map, &after.diags));
}

/// An `impl` missing a method offers to write it, with the signature the trait asks for —
/// one fix per missing method, so they can be taken one at a time.
#[test]
fn an_incomplete_impl_offers_each_missing_method() {
    let source = "trait Greet {\n    fn hello(&self)\n    fn loudly(&self, times: i32)\n}\n\n\
                  struct Host {\n    pub n: i32 = 0\n}\n\n\
                  impl Greet for Host {\n}\n";
    let (a, file, text) = with_appended(source);

    let at = text.find("Greet for Host").expect("the trait name");
    let fixes = ide::code_actions(&a, file, Span::new(at, at));
    let titles: Vec<&str> = fixes.iter().map(|f| f.title.as_str()).collect();
    assert_eq!(titles, ["implement `hello`", "implement `loudly`"], "one fix per method");

    // Applying one writes that method with the declared signature, indented inside the
    // `impl`, and leaves the other still missing.
    let fixed = apply(&text, &fixes[1]);
    let tail = &fixed[fixed.find("impl Greet").unwrap()..];
    assert!(tail.contains("\n    fn loudly(&self, times: i32) {\n"), "{tail}");
    assert!(tail.contains("\n        panic!(\"not implemented\")\n"), "{tail}");

    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| fixed.clone());
    let after = analyse_with(&root(), &overlay, Mode::Editor);
    let codes: Vec<&str> = after.diags.iter().filter_map(|d| d.code).collect();
    // `loudly` is implemented now; `hello` is still reported, and nothing else broke — in
    // particular the stub is not a syntax error and its signature matches the trait's.
    assert_eq!(
        codes.iter().filter(|c| **c == dz_diag::codes::MISSING_TRAIT_MEMBER).count(),
        1,
        "{codes:?}"
    );
    assert!(!codes.contains(&dz_diag::codes::TRAIT_MEMBER_MISMATCH), "{codes:?}");
}

/// A stub for a method that returns something is `panic!("not implemented")`, which never
/// comes back (spec §9.8, T-0557): it checks clean, as a void method's stub does, and panics
/// if it is called. Pinned because the alternative, returning a default, compiles and is
/// silently wrong; a panic says where it is.
#[test]
fn a_stub_for_a_returning_method_panics_until_it_is_written() {
    let source = "trait Measure {\n    fn size(&self) -> i32\n}\n\n\
                  struct Crate2 {\n    pub n: i32 = 0\n}\n\n\
                  impl Measure for Crate2 {\n}\n";
    let (a, file, text) = with_appended(source);
    let at = text.find("Measure for Crate2").expect("the trait name");
    let fixes = ide::code_actions(&a, file, Span::new(at, at));
    let fixed = apply(&text, fixes.first().expect("a fix"));
    assert!(fixed.contains("fn size(&self) -> i32 {"), "{fixed}");

    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| fixed.clone());
    let after = analyse_with(&root(), &overlay, Mode::Editor);
    let codes: Vec<&str> = after.diags.iter().filter_map(|d| d.code).collect();
    assert!(!codes.contains(&dz_diag::codes::MISSING_TRAIT_MEMBER), "{codes:?}");
    assert!(!codes.contains(&dz_diag::codes::MISSING_RETURN), "{codes:?}");
    assert!(fixed.contains("panic!(\"not implemented\")"), "{fixed}");
}

/// A cursor nowhere near a fixable diagnostic is offered nothing.
#[test]
fn code_actions_are_offered_only_where_the_diagnostic_is() {
    let source = "enum Tone {\n    Warm\n    Cool\n}\n\n\
                  fn tint(t: Tone) {\n    switch t {\n    }\n}\n";
    let (a, file, text) = with_appended(source);
    assert!(ide::code_actions(&a, file, Span::new(0, 0)).is_empty(), "offered at the file start");
    // On the `switch` itself, it is offered.
    let switch = text.find("switch t").expect("the switch");
    assert_eq!(ide::code_actions(&a, file, Span::new(switch, switch)).len(), 1);
}

/// Ctrl+click on a recipe's header opens the file the include search found — and so does
/// the `cpp = "…"` naming the recipe (spec §15.1, §17.4).
#[test]
fn a_manifest_links_a_recipe_header_to_the_header() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop");
    let a = analyse(&root);
    if a.diags.has_errors() {
        eprintln!("skipping: the fixture needs libclang");
        return;
    }
    let links = ide::manifest_links(&a, &root.join("dazzle.toml"));
    let text = std::fs::read_to_string(root.join("dazzle.toml")).unwrap();
    for written in ["\"mini.h\"", "\"mini\""] {
        let (_, _, target, _) = links
            .iter()
            .find(|(_, span, _, _)| &text[span.range()] == written)
            .unwrap_or_else(|| panic!("no link on {written}"));
        assert!(target.ends_with("mini.h") && target.is_file(), "{written} → {target:?}");
    }
}

/// T-0024: two modules each declaring a `Vec2` and implementing a trait of their own for it.
/// A value of one offers its own implementation's methods, not the other's, since the
/// implementations are matched by the type the checker resolved, not by its name.
#[test]
fn same_named_types_in_two_modules_keep_their_methods_apart() {
    let dir = std::env::temp_dir().join(format!("dz_ide_vec2_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lib = |trait_name: &str, method: &str| {
        format!(
            "pub struct Vec2 {{\n    pub x: i32 = 0\n}}\n\npub trait {trait_name} {{\n    fn {method}(&self) -> i32\n}}\n\n\
             impl {trait_name} for Vec2 {{\n    fn {method}(&self) -> i32 {{\n        return x\n    }}\n}}\n"
        )
    };
    let app = "on start() {\n    let v = engine::Vec2{}\n    let w = ui::Vec2{}\n    println!(\"{} {}\", v.spin(), w.paint())\n}\n";
    for (sub, toml, src) in [
        (
            "app",
            "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             engine = { path = \"../engine\" }\nui = { path = \"../ui\" }\nstd = { open = true }\n\n\
             [build]\noutput = \"executable\"\n",
            app.to_owned(),
        ),
        (
            "engine",
            "[module]\nname = \"engine\"\nsources = [\"src/**/*.dz\"]\n\n[build]\noutput = \"static-lib\"\n",
            lib("Spin", "spin"),
        ),
        (
            "ui",
            "[module]\nname = \"ui\"\nsources = [\"src/**/*.dz\"]\n\n[build]\noutput = \"static-lib\"\n",
            lib("Paint", "paint"),
        ),
    ] {
        std::fs::create_dir_all(dir.join(sub).join("src")).unwrap();
        std::fs::write(dir.join(sub).join("dazzle.toml"), toml).unwrap();
        std::fs::write(dir.join(sub).join("src/main.dz"), src).unwrap();
    }
    let root = dir.join("app");
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));

    // `v.` and `w.` typed on a new last line of `main`.
    for (typed, want, not) in [("v.", "spin", "paint"), ("w.", "paint", "spin")] {
        let close = app.rfind('}').unwrap();
        let text = format!("{}    {typed}\n{}", &app[..close], &app[close..]);
        let offset = close + 4 + typed.len();
        // Every module's file is `src/main.dz`: only the app's is being edited.
        let main = Path::new("app").join("src").join("main.dz");
        let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
        let a = analyse_with(&root, &overlay, Mode::Editor);
        let file =
            a.map.iter().find(|f| f.path().ends_with(&main)).expect("the app's main.dz").id();
        let got: Vec<String> = ide::complete(Some((&a, file)), None, &text, offset)
            .into_iter()
            .map(|c| c.label)
            .collect();
        assert!(got.iter().any(|l| l == want), "{typed} offers no `{want}`: {got:?}");
        assert!(!got.iter().any(|l| l == not), "{typed} offers the other Vec2's `{not}`: {got:?}");
    }
}

/// A struct's methods written in an `impl` block in another file of its module (spec §7.3,
/// D-0139): a call leads to the method in that file, and each file's outline has what is
/// written in it, the struct's body in one and the block in the other.
#[test]
fn a_method_in_an_impl_block_is_found_in_its_own_file() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/impl_blocks");
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let file = |name: &str| a.map.iter().find(|f| f.path().ends_with(name)).expect(name).id();
    let (main, world, rules) = (file("main.dz"), file("world.dz"), file("rules.dz"));

    let found = info(&a, main, "w.tick()", 3);
    let (at_file, span) = found.definition.expect("a definition");
    assert_eq!(at_file, rules, "`tick` is written in rules.dz");
    assert_eq!(&a.map.get(rules).text()[span.range()], "tick");
    // A method of the struct's body still leads there.
    let (at_file, _) = info(&a, main, "w.turn()", 3).definition.expect("a definition");
    assert_eq!(at_file, world);

    let outline = |f: FileId| {
        let ast = &a.files.values().flatten().find(|p| p.file == f).unwrap().ast;
        ide::decls(a.map.get(f).text(), ast)
    };
    let names = |d: &ide::Decl| d.children.iter().map(|c| c.name.clone()).collect::<Vec<_>>();
    let body = outline(world).into_iter().find(|d| d.name == "World").unwrap();
    assert_eq!(names(&body), ["m_turn", "m_log", "turn"], "the body, without the block's copies");
    let block = outline(rules).into_iter().find(|d| d.kind == DeclKind::Impl).unwrap();
    assert_eq!(names(&block), ["new_game", "tick", "last"]);
}

/// An enum's method is found in the block it is written in, called on a value or through the enum
/// (spec §7.4, D-0280).
#[test]
fn a_method_of_an_enum_is_found_in_its_block() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/enum_methods");
    let a = analyse(&root);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly");
    let file = |name: &str| a.map.iter().find(|f| f.path().ends_with(name)).expect(name).id();
    let main = file("main.dz");
    for (at, name) in [("d.is_north()", "is_north"), ("Dir::first()", "first")] {
        let (found, span) = info(&a, main, at, at.find(name).unwrap() + 1)
            .definition
            .unwrap_or_else(|| panic!("no definition of {at}"));
        assert_ne!(found, main);
        assert_eq!(&a.map.get(found).text()[span.range()], name);
    }
}

/// Hovering a name an imported header has and the import left out says why, as its error
/// does (T-0015). `Tally::stats` returns a class nested in `Tally`, which is not imported.
#[test]
fn hover_on_a_left_out_member_says_why() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cppinterop");
    let original = std::fs::read_to_string(dir.join("src").join("main.dz")).unwrap();
    let text = original.replace("    tally.bump()\n", "    tally.bump()\n    tally.stats()\n");
    assert_ne!(text, original, "the fixture no longer calls `tally.bump()`");
    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| text.clone());
    let a = analyse_with(&dir, &overlay, Mode::Editor);
    let file = main_file(&a);
    let hover = info(&a, file, "tally.stats()", 7).hover.unwrap_or_default();
    assert!(
        hover.starts_with("`stats` is in the header, but was left out of the import: it uses"),
        "{hover}"
    );
}

// --- where a value is in memory (T-0071, T-0605) ----------------------------------------

/// `src` as the one file of a project of its own, which must check cleanly. A folder for each
/// call, not each name: tests sharing a fixture run at once, and one removing `src/` while
/// another wrote into it failed the second with "No such file or directory" (T-0666).
fn program(name: &str, src: &str) -> (Analysis, FileId) {
    static CALLS: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let call = CALLS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dz_ide_{name}_{}_{call}", std::process::id()));
    let _ = std::fs::remove_dir_all(dir.join("src"));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    std::fs::write(dir.join("src/main.dz"), src).unwrap();
    let a = analyse(&dir);
    assert!(!a.diags.has_errors(), "the fixture must check cleanly: {:?}", a.diags);
    let file = main_file(&a);
    (a, file)
}

/// A program with a struct, a trait, a reference to it, an `own` field and a generic instance.
fn laid_out() -> (Analysis, FileId) {
    program("sizes", SIZES)
}

const SIZES: &str = "trait Drawable {\n    fn draw(&self) -> i32\n}\n\nstruct Sprite {\n    pub id: u8\n    pub pos: i64\n    pub tag: u16\n}\n\nimpl Drawable for Sprite {\n    fn draw(&self) -> i32 {\n        return id as i32\n    }\n}\n\nstruct Owner {\n    pub n: i32\n    m_held: own ^mut i32 = null\n}\n\nimpl Drop for Owner {\n    fn drop(&mut self) {}\n}\n\nfn measure(shape: &Drawable, sprite: &Sprite) -> i32 {\n    return shape.draw() + sprite.draw()\n}\n\non start() {\n    let s = Sprite{ id: 1, pos: 2, tag: 3 }\n    let bytes = List<u8>()\n    let o = Owner{ n: 4 }\n    println!(\"{} {} {}\", measure(&s, &s), bytes.len(), o.n)\n}\n";

#[test]
fn hover_on_a_struct_shows_its_size_and_a_field_its_offset() {
    let (a, f) = laid_out();
    let hover = info(&a, f, "struct Sprite", 8).hover.unwrap();
    assert!(hover.contains("size 24, align 8"), "{hover}");
    let hover = info(&a, f, "pub pos", 5).hover.unwrap();
    assert!(hover.contains("offset 8, size 8"), "{hover}");
    let hover = info(&a, f, "pub tag", 5).hover.unwrap();
    assert!(hover.contains("offset 16, size 2"), "{hover}");
}

/// A generic type has a size only as an instance: the local holding one says it.
#[test]
fn hover_on_a_local_shows_the_size_of_its_instance() {
    let (a, f) = laid_out();
    let hover = info(&a, f, "bytes = List", 0).hover.unwrap();
    assert!(hover.contains("let bytes: List<u8>"), "{hover}");
    assert!(hover.contains("size "), "{hover}");
}

#[test]
fn hover_on_a_reference_to_a_trait_says_it_is_two_words() {
    let (a, f) = laid_out();
    let hover = info(&a, f, "shape: &Drawable", 0).hover.unwrap();
    assert!(hover.contains("two words: the value's address and its trait's table"), "{hover}");
    assert!(hover.contains("size 16, align 8"), "{hover}");
    let hover = info(&a, f, "sprite: &Sprite", 0).hover.unwrap();
    assert!(!hover.contains("two words"), "{hover}");
    assert!(hover.contains("size 8, align 8"), "{hover}");
}

#[test]
fn hover_on_an_own_field_says_its_struct_owns_what_it_points_at() {
    let (a, f) = laid_out();
    let hover = info(&a, f, "m_held: own", 0).hover.unwrap();
    assert!(hover.contains("own: one pointer, and `Owner` owns what it points at"), "{hover}");
    assert!(hover.contains("offset 8, size 8"), "{hover}");
}

// --- what dies where (T-0022) ---------------------------------------------------------------

const DROPS: &str = "struct Res {
    pub n: i32
}

impl Drop for Res {
    fn drop(&mut self) {}
}

fn consume(r: Res) -> i32 {
    return r.n
}

fn discard(r: Res) {
    println!(\"{}\", r.n)
} // discard

fn load(flag: bool) -> i32 {
    let tex = Res{ n: 1 }
    let count = 2
    let snd = Res{ n: 3 }
    let taken = Res{ n: 4 }
    let total = consume(taken)
    defer println!(\"done\")
    let maybe = Res{ n: 5 }
    if flag {
        let inner = Res{ n: 6 }
        consume(maybe)
        println!(\"{}\", inner.n)
    } // inner
    return total + count + tex.n + snd.n
} // load

fn make() -> Res {
    let r = Res{ n: 7 }
    return r
} // make

fn walk(xs: List<Res>) {
    let mut sum = 0
    for &x in xs {
        let copy = Res{ n: x.n }
        sum += copy.n
    } // pass
    println!(\"{}\", sum)
} // walk

on start() {
    println!(\"{} {} \", load(true), make().n)
    discard(Res{ n: 9 })
    let mut xs = List<Res>()
    xs.push(Res{ n: 8 })
    walk(xs)
} // main
";

fn drop_hint(a: &Analysis, f: FileId, end: &str) -> Option<ide::Hint> {
    let text = a.map.get(f).text();
    let at = offset_in(text, &format!("}} // {end}"), 1);
    ide::inlay_hints(a, f, dz_span::Span::new(0, text.len()))
        .into_iter()
        .find(|h| h.offset == at && h.kind == ide::HintKind::Drop)
}

#[test]
fn drop_hints_say_what_dies_at_a_blocks_end_last_first() {
    let (a, f) = program("drops", DROPS);
    // `inner` is the `if` block's own; what it took of the function's is not its to drop.
    let inner = drop_hint(&a, f, "inner").expect("a hint after the `if`'s block");
    assert_eq!(inner.label, "drop inner");
    // `load` ends in a `return`, which drops there, so its `}` says nothing.
    assert!(drop_hint(&a, f, "load").is_none());
    // A parameter by value is the function's to drop.
    assert_eq!(drop_hint(&a, f, "discard").unwrap().label, "drop r");
    // What a `return` hands on is not dropped, and the rest is dropped at the `return`.
    assert!(drop_hint(&a, f, "make").is_none());
    // What a pass declares dies at the end of each pass, the list at the function's end.
    assert_eq!(drop_hint(&a, f, "pass").unwrap().label, "drop copy");
    assert_eq!(drop_hint(&a, f, "walk").unwrap().label, "drop xs");
    // Moved on every path, by `walk(xs)`.
    assert!(drop_hint(&a, f, "main").is_none());
}

/// Where a function falls off its end, what was taken on some path is shown with a `?`,
/// and the tip says why.
#[test]
fn drop_hints_mark_what_a_move_may_have_taken() {
    let text = DROPS.replace(
        "    return total + count + tex.n + snd.n\n} // load",
        "    println!(\"{}\", total + count + tex.n + snd.n)\n    return 0\n}\n\nfn falls(flag: bool) {\n    let tex = Res{ n: 1 }\n    let taken = Res{ n: 4 }\n    consume(taken)\n    defer println!(\"done\")\n    let maybe = Res{ n: 5 }\n    if flag {\n        consume(maybe)\n    }\n    println!(\"{}\", tex.n)\n} // falls",
    );
    assert_ne!(text, DROPS);
    let (a, f) = program("drops_maybe", &text);
    let hint = drop_hint(&a, f, "falls").expect("a hint after `falls`");
    assert_eq!(hint.label, "drop maybe?, defer, tex");
    assert!(hint.tip.unwrap().contains("`maybe` may have been moved"));
}

/// The editor's setting turns them off.
#[test]
fn drop_hints_can_be_turned_off() {
    let (a, f) = program("drops_off", DROPS);
    let text = a.map.get(f).text();
    let shown = ide::HintsShown { drops: false };
    let mut cache = Default::default();
    let hints = ide::inlay_hints_shown(&a, f, dz_span::Span::new(0, text.len()), &mut cache, shown);
    assert!(hints.iter().all(|h| h.kind != ide::HintKind::Drop), "{hints:?}");
}

/// Colouring a file asks what every name in it is, so what one name costs must not grow with
/// the file (T-0860): it took ten times as long a name in ten times the file.
#[test]
fn colouring_a_long_file_takes_as_long_a_name() {
    let mut a_name = Vec::new();
    for n in [50, 500] {
        let mut src = String::from("on start() {}\n\n");
        for i in 0..n {
            src += &format!(
                "struct Item{i} {{\n    pub size: i32 = {i}\n\n    pub fn grown(&self, by: i32) -> i32 {{\n        \
                 return size + by\n    }}\n}}\n\nfn work{i}(items: List<Item{i}>) -> i32 {{\n    let mut total = 0\n    \
                 for &item in items {{\n        total += item.grown(total)\n    }}\n    return total\n}}\n\n"
            );
        }
        let (a, f) = program("long", &src);
        let time = || {
            let start = std::time::Instant::now();
            let names = ide::semantic_tokens(&a, f).len();
            start.elapsed().as_secs_f64() / names as f64
        };
        // The best of a few: the machine is busy with the other tests.
        a_name.push((0..5).map(|_| time()).fold(f64::MAX, f64::min));
    }
    assert!(a_name[1] < a_name[0] * 4.0, "seconds a name, short file and long: {a_name:?}");
}

const FIELDS: &str = "\
trait Show {
    fn show(&self) -> i32 {
        let mut n = 0
        #for field: Show in Self::fields {
            println!(\"{}\", field.name())
            let one: &field::Type = &self[field]
            n += one.show()
        }
        return n
    }
}

impl Show for i32 {
    fn show(&self) -> i32 {
        return self
    }
}

struct Two {
    pub a: i32
    pub b: i32
}

impl Show for Two {}

on start() {
    println!(\"{}\", Two{ a: 1, b: 2 }.show())
}
";

/// A `const` or a type declared in a function is the function's wherever it is written, a length or
/// a type included, and not the module's of the same name (D-0172, T-1483).
#[test]
fn a_body_s_own_declarations_are_renamed_whole() {
    const TEXT: &str = "
const N: usize = 3
struct Part { pub a: i32 = 1 }
enum Mode { Slow, Fast }

fn first(p: &Part) -> [N]i32 { return [p.a, 0, 0] }

on start() {
    const N: usize = 2
    struct Part { pub a: i64 = 2 }
    enum Mode { Off, On }
    let mine: [N]i32
    let part: Part = Part{}
    let many: Part? = none
    let mode: Mode = Mode::On
    println!(\"{} {} {} {}\", mine.len, part.a, many == none, mode == Mode::Off)
}
";
    let (a, f) = program("body_declarations", TEXT);
    let named = |needle: &str, nth: usize, count: usize| {
        let spans = ide::rename(&a, f, at(&a, f, needle, 0) + nth as u32, "Fresh").unwrap();
        assert_eq!(spans.len(), count, "{needle}: {spans:?}");
    };
    named("N: usize = 3", 0, 2);
    named("N: usize = 2", 0, 2);
    named("[N]i32\n    let part", 1, 2);
    named("Part { pub a: i32", 0, 2);
    named("Part { pub a: i64", 0, 4);
    named("Part? =", 0, 4);
    named("Mode { Slow", 0, 1);
    named("Mode { Off", 0, 4);
    named("Mode::On", 0, 4);
    named("On }", 0, 2);
}

/// The field a `#for` names: its hover says what the block may do with it, and every spelling
/// of it is one name to go to and to rename (spec §13.6).
#[test]
fn a_field_loop_s_field_is_a_name() {
    let (a, f) = program("field_for", FIELDS);
    let declared = at(&a, f, "field: Show", 0);
    let uses = ["field: Show", "field.name()", "field::Type", "field]"];
    for u in uses {
        let i = info(&a, f, u, 0);
        assert_eq!(i.definition.map(|(_, s)| s.start), Some(declared), "{u}");
        let hover = i.hover.unwrap();
        assert!(hover.contains("#for field: Show in Self::fields"), "{hover}");
        let places = ide::rename(&a, f, at(&a, f, u, 0), "part").unwrap();
        assert_eq!(places.len(), uses.len(), "{u}: {places:?}");
    }
    // The type of what is read through it is the field's.
    let one = info(&a, f, "one:", 0).hover.unwrap();
    assert!(one.contains("&field::Type"), "{one}");
}

#[test]
fn completion_knows_a_field_loop() {
    let labels = |typed: &str| -> Vec<String> {
        let text =
            FIELDS.replacen("            n += one.show()\n", &format!("            {typed}\n"), 1);
        let line = format!("            {typed}\n");
        let offset = text.find(&line).unwrap() + line.len() - 1;
        let (a, f) = program("field_for_complete", FIELDS);
        ide::complete(None, Some((&a, f)), &text, offset).into_iter().map(|c| c.label).collect()
    };
    assert_eq!(labels("field."), ["name"]);
    assert!(labels("let q: field::").contains(&"Type".to_owned()));
    assert!(labels("fiel").contains(&"field".to_owned()));
    assert!(labels("#for g in Self::").contains(&"fields".to_owned()));
    assert!(!labels("let q = Self::").contains(&"fields".to_owned()));
    // What the loop's bound gives, on the field itself.
    assert!(labels("#").contains(&"for".to_owned()));
}

/// A `switch` on a C type with a tag offers the members its recipe names, and `other` (spec
/// §15.2, D-0237).
#[test]
fn completion_offers_a_tagged_c_union_s_members() {
    let a =
        analyse(&PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/c_tagged_union"));
    if a.diags.iter().any(|d| d.code == Some(dz_diag::codes::CPP_UNAVAILABLE)) {
        return; // no libclang here
    }
    let f = main_file(&a);
    let text = a.map.get(f).text().replacen("        case motion(m) {", "        case \n    {", 1);
    let offset = text.find("        case \n").unwrap() + "        case ".len();
    let got = ide::complete(None, Some((&a, f)), &text, offset);
    let labels: Vec<&str> = got.iter().map(|c| c.label.as_str()).collect();
    assert_eq!(labels, ["motion", "other"]);
}
