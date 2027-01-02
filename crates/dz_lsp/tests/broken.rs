//! What the editor asks while someone types into a file, asked of the programs of `tests/run` with
//! something in them broken (T-0878): whatever is wrong with the text, a query answers or says it
//! knows nothing. `dz_driver`'s `tolerant.rs` holds the analysis of such a text to the same.

use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::{Path, PathBuf};

use dz_driver::{analyse_with, Analysis, Mode};
use dz_lsp::ide;
use dz_span::{FileId, Span};

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

/// How many broken programs there are in all, about, shared out between the programs. 2,200 were
/// tried once (2026-12-28); that takes a minute on twenty threads, and CI has four.
const CASES: usize = 800;

struct Case {
    root: PathBuf,
    what: String,
    text: String,
    /// Where it was broken.
    at: usize,
}

/// Each query the server has, at `offset`; the name of the one that is running is left in `asked`.
fn ask(a: &Analysis, file: FileId, offset: usize, asked: &mut &'static str) -> Result<(), String> {
    let text = a.map.get(file).text();
    let at = offset as u32;
    let mut spans: Vec<(FileId, Span)> = Vec::new();
    *asked = "hover";
    if let Some(i) = ide::info_at(a, file, at) {
        spans.extend(i.definition);
    }
    *asked = "references";
    spans.extend(ide::references(a, file, at, true));
    *asked = "rename";
    spans.extend(ide::rename(a, file, at, "another_name").unwrap_or_default());
    *asked = "implementations";
    spans.extend(ide::implementations(a, file, at));
    *asked = "calls";
    let _ = (ide::incoming_calls(a, file, at), ide::outgoing_calls(a, file, at));
    *asked = "signature help";
    let _ = ide::signature_help(a, file, at);
    *asked = "completion";
    let _ = ide::completion(Some((a, file)), Some((a, file)), text, offset);
    let _ = ide::completion(None, None, text, offset);
    *asked = "a doc comment's stub";
    let _ = ide::doc_stub(text, offset);
    *asked = "code actions";
    let _ = ide::code_actions(a, file, Span::new(offset, offset));
    // What comes back is shown as a line and a column of its file, so it is a place in it.
    for (f, s) in spans {
        if a.map.get(f).text().get(s.range()).is_none() {
            return Err(format!("a place that is not in the file, {s:?}"));
        }
    }
    Ok(())
}

fn problem(c: &Case) -> Option<String> {
    let main = Path::new("src").join("main.dz");
    let mut asked = "the analysis";
    let mut place = c.at;
    let done = catch_unwind(AssertUnwindSafe(|| {
        let overlay = |p: &Path| p.ends_with(&main).then(|| c.text.clone());
        let a = analyse_with(&c.root, &overlay, Mode::Editor);
        let file = a.map.iter().find(|f| f.path().ends_with(&main)).expect("main.dz").id();
        let whole = Span::new(0, c.text.len());
        asked = "inlay hints";
        let _ = ide::inlay_hints(&a, file, whole);
        asked = "semantic tokens";
        let _ = ide::semantic_tokens(&a, file);
        let _ = ide::uses(&a);
        asked = "the outline and formatting";
        let parsed = ide::parse(&main, &c.text);
        let _ = ide::format(&parsed);
        // Where it was broken and just before and after, then a few places over the file.
        let near = [c.at, c.at.saturating_sub(1), c.at + 1, c.at + 2];
        let far = (0..5).map(|k| (c.text.len() * k + c.at) / 5);
        for at in near.into_iter().chain(far) {
            place = at.min(c.text.len());
            while !c.text.is_char_boundary(place) {
                place -= 1;
            }
            if let Err(e) = ask(&a, file, place, &mut asked) {
                return Some(e);
            }
        }
        None
    }));
    let says = match done {
        Ok(None) => return None,
        Ok(Some(e)) => e,
        Err(_) => "it panicked".to_owned(),
    };
    let name = c.root.file_name().unwrap().to_string_lossy().into_owned();
    Some(format!("{name}, {}: {asked} at {place}: {says}", c.what))
}

#[test]
fn every_query_survives_a_broken_file() {
    let run = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run");
    let mut programs: Vec<(PathBuf, String)> = std::fs::read_dir(&run)
        .expect("tests/run")
        .map(|e| e.expect("entry").path())
        .filter_map(|d| std::fs::read_to_string(d.join("src").join("main.dz")).ok().map(|t| (d, t)))
        .collect();
    programs.sort();
    let places = (CASES / programs.len()).max(1);
    let mut cases = Vec::new();
    for (nth, (root, text)) in programs.iter().enumerate() {
        let tokens = dz_lex::lex(FileId(0), text).tokens;
        let stride = (tokens.len() / places).max(1);
        for (n, t) in tokens.iter().enumerate().skip(nth * 7 % stride).step_by(stride) {
            let (s, e) = (t.span.start as usize, t.span.end as usize);
            // One way of breaking it at each place, a program after another beginning with another.
            let (what, text, at) = match (n / stride + nth) % 6 {
                0 => ("deleted", format!("{}{}", &text[..s], &text[e..]), s),
                1 => ("cut at", text[..s].to_owned(), s),
                2 => ("`.` after", format!("{}.{}", &text[..e], &text[e..]), e + 1),
                3 => ("`(` after", format!("{}({}", &text[..e], &text[e..]), e + 1),
                4 => ("written twice", format!("{} {}", &text[..e], &text[s..]), e),
                _ => ("`::` after", format!("{}::{}", &text[..e], &text[e..]), e + 2),
            };
            cases.push(Case { root: root.clone(), what: format!("token {n}, {what}"), text, at });
        }
    }
    let mut failures = parallel::filter_map(&cases, problem);
    failures.sort();
    assert!(
        failures.is_empty(),
        "{} of {} failed, first ones:\n{}",
        failures.len(),
        cases.len(),
        failures.iter().take(20).cloned().collect::<Vec<_>>().join("\n")
    );
}
