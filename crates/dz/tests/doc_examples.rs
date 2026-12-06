//! The Dazzle examples in the documents `dz` ships are valid Dazzle (T-0067): the guide an
//! agent is sent to, the specification, and the `///` comments of `std`. (The primer's are
//! held tighter still, by `primer.rs`.) A reader copies them, and an agent copies them
//! without a second look, so one that no longer compiles teaches the mistake it holds.
//!
//! This is the repository's check, not a feature of `dz test`: a program's comments are its
//! own business. A block is held to what it can be held to:
//!
//! - a whole program, one with `fn main`, must pass `dz check` — unless it names a library
//!   (raylib's `rl::`), whose binding the example projects check instead;
//! - anything else must parse, as declarations or as the statements of a function body;
//! - a block fenced ```` ```dz error=DZ0401 ```` shows a mistake, and must be refused with
//!   that code: by `dz check` if it is a program, by the parser if not;
//! - a block fenced ```` ```dz sketch ```` is notation, not code: a table of type spellings, a
//!   desugaring, two columns side by side. It is highlighted as Dazzle and not checked.
//!
//! `…` (or `...`) stands for what an example leaves out: a line of it is dropped, `{ … }` is
//! an empty body, and anywhere else it is read as a name. A program that elides something
//! is only parsed.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Programs that name one of these use a library the test does not fetch.
const LIBRARIES: &[&str] = &["rl::"];

struct Example {
    /// `docs/spec/09-errors-and-absence.md:22`, the line of the opening fence.
    place: String,
    sketch: bool,
    /// The code an `error=DZ…` block must be refused with.
    error: Option<String>,
    text: String,
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn read(path: &Path) -> String {
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// The ```` ```dz ```` blocks of `lines`, each line already stripped of whatever prefixes it
/// (`///` in a source file). A fence may be indented, under a list item; its body loses the
/// same indentation.
fn blocks(name: &str, lines: &[(usize, &str)], out: &mut Vec<Example>) {
    let mut open: Option<(usize, String, &str, Vec<String>)> = None;
    for &(number, line) in lines {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        match &mut open {
            None => {
                if let Some(info) = trimmed.strip_prefix("```dz") {
                    if info.is_empty() || info.starts_with(' ') {
                        open = Some((number, indent.to_string(), info, Vec::new()));
                    }
                }
            }
            Some((start, fence_indent, info, body)) => {
                if trimmed.trim_end() == "```" {
                    let words: Vec<&str> = info.split_whitespace().collect();
                    out.push(Example {
                        place: format!("{name}:{start}"),
                        sketch: words.contains(&"sketch"),
                        error: words.iter().find_map(|w| w.strip_prefix("error=")).map(Into::into),
                        text: body.join("\n") + "\n",
                    });
                    open = None;
                } else {
                    body.push(line.strip_prefix(fence_indent.as_str()).unwrap_or(line).to_string());
                }
            }
        }
    }
    assert!(open.is_none(), "{name}: a ```dz block is never closed");
}

fn markdown(path: &str, out: &mut Vec<Example>) {
    let text = read(&root().join(path));
    let lines: Vec<(usize, &str)> = text.lines().enumerate().map(|(i, l)| (i + 1, l)).collect();
    blocks(path, &lines, out);
}

fn std_comments(dir: &Path, out: &mut Vec<Example>) {
    let mut entries: Vec<_> = std::fs::read_dir(dir).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        if path.is_dir() {
            std_comments(&path, out);
            continue;
        }
        if path.extension() != Some("dz".as_ref()) {
            continue;
        }
        let text = read(&path);
        let lines: Vec<(usize, &str)> = text
            .lines()
            .enumerate()
            .filter_map(|(i, l)| {
                let doc = l.trim_start().strip_prefix("///")?;
                Some((i + 1, doc.strip_prefix(' ').unwrap_or(doc)))
            })
            .collect();
        let name = path.strip_prefix(root()).unwrap_or(&path).to_string_lossy().replace('\\', "/");
        blocks(&name, &lines, out);
    }
}

fn elides(text: &str) -> bool {
    text.contains('…') || text.contains("...")
}

/// The example with what it leaves out filled in, so that it parses.
fn filled(text: &str) -> String {
    let kept: Vec<&str> =
        text.lines().filter(|l| !matches!(l.trim(), "…" | "..." | "// …" | "// ...")).collect();
    let mut s = kept.join("\n") + "\n";
    for gap in ["…", "..."] {
        for body in [format!("{{ {gap} }}"), format!("{{{gap}}}")] {
            s = s.replace(&body, "{}");
        }
    }
    s.replace('…', "dz_elided").replace("...", "dz_elided")
}

/// The parser's errors for `text`, rendered, or `None` when it parses.
fn parse_errors(place: &str, text: &str) -> Option<String> {
    let mut map = dz_span::SourceMap::new();
    let id = map.add(place.to_string(), text.to_string());
    let lexed = dz_lex::lex(id, map.get(id).text());
    let parsed = dz_parse::parse(id, map.get(id).text(), &lexed.tokens);
    let mut diags = lexed.diagnostics;
    diags.extend(parsed.diagnostics);
    if !diags.has_errors() {
        return None;
    }
    diags.sort_by_position();
    Some(dz_diag::render_to_string(&map, &diags))
}

/// A fragment parses as a file of declarations or as the statements of a function body.
fn fragment_errors(place: &str, text: &str) -> Option<String> {
    let text = filled(text);
    let as_file = parse_errors(place, &text)?;
    let indented: String = text.lines().map(|l| format!("    {l}\n")).collect();
    parse_errors(place, &format!("fn dz_example() {{\n{indented}}}\n"))?;
    Some(as_file)
}

fn check_errors(dir: &Path, text: &str) -> Option<String> {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"example\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("check").arg(dir).output().unwrap();
    if out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stderr).into_owned())
}

