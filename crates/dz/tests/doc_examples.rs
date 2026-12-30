//! The Dazzle examples in the documents `dz` ships are valid Dazzle (T-0067): the README, the
//! guide an agent is sent to, the specification, and the `///` comments of `std`. (The primer's are
//! held tighter still, by `primer.rs`.) A reader copies them, and an agent copies them
//! without a second look, so one that no longer compiles teaches the mistake it holds.
//!
//! This is the repository's check, not a feature of `dz test`: a program's comments are its
//! own business. A block is held to what it can be held to:
//!
//! - a whole program, one with `on start` or on a library's events, must pass `dz check` — unless
//!   it names a library (raylib's `rl::`), whose binding the example projects check instead. A block that begins
//!   ``// The library `win`.`` is the library of the program right after it, which names `win::`;
//! - anything else must parse, as declarations or as the statements of a function body;
//! - a block fenced ```` ```dz error=DZ0401 ```` shows a mistake, and must be refused with
//!   that code: by `dz check` if it is a program, by the parser if not;
//! - a block fenced ```` ```dz sketch ```` is notation, not code: a table of type spellings, a
//!   desugaring, two columns side by side. It is highlighted as Dazzle and not checked.
//!
//! A sample also carries what it claims, and the claim is checked (T-0608), so the spec cannot
//! say one thing while the compiler does another:
//!
//! - `// error[DZ0501]: why` on a line: the sample, checked by `dz check` as a file or as the
//!   statements of a function body, is refused with that code at that line, and with no other
//!   error anywhere. A comment that begins `error` in any other form is refused, so a claim is
//!   never written in a way this test cannot read;
//! - `// panics` on a line of a program: run, it panics there;
//! - a ```` ```text output ```` block right after a program: run, it prints exactly that.
//!
//! `…` (or `...`) stands for what an example leaves out: a line of it is dropped, `{ … }` is
//! an empty body, and anywhere else it is read as a name. A program that elides something
//! is only parsed.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

/// Programs that name one of these use a library the test does not fetch.
const LIBRARIES: &[&str] = &["rl::"];

struct Example {
    /// `docs/spec/09-errors-and-absence.md:22`, the line of the opening fence.
    place: String,
    sketch: bool,
    /// The code an `error=DZ…` block must be refused with.
    error: Option<String>,
    text: String,
    /// What a ```` ```text output ```` block right after it says the program prints.
    output: Option<String>,
    /// The name and the text of the library the block before it is, which it uses.
    library: Option<(String, String)>,
}

/// What a line of a sample says of itself, in a comment (T-0608).
#[derive(Clone, Debug, PartialEq)]
enum Claim {
    /// `// error[DZ0501]: …`: refused with this code, here.
    Error(String),
    /// `// panics …`: the program, run, panics on this line.
    Panics,
}

