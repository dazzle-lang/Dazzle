//! What is wrong with a library's events, or with the program that handles them (spec §3.1,
//! T-1581): one error for each mistake, that says what to write and never speaks of the traits
//! events are made of.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dz_diag::codes;

const WIN: &str = "pub struct Event {
    pub key: i32
}

pub events<T> {
    init() -> T
    input(state: &mut T, ev: &Event) {}
    frame(state: &mut T) -> Flow
}

on start<T>() -> T {
    return init<T>()
}

on tick<T>(state: &mut T) -> Flow {
    input(state, &Event{ key: 1 })
    return frame(state)
}
";

const TERM: &str = "pub events<T> {
    open() -> T
    line(state: &mut T, text: &str) -> Flow
}

on start<T>() -> T {
    return open<T>()
}

on tick<T>(state: &mut T) -> Flow {
    return line(state, \"a\")
}
";

const START: &str = "struct Game {
    pub n: i32 = 0
}

on win::init() -> Game {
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
    // Two tests may use one name at once.
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dz-events-{name}-{}-{n}", std::process::id()));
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
    for (name, main) in [
        ("fine", format!("{START}{FRAME}")),
        ("the-other", format!("{}{line}", START.replace("win::init", "term::open"))),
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
    says(
        "none",
        WIN,
        &main("win::zzzzzz"),
        bad,
        &["it has `on win::init`, `on win::input`, `on win::frame`"],
    );
    says("nolib", WIN, &main("sdl::frame"), bad, &["there is no library `sdl` here"]);
}

#[test]
fn an_event_has_one_handler_and_the_program_one_library() {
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
    let game = "struct Game {\n    pub n: i32 = 0\n}\n\n";
    says(
        "no-maker",
        WIN,
        &format!("{game}{FRAME}"),
        bad,
        &["nothing handles `on win::init`", "write `on win::init() -> Game { … }`"],
    );
    let line = "on term::line(game: &mut Game, text: &str) -> Flow {\n    game.n = text.len() as i32\n    return .Stop\n}\n";
    says(
        "two",
        WIN,
        &format!("{START}{FRAME}{line}"),
        bad,
        &[
            "events of two libraries, `win` and `term`",
            "handle one's, and call the other's functions from them",
        ],
    );
}

/// `on start` and `on tick`, or a library's events: a program is written in one of the two ways.
#[test]
fn a_program_is_on_its_own_events_or_on_a_library_s() {
    let bad = codes::BAD_EVENT;
    let game = "struct Game {\n    pub n: i32 = 0\n}\n\n";
    let start = format!("{game}on start() -> Game {{\n    return Game{{}}\n}}\n\n");
    let tick = "\non tick(game: &mut Game) -> Flow {\n    game.n = 2\n    return .Stop\n}\n";
    let words = [
        "`on start` in a program that is on the events of `win`",
        "write what it does in `on win::init`",
    ];
    says("start", WIN, &format!("{start}{FRAME}"), bad, &words);
    says("start-and-tick", WIN, &format!("{start}{FRAME}{tick}"), bad, &words);
    let words = [
        "`on tick` in a program that is on the events of `win`",
        "write what it does in `on win::frame`",
    ];
    says("tick", WIN, &format!("{START}{FRAME}{tick}"), bad, &words);
    let run = format!("{start}{tick}\non run() -> i32 {{\n    return 0\n}}\n");
    says("run", WIN, &run, bad, &["a program has no `on run`"]);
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
fn a_handler_is_lent_what_the_library_s_first_event_made() {
    let bad = codes::BAD_EVENT;
    let other = format!(
        "{START}struct Other {{\n    pub a: i32 = 0\n}}\n\non win::frame(o: &mut Other) -> Flow {{\n    \
         o.a = 1\n    return .Stop\n}}\n"
    );
    let words = ["`on win::init` makes a `Game`, so write `state: &mut Game`"];
    says("other", WIN, &other, bad, &words);
    let game = "struct Game {\n    pub n: i32 = 0\n}\n\n";
    let nothing = format!("{game}on win::init() {{\n}}\n\n{FRAME}");
    says("no-state", WIN, &nothing, bad, &["`on win::init` gives back the program's state"]);
}

#[test]
fn a_library_declares_its_events_in_one_form() {
    let bad = codes::BAD_EVENT;
    let main = "on start() {\n    win::here()\n}\n";
    let with = |text: &str| format!("pub fn here() {{}}\n\n{text}");
    let flow = "frame(state: &mut T) -> Flow";
    let runs = "\non start<T>() -> T {\n    return init<T>()\n}\n\non tick<T>(state: &mut T) -> Flow {\n    return frame(state)\n}\n";
    let block = format!("pub events<T> {{\n    init() -> T\n    {flow}\n}}\n");
    let start = "\non start<T>() -> T {\n    return init<T>()\n}\n";
    let tick =
        |head: &str, body: &str| format!("{block}{start}\non tick{head} {{\n    {body}\n}}\n");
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
        &with(&format!(
            "pub events<T> {{\n    init() -> T\n    frame(n: i32) -> Flow\n}}\n{start}"
        )),
        main,
        bad,
        &["write `frame(state: &mut T, …)`"],
    );
    let again = with(&format!("{block}{runs}\npub events<T> {{\n    other(state: &mut T)\n}}\n"));
    says("again", &again, main, bad, &["a library declares its events in one block"]);
    let gives = with(&tick("<T>(state: &mut T)", "let _f = frame(state)"));
    says("tick", &gives, main, bad, &["write `on tick<T>(state: &mut T) -> Flow`"]);
    let helper = with(&format!("{block}{runs}\n#[main_thread]\nfn go<T>(state: &mut T) -> Flow kills state {{\n    return frame(state)\n}}\n"));
    says("helper", &helper, main, bad, &["`T` may not be the state of a program", "`<T: events>`"]);
    let with_fn = with(&format!("pub events<T> {{\n    init() -> T\n    fn {flow}\n}}\n{runs}"));
    says("fn", &with_fn, main, codes::EXPECTED_TOKEN, &["an event is written without `fn`"]);
    let no_state = with(&format!("pub events<T> {{\n    {flow}\n}}\n"));
    let words =
        ["none of these events makes the program's state", "write one that does, `init() !-> T`"];
    says("no-maker", &no_state, main, bad, &words);
    let two = with(&format!(
        "pub events<T> {{\n    init() -> T\n    load() -> T\n    {flow}\n}}\n{runs}"
    ));
    says("two-makers", &two, main, bad, &["two events make the program's state"]);
    let made = with(&format!("pub events<T> {{\n    init() -> T {{\n        panic(\"none\")\n    }}\n    {flow}\n}}\n{runs}"));
    says("made", &made, main, bad, &["`init` makes the program's state, which no library can"]);
    says(
        "no-start",
        &with(&block),
        main,
        bad,
        &["a library with events and no `on start`", "`on start<T>() -> T { return init<T>() }`"],
    );
    let no_tick = with(&format!("{block}{start}"));
    says("no-tick", &no_tick, main, bad, &["a library with events and no `on tick`"]);
    let gives = with(&format!(
        "{block}{}",
        runs.replacen("-> T {\n    return init<T>()", "-> i32 {\n    return 1", 1)
    ));
    let words = [
        "`on start` takes nothing, and gives back the program's state",
        "write `on start<T>() !-> T`",
    ];
    says("start", &gives, main, bad, &words);
    let run = |head: &str| with(&format!("{block}{start}\non run{head} {{\n    return 0\n}}\n"));
    let words = ["a library's `on run` takes nothing, and gives back an exit code"];
    says("run", &run("() -> i32"), main, bad, &words);
    says("run-takes", &run("<T>(_n: i32) -> i32"), main, bad, &words);
    assert_eq!(errors("run-fine", &run("<T>() -> i32"), main), []);
}

/// A program with a static and a handler that ends what it holds; `more` runs the handlers itself.
fn clears(clause: &str, more: &str) -> String {
    format!(
        "static NAMES: List<String> = List<String>()

struct Game {{
    pub n: i32 = 0
}}

on win::init() -> Game {{
    return Game{{}}
}}

on win::frame(game: &mut Game) -> Flow{clause} {{
    NAMES.clear()
    game.n = 1
    return .Stop
}}

{more}"
    )
}

/// `win::tick` runs the program's handlers, so what one of them ends has ended after it: a view
/// kept over the call is refused, as over a call of the handler itself (spec §3.1, §6.7).
#[test]
fn what_a_handler_ends_has_ended_after_the_tick() {
    let go = |clause: &str, body: &str| {
        format!("#[main_thread]\nfn go(game: &mut Game) -> Flow{clause} {{\n{body}}}\n")
    };
    let over = "    let first = &NAMES[0]
    let flow = win::tick(game)
    println!(\"{}\", first)
    return flow
";
    let before = "    println!(\"{}\", NAMES[0])
    let flow = win::tick(game)
    println!(\"{}\", NAMES.len())
    return flow
";
    let kills = " kills NAMES";
    // The handler says so of itself, whoever ticks.
    says("unsaid", WIN, &clears("", ""), codes::KILL_NOT_DECLARED, &["needs `kills NAMES"]);
    let fine = errors("said", WIN, &clears(kills, &go(kills, before)));
    assert!(fine.is_empty(), "{fine:#?}");
    let kept = clears(kills, &go(kills, over));
    says("kept", WIN, &kept, codes::USE_AFTER_KILL, &["first"]);
    // A function of the program's own says it as well, to whoever calls it.
    let unsaid = clears(kills, &go("", before));
    says("through", WIN, &unsaid, codes::KILL_NOT_DECLARED, &["NAMES"]);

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
    let lent = go(kills, "    return win::show(game, NAMES[0].as_str())\n");
    says("lent", &shows, &clears(kills, &lent), codes::ALIASED_KILL, &["NAMES"]);
    let value = go(kills, "    let f: #[main_thread] fn(g: &mut Game) -> Flow kills g = win::tick\n    return f(game)\n");
    says("value", WIN, &clears(kills, &value), codes::BAD_EVENT, &["cannot be a value"]);
}

/// A library does not know what the handlers end, which may be what its own statics hold, by a
/// function of its own: it keeps no view of one over an event.
#[test]
fn a_library_keeps_no_view_of_its_statics_over_an_event() {
    let win = "pub events<T> {
    init() -> T
    frame(state: &mut T) -> Flow
}

on start<T>() -> T {
    return init<T>()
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