#[test]
fn every_example_in_the_shipped_documents_is_valid() {
    let mut examples = Vec::new();
    markdown("docs/agents/write-a-program.md", &mut examples);
    let mut spec: Vec<_> = std::fs::read_dir(root().join("docs/spec"))
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|n| n.ends_with(".md"))
        .collect();
    spec.sort();
    for name in spec {
        markdown(&format!("docs/spec/{name}"), &mut examples);
    }
    std_comments(&root().join("crates/dz_project/src/std"), &mut examples);

    let dir = std::env::temp_dir().join(format!("dz-doc-examples-{}", std::process::id()));
    let (mut checked, mut parsed, mut sketches) = (0, 0, 0);
    let mut wrong = Vec::new();
    for ex in &examples {
        if ex.sketch {
            sketches += 1;
            continue;
        }
        let program = ex.text.lines().any(|l| l.starts_with("fn main("));
        let library = LIBRARIES.iter().any(|l| ex.text.contains(l));
        let errors = if program && !library && !elides(&ex.text) {
            checked += 1;
            check_errors(&dir, &ex.text)
        } else {
            parsed += 1;
            fragment_errors(&ex.place, &ex.text)
        };
        let problem = match (&ex.error, errors) {
            (None, Some(errors)) => errors,
            (Some(code), None) => format!("is accepted, and its fence says {code}\n"),
            (Some(code), Some(errors)) if !errors.contains(&format!("[{code}]")) => {
                format!("is not refused with {code}, its fence's code:\n{errors}")
            }
            _ => continue,
        };
        wrong.push(format!("{}:\n{}\n{problem}", ex.place, ex.text));
    }
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        wrong.is_empty(),
        "{} of the documents' examples are not valid Dazzle. Fix the example, or, if it is \
         notation rather than code, fence it ```dz sketch:\n\n{}",
        wrong.len(),
        wrong.join("\n")
    );
    // A change to how blocks are found must not quietly check none of them. Today every
    // program outside the primer names raylib or elides something, so `checked` may be 0.
    assert!(parsed >= 100, "only {parsed} fragments parsed, {checked} programs checked");
    assert!(sketches <= 30, "{sketches} sketches: is a whole document's code going unchecked?");
}