/// Each claim in `text`, with its line counted from 1, or what is wrong with how one is
/// written.
fn claims(text: &str) -> Result<Vec<(usize, Claim)>, String> {
    let mut out = Vec::new();
    for (i, line) in text.lines().enumerate() {
        // A claim is the line's comment; `//` in a string is not one, and no sample puts a
        // claim after a string holding `//`.
        let Some(at) = line.find("//") else { continue };
        if line[..at].matches('"').count() % 2 == 1 {
            continue;
        }
        let comment = line[at + 2..].trim_start();
        if let Some(rest) = comment.strip_prefix("error") {
            let code = rest
                .strip_prefix('[')
                .and_then(|r| r.get(..6))
                .filter(|c| c.starts_with("DZ") && c[2..].bytes().all(|b| b.is_ascii_digit()));
            match code {
                Some(code) if rest[7..].starts_with(']') => out.push((i + 1, Claim::Error(code.into()))),
                _ => {
                    return Err(format!(
                        "line {}: write the claim as `// error[DZ0000]: why`, with the code                          the compiler gives, so it can be checked: {}",
                        i + 1,
                        line.trim()
                    ))
                }
            }
        } else if comment.starts_with("panics") {
            out.push((i + 1, Claim::Panics));
        }
    }
    Ok(out)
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
fn blocks(file: &str, lines: &[(usize, &str)], out: &mut Vec<Example>) {
    let mut open: Option<(usize, String, &str, Vec<String>)> = None;
    for (k, &(number, line)) in lines.iter().enumerate() {
        let trimmed = line.trim_start();
        let indent = &line[..line.len() - trimmed.len()];
        match &mut open {
            None => {
                // GitHub has no colours for Dazzle, so the README's samples are fenced as Rust,
                // and are Dazzle all the same (T-0871).
                let fenced = if file == "README.md" { "```rust" } else { "```dz" };
                if let Some(info) = trimmed.strip_prefix(fenced) {
                    if info.is_empty() || info.starts_with(' ') {
                        open = Some((number, indent.to_string(), info, Vec::new()));
                    }
                }
            }
            Some((start, fence_indent, info, body)) => {
                if trimmed.trim_end() == "```" {
                    let words: Vec<&str> = info.split_whitespace().collect();
                    let text = body.join("\n") + "\n";
                    let library = out.last().and_then(|e| {
                        let name = e.text.strip_prefix("// The library `")?.split_once("`.")?.0;
                        let used = e.place.starts_with(&format!("{file}:"))
                            && text.contains(&format!("{name}::"));
                        used.then(|| (name.to_owned(), e.text.clone()))
                    });
                    out.push(Example {
                        place: format!("{file}:{start}"),
                        sketch: words.contains(&"sketch"),
                        error: words.iter().find_map(|w| w.strip_prefix("error=")).map(Into::into),
                        text,
                        output: output_after(&lines[k + 1..]),
                        library,
                    });
                    open = None;
                } else {
                    body.push(line.strip_prefix(fence_indent.as_str()).unwrap_or(line).to_string());
                }
            }
        }
    }
    assert!(open.is_none(), "{file}: a ```dz block is never closed");
}

/// The text of a ```` ```text output ```` block that is the next thing after a sample, past
/// blank lines: what the sample prints when it runs.
fn output_after(lines: &[(usize, &str)]) -> Option<String> {
    let mut rest = lines.iter().map(|(_, l)| *l).skip_while(|l| l.trim().is_empty());
    let fence = rest.next()?;
    let indent = &fence[..fence.len() - fence.trim_start().len()];
    if fence.trim() != "```text output" {
        return None;
    }
    let body: Vec<&str> = rest
        .take_while(|l| l.trim() != "```")
        .map(|l| l.strip_prefix(indent).unwrap_or(l))
        .collect();
    Some(body.join("\n") + "\n")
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

fn write_project(dir: &Path, text: &str) {
    let _ = std::fs::remove_dir_all(dir.join("build"));
    let libraries = std::fs::read_dir(dir.join("libs")).into_iter().flatten().flatten();
    let names = libraries.map(|l| l.file_name().to_string_lossy().into_owned());
    let deps: String = names.map(|n| format!("{n} = {{ path = \"libs/{n}\" }}\n")).collect();
    write_module(dir, "example", &deps, text);
}

fn write_module(dir: &Path, name: &str, deps: &str, text: &str) {
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = format!(
        "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = {{ open = true }}\n{deps}"
    );
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
}

/// The errors `dz check` gives `text`, as (line in `text`, code): `text` checked as a file when
/// it parses as one, and as the statements of a function body when not. `Err` says why it
/// could not be checked.
fn errors_by_line(dir: &Path, text: &str) -> Result<Vec<(usize, String)>, String> {
    let program = as_program(text).ok_or_else(|| {
        "parses neither as a file nor as declarations then statements\n".to_owned()
    })?;
    let shift = 0;
    write_project(dir, &program);
    let out = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(["check", "--format=json"])
        .arg(dir)
        .output()
        .unwrap();
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).map_err(|e| {
        format!(
            "`dz check --format=json` printed no JSON ({e}):\n{}",
            String::from_utf8_lossy(&out.stderr)
        )
    })?;
    let mut found = Vec::new();
    for d in json["diagnostics"].as_array().into_iter().flatten() {
        if d["severity"] != "error" {
            continue;
        }
        let line = d["line"].as_u64().unwrap_or(0) as usize;
        let code = d["code"].as_str().unwrap_or("").to_owned();
        let message = d["message"].as_str().unwrap_or("");
        if !d["file"].as_str().unwrap_or("").ends_with("main.dz") || line <= shift {
            return Err(format!("{code} outside the sample: {message}"));
        }
        found.push((line - shift, code));
    }
    Ok(found)
}

/// `text` as a file that `dz check` takes, with every line where it was: as it is when it
/// parses as a file, and otherwise its declarations as they are and the statements between
/// them in a function, opened on the line the statements begin and closed on the line of the
/// first declaration after them, or after the last line, so an error's line is the sample's.
/// (A declaration inside a function body is dropped, T-0667, so one after the statements must
/// not be taken into the function.)
fn as_program(text: &str) -> Option<String> {
    if parse_errors("sample", text).is_none() {
        return Some(text.to_owned());
    }
    let lines: Vec<&str> = text.lines().collect();
    let margin = |k: usize| {
        let l = lines[k];
        !l.trim().is_empty() && !l.starts_with([' ', '\t', '}'])
    };
    let declares = |k: usize| {
        let l = lines[k].strip_prefix("pub ").unwrap_or(lines[k]);
        ["struct ", "view struct ", "union ", "enum ", "trait ", "impl ", "const ", "#["]
            .iter()
            .any(|w| l.starts_with(w))
            || (l.starts_with("fn ") && !l.starts_with("fn("))
    };
    // Where the statements begin, the latest first, so a declaration before them is never
    // taken into the function; and where they end, at the first declaration after them first.
    for k in (0..lines.len()).rev().filter(|&k| margin(k) && !declares(k)) {
        let ends = (k + 1..lines.len()).filter(|&j| margin(j) && declares(j)).chain([lines.len()]);
        for end in ends {
            let mut program = String::new();
            for (i, l) in lines.iter().enumerate() {
                if i == k {
                    program.push_str("fn dz_example() { ");
                }
                if i == end {
                    program.push_str("} ");
                }
                program.push_str(l);
                program.push('\n');
            }
            if end == lines.len() {
                program.push_str("}\n");
            }
            if parse_errors("sample", &program).is_none() {
                return Some(program);
            }
        }
    }
    None
}

/// What is wrong with a sample's `// error[…]` claims, checked against `dz check`.
fn error_claims_wrong(dir: &Path, text: &str, claimed: &[(usize, String)]) -> Option<String> {
    let mut found = match errors_by_line(dir, text) {
        Ok(found) => found,
        Err(why) => return Some(why + "\n"),
    };
    let mut claimed = claimed.to_vec();
    found.sort();
    found.dedup();
    claimed.sort();
    if found == claimed {
        return None;
    }
    let show = |v: &[(usize, String)]| {
        v.iter().map(|(l, c)| format!("{c} at line {l}")).collect::<Vec<_>>().join(", ")
    };
    let missed: Vec<_> = claimed.iter().filter(|c| !found.contains(c)).cloned().collect();
    let extra: Vec<_> = found.iter().filter(|c| !claimed.contains(c)).cloned().collect();
    let mut why = String::new();
    if !missed.is_empty() {
        why.push_str(&format!("claims {}, which `dz check` does not give\n", show(&missed)));
    }
    if !extra.is_empty() {
        why.push_str(&format!("`dz check` gives {}, which no claim names\n", show(&extra)));
    }
    Some(why)
}

/// What is wrong with what a program claims of its run: the line it panics on, or what it
/// prints.
fn run_claims_wrong(
    dir: &Path,
    text: &str,
    panics: Option<usize>,
    output: Option<&str>,
) -> Option<String> {
    write_project(dir, text);
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("run").arg(dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let mut why = String::new();
    match panics {
        Some(line) => {
            if out.status.success() || !stderr.contains(&format!("at src/main.dz:{line}:")) {
                why.push_str(&format!("claims it panics at line {line}, and it ran:\n{stderr}"));
            }
        }
        None if !out.status.success() => why.push_str(&format!("failed:\n{stderr}")),
        None => {}
    }
    if let Some(want) = output {
        if stdout != want {
            why.push_str(&format!("claims it prints\n{want}and it printed\n{stdout}"));
        }
    }
    (!why.is_empty()).then_some(why)
}

fn check_errors(dir: &Path, text: &str) -> Option<String> {
    write_project(dir, text);
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("check").arg(dir).output().unwrap();
    if out.status.success() {
        return None;
    }
    Some(String::from_utf8_lossy(&out.stderr).into_owned())
}

/// How a sample was held to what it can be held to.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    Checked,
    Parsed,
    Sketch,
    Claimed,
}

/// How `ex` was judged, in a project at `dir`, and what is wrong with it.
fn judge(dir: &Path, ex: &Example) -> (Held, Option<String>) {
    if ex.sketch {
        return (Held::Sketch, None);
    }
    if let Some((name, text)) = &ex.library {
        write_module(&dir.join("libs").join(name), name, "", text);
    }
    // One on the events of a library that is with it has no `on start` (spec §3.1).
    let program = ex.text.lines().any(|l| {
        l.starts_with("on start(")
            || (ex.library.is_some() && l.starts_with("on ") && l.contains("::"))
    });
    let library = LIBRARIES.iter().any(|l| ex.text.contains(l));
    let said = match claims(&ex.text) {
        Ok(said) => said,
        Err(why) => {
            return (Held::Claimed, Some(format!("{}:\n{}\n{why}\n", ex.place, ex.text)));
        }
    };
    let errors_said: Vec<(usize, String)> = said
        .iter()
        .filter_map(|(l, c)| match c {
            Claim::Error(code) => Some((*l, code.clone())),
            Claim::Panics => None,
        })
        .collect();
    let panics = said.iter().find(|(_, c)| *c == Claim::Panics).map(|(l, _)| *l);
    if !errors_said.is_empty() || panics.is_some() || ex.output.is_some() {
        // A claim needs the whole of what it is about: nothing elided, no library.
        let problem = if elides(&ex.text) || library {
            Some(
                "makes a claim, so it must be whole: it elides something or names a library\n"
                    .into(),
            )
        } else if !errors_said.is_empty() {
            if panics.is_some() || ex.output.is_some() {
                Some("claims both an error and a run; a refused program does not run\n".into())
            } else {
                error_claims_wrong(dir, &ex.text, &errors_said)
            }
        } else if !program {
            Some("claims what it does when run, so it needs an `on start`\n".into())
        } else {
            run_claims_wrong(dir, &ex.text, panics, ex.output.as_deref())
        };
        let wrong = problem.map(|problem| format!("{}:\n{}\n{problem}", ex.place, ex.text));
        return (Held::Claimed, wrong);
    }
    let (held, errors) = if program && !library && !elides(&ex.text) {
        (Held::Checked, check_errors(dir, &ex.text))
    } else {
        (Held::Parsed, fragment_errors(&ex.place, &ex.text))
    };
    let problem = match (&ex.error, errors) {
        (None, Some(errors)) => errors,
        (Some(code), None) => format!("is accepted, and its fence says {code}\n"),
        (Some(code), Some(errors)) if !errors.contains(&format!("[{code}]")) => {
            format!("is not refused with {code}, its fence's code:\n{errors}")
        }
        _ => return (held, None),
    };
    (held, Some(format!("{}:\n{}\n{problem}", ex.place, ex.text)))
}

#[test]
fn every_example_in_the_shipped_documents_is_valid() {
    let mut examples = Vec::new();
    markdown("docs/agents/write-a-program.md", &mut examples);
    markdown("README.md", &mut examples);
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
    // Each in a project of its own, on every core: one after another they took sixteen minutes.
    let examples: Vec<(PathBuf, Example)> =
        examples.into_iter().enumerate().map(|(nth, ex)| (dir.join(nth.to_string()), ex)).collect();
    let judged = parallel::filter_map(&examples, |(dir, ex)| {
        let judged = judge(dir, ex);
        let _ = std::fs::remove_dir_all(dir);
        Some(judged)
    });
    let count = |held: Held| judged.iter().filter(|(h, _)| *h == held).count();
    let (checked, parsed) = (count(Held::Checked), count(Held::Parsed));
    let (sketches, claimed) = (count(Held::Sketch), count(Held::Claimed));
    let mut wrong: Vec<String> = judged.into_iter().filter_map(|(_, wrong)| wrong).collect();
    wrong.sort();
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
    // Nor quietly stop reading claims: the spec states some forty rules as one (T-0608).
    assert!(claimed >= 30, "only {claimed} samples make a claim the test checks");
}

/// A claim is read only in the one form, so one written another way is caught rather than
/// left unchecked; `//` in a string is not a comment.
#[test]
fn a_claim_is_read_in_one_form() {
    let said =
        claims("let a = 1   // error[DZ0501]: why\nf()   // panics here\nlet b = 2   // fine\n");
    assert_eq!(said, Ok(vec![(1, Claim::Error("DZ0501".into())), (2, Claim::Panics)]));
    for wrong in
        ["x()   // error: DZ0501, why", "x()   // error DZ0501: why", "x()   // error[DZ05]"]
    {
        assert!(claims(wrong).is_err(), "{wrong}");
    }
    assert_eq!(claims("let url = \"http://a // error here\"\n"), Ok(vec![]));
}

/// A program that claims a panic is held to the line it panics on, and one that claims what it
/// prints to that, so neither check passes whatever the program does.
#[test]
fn a_run_is_held_to_its_claims() {
    let dir = std::env::temp_dir().join(format!("dz-doc-claims-{}", std::process::id()));
    let panics = "on start() {\n    let xs = [1, 2, 3]\n    let i = 3 + xs.len()\n    println!(\"{}\", xs[i])\n}\n";
    assert_eq!(run_claims_wrong(&dir, panics, Some(4), None), None);
    assert!(run_claims_wrong(&dir, panics, Some(3), None).is_some(), "the wrong line");
    assert!(run_claims_wrong(&dir, panics, None, None).is_some(), "a panic no claim names");
    let prints = "on start() {\n    println!(\"hi\")\n}\n";
    assert_eq!(run_claims_wrong(&dir, prints, None, Some("hi\n")), None);
    assert!(run_claims_wrong(&dir, prints, None, Some("bye\n")).is_some());
    assert!(run_claims_wrong(&dir, prints, Some(2), None).is_some(), "it does not panic");
    let _ = std::fs::remove_dir_all(&dir);
}
