//! A library's events in the editor (spec §3.1): what the library declares, and the handlers the
//! program writes, read as they are written (T-1581).

use std::path::PathBuf;

use dz_driver::{analyse_with, Analysis, Mode};
use dz_lsp::ide;
use dz_span::FileId;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/library_events")
}

struct Open {
    a: Analysis,
    main: FileId,
    engine: FileId,
}

fn open(main: Option<String>) -> Open {
    let own = std::path::Path::new("library_events").join("src").join("main.dz");
    let a = analyse_with(&root(), &|p| main.clone().filter(|_| p.ends_with(&own)), Mode::Editor);
    let file = |end: &str| a.map.iter().find(|f| f.path().ends_with(end)).unwrap().id();
    Open { main: file("library_events/src/main.dz"), engine: file("engine.dz"), a }
}

impl Open {
    fn at(&self, file: FileId, needle: &str, within: &str) -> u32 {
        let start = self.a.map.get(file).text().find(needle).expect("in the text");
        (start + needle.find(within).expect("in what is looked for")) as u32
    }

    fn info(&self, file: FileId, needle: &str, within: &str) -> ide::Info {
        ide::info_at(&self.a, file, self.at(file, needle, within)).expect("something known")
    }
}

/// From a handler, and from where the library calls it.
#[test]
fn an_event_leads_to_its_declaration_and_shows_it() {
    let p = open(None);
    let declared = p.at(p.engine, "load(state: &mut T", "load");
    let asked =
        [(p.main, "on engine::load"), (p.engine, "load(state, what"), (p.engine, "load(state: ")];
    for (file, needle) in asked {
        let info = p.info(file, needle, "load");
        let (f, span) = info.definition.expect("a definition");
        assert_eq!((f, span.start), (p.engine, declared), "{needle}");
        let hover = info.hover.expect("a hover");
        assert!(hover.contains("on load(state: &mut T, what: &str) !-> i32\n"), "{hover}");
        assert!(hover.contains("What takes time to load"), "{hover}");
    }
}

/// Every program that handles it has the name too. What is in a handler is renamed as anywhere.
#[test]
fn an_event_is_not_renamed_and_what_a_handler_holds_is() {
    let p = open(None);
    let rename = |file, needle: &str, within: &str| {
        ide::rename(&p.a, file, p.at(file, needle, within), "zz").map(|v| v.len())
    };
    for (file, needle) in [
        (p.main, "on engine::load"),
        (p.engine, "load(state, what"),
        (p.engine, "load(state: "),
        (p.main, "on engine::key"),
    ] {
        let name = needle.rsplit([':', ' ', ',']).find(|w| w.chars().all(char::is_alphabetic));
        let name = if file == p.engine { "load" } else { name.unwrap_or("load") };
        let refused = rename(file, needle, name).expect_err(needle);
        assert!(refused.contains("is an event"), "{needle}: {refused}");
    }
    assert_eq!(rename(p.main, "what == ", "what"), Ok(4));
    assert_eq!(rename(p.main, "loaded.push", "loaded"), Ok(3));
}

/// `on engine::`: its events, each written as the handler this program would have.
#[test]
fn a_handler_is_completed_with_what_it_is_given() {
    let text = std::fs::read_to_string(root().join("src/main.dz")).unwrap().replace("\r\n", "\n");
    let typed = format!("{text}\non engine::");
    let p = open(Some(typed.clone()));
    let offered = ide::completion(Some((&p.a, p.main)), None, &typed, typed.len()).items;
    let mut written: Vec<_> = offered.iter().filter_map(|c| c.insert.as_deref()).collect();
    written.sort();
    assert_eq!(
        written,
        [
            "key(state: &mut Game, code: i32) {\n}",
            "load(state: &mut Game, what: &str) !-> i32 {\n}",
            "start(level: i32) !-> Game {\n}",
            "update(state: &mut Game, dt: f32, loaded: &mut List<i32>) -> Flow {\n}",
        ]
    );
    // Within a function `engine::` is what may be called.
    let typed = format!("{text}\nfn f() {{\n    engine::");
    let p = open(Some(typed.clone()));
    let offered = ide::completion(Some((&p.a, p.main)), None, &typed, typed.len()).items;
    let labels: Vec<_> = offered.iter().map(|c| c.label.as_str()).collect();
    assert!(labels.contains(&"tick") && !labels.contains(&"update"), "{labels:?}");
}
