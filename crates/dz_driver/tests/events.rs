//! What is wrong with a library's events, or with the program that handles them (spec §3.1,
//! T-1581): one error for each mistake, that says what to write and never speaks of the traits
//! events are made of.

use std::path::{Path, PathBuf};

use dz_diag::codes;

const WIN: &str = "pub struct Event {
    pub key: i32
}

pub events<T> {
    input(state: &mut T, ev: &Event) {}
    frame(state: &mut T) -> Flow
}

on tick<T>(state: &mut T) -> Flow {
    input(state, &Event{ key: 1 })
    return frame(state)
}
";

const TERM: &str = "pub events<T> {
    line(state: &mut T, text: &str) -> Flow
}

on tick<T>(state: &mut T) -> Flow {
    return line(state, \"a\")
}
";

const START: &str = "struct Game {
    pub n: i32 = 0
}

on start() -> Game {
    return Game{}
}

";

const FRAME: &str = "on win::frame(game: &mut Game) -> Flow {
    game.n = 1
    return .Stop
}
";

fn module(dir: &Path, name: &str, deps: &str, text: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = format!(
        "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = {{ open = true }}\n{deps}"
    );
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
}

/// The errors of `main`, a program that uses the libraries `win` and `term`; `with` takes the
/// place of `win`'s text.
fn errors(name: &str, with: &str, main: &str) -> Vec<(String, String)> {
    let dir = std::env::temp_dir().join(format!("dz-events-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    module(&dir.join("win"), "win", "", with);
    module(&dir.join("term"), "term", "", TERM);
    let deps = "win = { path = \"../win\" }\nterm = { path = \"../term\" }\n";
    let root: PathBuf = dir.join("game");
    module(&root, "game", deps, main);
    let a = dz_driver::analyse(&root);
    let said = a
        .diags
        .iter()
        .filter(|d| d.severity == dz_diag::Severity::Error)
        .map(|d| {
            let mut one = dz_diag::Diagnostics::default();
            one.push(d.clone());
            (d.code.unwrap_or_default().to_owned(), dz_diag::render_to_string(&a.map, &one))
        })
        .collect();
    let _ = std::fs::remove_dir_all(&dir);
    said
}

#[track_caller]
fn says(name: &str, with: &str, main: &str, code: &str, words: &[&str]) {
    let said = errors(name, with, main);
    let all: Vec<&str> = said.iter().map(|(_, text)| text.as_str()).collect();
    let all = all.join("\n");
    assert_eq!(said.len(), 1, "{name}: one mistake, one error:\n{all}");
    assert_eq!(said[0].0, code, "{name}:\n{all}");
    for w in words {
        assert!(all.contains(w), "{name}: `{w}` is not in:\n{all}");
    }
    assert!(!all.contains("trait") && !all.contains("on frame<"), "{name}:\n{all}");
}

#[test]
fn the_program_and_its_libraries_check() {
    let line =
        "on term::line(game: &mut Game, text: &str) -> Flow {\n    println!(\"{}\", text)\n    \
                game.n = 2\n    return .Stop\n}\n";
    let own = "on tick(game: &mut Game) -> Flow {\n    if win::tick(game) == .Stop {\n        \
               return .Stop\n    }\n    return term::tick(game)\n}\n";
    for (name, main) in [
        ("fine", format!("{START}{FRAME}")),
        ("both", format!("{START}{FRAME}{line}{own}")),
        ("one-of-two", format!("{START}{line}")),
    ] {
        assert_eq!(errors(name, WIN, &main), [], "{name}");
    }
}

#[test]
fn a_handler_of_no_event_names_the_ones_there_are() {
    let main = |head: &str| {
        format!("{START}{FRAME}on {head}(game: &mut Game) -> Flow {{\n    return .Stop\n}}\n")
    };
    let bad = codes::BAD_EVENT;
    says(
        "typo",
        WIN,
        &main("win::fram"),
        bad,
        &["`win` has no event `fram`", "did you mean `on win::frame`"],
    );
    says("none", WIN, &main("win::zzzzzz"), bad, &["it has `on win::input`, `on win::frame`"]);
    says("nolib", WIN, &main("sdl::frame"), bad, &["there is no library `sdl` here"]);
}

#[test]
fn an_event_has_one_handler_and_the_program_one_tick() {
    let bad = codes::BAD_EVENT;
    let twice = format!("{START}{FRAME}{FRAME}");
    says(
        "twice",
        WIN,
        &twice,
        bad,
        &["`on win::frame` is handled twice", "call the second from the first"],
    );
    let input = "on win::input(game: &mut Game, ev: &win::Event) {\n    game.n = ev.key\n}\n";
    let missing = format!("{START}{input}");
    says(
        "missing",
        WIN,
        &missing,
        bad,
        &["nothing handles `on win::frame`", "`on win::frame(state: &mut Game) -> Flow { … }`"],
    );
    let line = "on term::line(game: &mut Game, text: &str) -> Flow {\n    game.n = text.len() as i32\n    return .Stop\n}\n";
    let two = format!("{START}{FRAME}{line}");
    says(
        "two",
        WIN,
        &two,
        bad,
        &[
            "`win` and `term` both bring an `on tick`",
            "if win::tick(state) == .Stop {",
            "return term::tick(state)",
        ],
    );
}

#[test]
fn a_handler_is_of_the_form_its_library_calls() {
    let bad = codes::BAD_EVENT;
    let input =
        |params: &str| format!("{START}{FRAME}on win::input({params}) {{\n    game.n = 1\n}}\n");
    let form = "write `on win::input(state: &mut Game, ev: &win::Event)`";
    says("type", WIN, &input("game: &mut Game, _ev: i32"), bad, &["parameter 2 is `i32`", form]);
    says("few", WIN, &input("game: &mut Game"), bad, &["takes 1 parameter", form]);
    let frame = |head: &str| format!("{START}on win::frame{head} {{\n    return .Stop\n}}\n");
    says(
        "read-only",
        WIN,
        &frame("(_g: &Game) -> Flow"),
        bad,
        &["`on win::frame(state: &mut Game, …)`"],
    );
    says("generic", WIN, &frame("<T>(_g: &mut T) -> Flow"), bad, &["a program has one state"]);
    let none = format!("{START}on win::frame(game: &mut Game) {{\n    game.n = 1\n}}\n");
    says(
        "result",
        WIN,
        &none,
        bad,
        &["returns `void`", "write `on win::frame(state: &mut Game) -> Flow`"],
    );
    let unknown = format!(
        "{START}{FRAME}on win::input(game: &mut Game, _ev: &win::Evnt) {{\n    game.n = 1\n}}\n"
    );
    says("unknown", WIN, &unknown, codes::UNRESOLVED_NAME, &["Evnt"]);
}

#[test]
fn a_handler_is_lent_what_on_start_made() {
    let bad = codes::BAD_EVENT;
    let other = format!(
        "{START}struct Other {{\n    pub a: i32 = 0\n}}\n\non win::frame(o: &mut Other) -> Flow {{\n    \
         o.a = 1\n    return .Stop\n}}\n"
    );
    says("other", WIN, &other, bad, &["`on start` makes a `Game`, so write `state: &mut Game`"]);
    let game = "struct Game {\n    pub n: i32 = 0\n}\n\n";
    says(
        "no-start",
        WIN,
        &format!("{game}{FRAME}"),
        bad,
        &["a program with `on win::frame` has an `on start`"],
    );
    let nothing = format!("{game}on start() {{\n}}\n\n{FRAME}");
    says("no-state", WIN, &nothing, bad, &["`on start` makes none"]);
}

#[test]
fn a_library_runs_with_its_events_handled() {
    let tick =
        |call: &str| format!("{START}on tick(game: &mut Game) -> Flow {{\n    return {call}\n}}\n");
    let words = [
        "no event of `win` is handled for a `Game`",
        "write `on win::frame(state: &mut Game) -> Flow { … }`",
    ];
    says("unhandled", WIN, &tick("win::tick(game)"), codes::BAD_EVENT, &words);
}

#[test]
fn a_library_declares_its_events_in_one_form() {
    let bad = codes::BAD_EVENT;
    let main = "on start() {\n    win::here()\n}\n";
    let with = |text: &str| format!("pub fn here() {{}}\n\n{text}");
    let flow = "frame(state: &mut T) -> Flow";
    let block = format!("pub events<T> {{\n    {flow}\n}}\n");
    let tick = |head: &str, body: &str| format!("{block}\non tick{head} {{\n    {body}\n}}\n");
    says(
        "private",
        &with(&format!("events<T> {{\n    {flow}\n}}\n")),
        main,
        bad,
        &["write `pub events`"],
    );
    says(
        "no-type",
        &with("pub events {\n    frame() -> Flow\n}\n"),
        main,
        bad,
        &["write `pub events<T> { … }`"],
    );
    says(
        "no-state-first",
        &with("pub events<T> {\n    frame(n: i32) -> Flow\n}\n"),
        main,
        bad,
        &["write `frame(state: &mut T, …)`"],
    );
    let again = with(&format!("{block}\npub events<T> {{\n    other(state: &mut T)\n}}\n"));
    says("again", &again, main, bad, &["a library declares its events in one block"]);
    let gives = with(&tick("<T>(state: &mut T)", "let _f = frame(state)"));
    says("tick", &gives, main, bad, &["write `on tick<T>(state: &mut T) -> Flow`"]);
    let helper = with(&format!("{block}\n#[main_thread]\nfn go<T>(state: &mut T) -> Flow kills state {{\n    return frame(state)\n}}\n"));
    says("helper", &helper, main, bad, &["`T` may not be the state of a program", "`<T: events>`"]);
    let with_fn = with(&format!("pub events<T> {{\n    fn {flow}\n}}\n"));
    says("fn", &with_fn, main, codes::EXPECTED_TOKEN, &["an event is written without `fn`"]);
}

/// A program with a static, a handler that ends what it holds, and an `on tick` of its own.
fn clears(clause: &str, tick: &str) -> String {
    format!(
        "static NAMES: List<String> = List<String>()

struct Game {{
    pub n: i32 = 0
}}

on start() -> Game {{
    NAMES.push(String(\"one\"))
    return Game{{}}
}}

on win::frame(game: &mut Game) -> Flow{clause} {{
    NAMES.clear()
    game.n = 1
    return .Stop
}}

{tick}"
    )
}

/// `win::tick` runs the program's handlers, so what one of them ends has ended after it: a view
/// kept over the call is refused, as over a call of the handler itself (spec §3.1, §6.7).
#[test]
fn what_a_handler_ends_has_ended_after_the_tick() {
    let own = |body: &str| format!("on tick(game: &mut Game) -> Flow {{\n{body}}}\n");
    let over = own("    let first = &NAMES[0]
    let flow = win::tick(game)
    println!(\"{}\", first)
    return flow
");
    let before = own("    println!(\"{}\", NAMES[0])
    let flow = win::tick(game)
    println!(\"{}\", NAMES.len())
    return flow
");
    // The handler says so of itself, whoever ticks.
    says("unsaid", WIN, &clears("", ""), codes::KILL_NOT_DECLARED, &["needs `kills NAMES"]);
    let fine = errors("said", WIN, &clears(" kills NAMES", &before));
    assert!(fine.is_empty(), "{fine:#?}");
    let kept = clears(" kills NAMES", &over);
    says("kept", WIN, &kept, codes::USE_AFTER_KILL, &["first"]);

    // A function of the program's own says it as well, to whoever calls it.
    let through = |clause: &str| {
        let tick = own("    return go(game)\n");
        let go = "    return win::tick(game)\n";
        let text =
            format!("#[main_thread]\nfn go(game: &mut Game) -> Flow{clause} {{\n{go}}}\n\n{tick}");
        clears(" kills NAMES", &text)
    };
    says("through", WIN, &through(""), codes::KILL_NOT_DECLARED, &["NAMES"]);
    let fine = errors("through-said", WIN, &through(" kills NAMES"));
    assert!(fine.is_empty(), "{fine:#?}");

    // What is lent to the library for the length of the call.
    let shows = format!(
        "{WIN}
#[main_thread]
pub fn show<T: events>(state: &mut T, title: &str) -> Flow kills state {{
    let flow = frame(state)
    println!(\"{{}}\", title)
    return flow
}}
"
    );
    let lent = own("    return win::show(game, NAMES[0].as_str())\n");
    says("lent", &shows, &clears(" kills NAMES", &lent), codes::ALIASED_KILL, &["NAMES"]);
    let value = own("    let f: #[main_thread] fn(g: &mut Game) -> Flow kills g = win::tick\n    return f(game)\n");
    says("value", WIN, &clears(" kills NAMES", &value), codes::BAD_EVENT, &["cannot be a value"]);
}

/// A library does not know what the handlers end, which may be what its own statics hold, by a
/// function of its own: it keeps no view of one over an event.
#[test]
fn a_library_keeps_no_view_of_its_statics_over_an_event() {
    let win = "pub events<T> {
    frame(state: &mut T) -> Flow
}

pub static PICTURES: List<String> = List<String>()

#[main_thread]
pub fn forget() kills PICTURES {
    PICTURES.clear()
}

on tick<T>(state: &mut T) -> Flow {
    PICTURES.push(String(\"a\"))
    BODY
}
";
    let start = format!("{START}{FRAME}");
    let kept = "let one = &PICTURES[0]
    let flow = frame(state)
    println!(\"{}\", one)
    return flow";
    let read = "println!(\"{}\", PICTURES[0])
    return frame(state)";
    says("library", &win.replace("BODY", kept), &start, codes::USE_AFTER_KILL, &["one"]);
    let fine = errors("library-read", &win.replace("BODY", read), &start);
    assert!(fine.is_empty(), "{fine:#?}");
}
