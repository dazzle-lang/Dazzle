//! `dz doc` and `dz examples`: the primer, the specification, the decisions and the
//! examples, read and searched offline (T-0249). All of it is built into the binary by
//! `build.rs`.

use std::process::ExitCode;

use crate::words;

#[cfg(not(target_family = "wasm"))]
include!(concat!(env!("OUT_DIR"), "/embedded.rs"));

/// The website's playground runs `dz` as WebAssembly, which every visitor downloads and
/// none asks for a document: it carries none.
#[cfg(target_family = "wasm")]
static FILES: &[(&str, &str)] = &[];

/// One thing `dz doc` can name: a section of the specification or the primer, a decision,
/// or a file of an example.
struct Section {
    /// What to give `dz doc` to read it: `§6.4`, `D-0125`, `primer`, or for an example the
    /// `dz examples show` arguments.
    reference: String,
    title: String,
    /// The heading and what is under it, up to the next heading at its level or above.
    whole: String,
    /// What is under the heading up to the next heading of any level: what a search counts,
    /// so a chapter does not outrank the section in it that says the thing.
    own: String,
}

fn text(name: &str) -> Option<String> {
    FILES.iter().find(|(n, _)| *n == name).map(|(_, t)| t.replace("\r\n", "\n"))
}

fn files_under(prefix: &'static str) -> impl Iterator<Item = (&'static str, String)> {
    FILES
        .iter()
        .filter(move |(n, _)| n.starts_with(prefix))
        .map(|(n, t)| (*n, t.replace("\r\n", "\n")))
}

/// The headings of a Markdown text, as their line, level and words, leaving out `#` lines
/// inside fenced code, which are Dazzle's attributes and `#if`.
fn headings(text: &str) -> Vec<(usize, usize, &str)> {
    let mut found = Vec::new();
    let mut fenced = false;
    for (i, line) in text.lines().enumerate() {
        if line.trim_start().starts_with("```") {
            fenced = !fenced;
            continue;
        }
        let level = line.bytes().take_while(|b| *b == b'#').count();
        if !fenced && (1..=4).contains(&level) && line[level..].starts_with(' ') {
            found.push((i, level, line[level..].trim()));
        }
    }
    found
}

/// The sections of `text`: each heading with what is under it.
fn sections(text: &str, reference: impl Fn(&str) -> Option<(String, String)>) -> Vec<Section> {
    let lines: Vec<&str> = text.lines().collect();
    let all = headings(text);
    let mut out = Vec::new();
    for (k, &(at, level, words)) in all.iter().enumerate() {
        let Some((reference, title)) = reference(words) else { continue };
        let end = all[k + 1..].iter().find(|h| h.1 <= level).map_or(lines.len(), |h| h.0);
        let next = all.get(k + 1).map_or(lines.len(), |h| h.0);
        let join = |to: usize| format!("{}\n", lines[at..to].join("\n").trim_end());
        out.push(Section { reference, title, whole: join(end), own: join(next) });
    }
    out
}

/// `6.4 Move semantics` as `§6.4` and its title, `6. Value semantics` as `§6`.
fn spec_reference(words: &str) -> Option<(String, String)> {
    let (number, title) = words.split_once(' ')?;
    let number = number.trim_end_matches('.');
    let numbered = !number.is_empty() && number.split('.').all(|p| p.parse::<u32>().is_ok());
    numbered.then(|| (format!("§{number}"), title.to_owned()))
}

fn spec() -> Vec<Section> {
    files_under("docs/spec/")
        .filter(|(n, _)| !n.ends_with("README.md"))
        .flat_map(|(_, t)| sections(&t, spec_reference))
        .collect()
}

/// A front-matter value of a decision file.
fn field<'a>(text: &'a str, key: &str) -> Option<&'a str> {
    text.lines().find_map(|l| l.strip_prefix(key)?.strip_prefix(':')).map(str::trim)
}

fn decisions() -> Vec<Section> {
    files_under("docs/decisions/D-")
        .filter_map(|(_, t)| {
            let id = field(&t, "id")?.to_owned();
            let title = field(&t, "title")?.trim_matches('"').to_owned();
            let status = field(&t, "status").unwrap_or("open");
            let body = t.splitn(3, "---").nth(2).unwrap_or(&t).trim();
            let whole = format!("# {id}: {title}\n\nStatus: {status}.\n\n{body}\n");
            Some(Section { reference: id, title, own: whole.clone(), whole })
        })
        .collect()
}

fn primer() -> Vec<Section> {
    let Some(t) = text("docs/primer.md") else { return Vec::new() };
    sections(&t, |words| Some(("primer".to_owned(), words.to_owned())))
}

/// Each example's name.
fn examples() -> Vec<&'static str> {
    let mut names: Vec<&str> = FILES
        .iter()
        .filter_map(|(n, _)| n.strip_prefix("examples/")?.split_once('/').map(|(e, _)| e))
        .collect();
    names.dedup();
    names
}

fn example_files(name: &str) -> Vec<(&'static str, String)> {
    let prefix = format!("examples/{name}/");
    FILES
        .iter()
        .filter_map(|(n, t)| Some((n.strip_prefix(&prefix)?, t.replace("\r\n", "\n"))))
        .collect()
}

/// An example's own words for itself: its README's first line of prose.
fn about(name: &str) -> String {
    let Some(readme) = text(&format!("examples/{name}/README.md")) else { return String::new() };
    readme
        .lines()
        .find(|l| !l.trim().is_empty() && !l.starts_with(['#', '`', '!', '<', '[', '|']))
        .unwrap_or("")
        .to_owned()
}

fn index() -> String {
    let mut out = String::from(
        "dz doc primer              the language on one page: read this first\n\
         dz doc §6.4                a section of the specification\n\
         dz doc D-0125              a design decision\n\
         dz doc ownership           sections whose title has the word\n\
         dz doc search <words>      sections and examples that say them\n\
         dz examples                programs to copy\n\
         dz explain DZ0401          a diagnostic\n\
         dz api <name>              signatures of std, dependencies and the project, not prose\n\n\
         The specification:\n\n",
    );
    for s in spec() {
        // The chapters only: a section's number says which chapter it is in.
        if !s.reference.contains('.') {
            out.push_str(&format!("  {:<5} {}\n", s.reference, s.title));
        }
    }
    out
}

/// The section `wanted` names, by number or decision id, or else every section whose title
/// holds it.
fn find(wanted: &str) -> Vec<Section> {
    let bare = wanted.trim_start_matches("spec ").trim_start_matches('§');
    let upper = bare.to_uppercase();
    if let Some(digits) = upper.strip_prefix("D-").or_else(|| upper.strip_prefix('D')) {
        if let Ok(n) = digits.parse::<u32>() {
            let id = format!("D-{n:04}");
            return decisions().into_iter().filter(|s| s.reference == id).collect();
        }
    }
    let numbered = !bare.is_empty() && bare.split('.').all(|p| p.parse::<u32>().is_ok());
    if numbered {
        let reference = format!("§{bare}");
        let found: Vec<Section> = spec().into_iter().filter(|s| s.reference == reference).collect();
        // §18 is the decisions, and older text cites D-00NN as 18.NN.
        if found.is_empty() {
            if let Some(n) = bare.strip_prefix("18.") {
                return find(&format!("D-{n}"));
            }
        }
        return found;
    }
    let word = wanted.to_lowercase();
    spec().into_iter().filter(|s| s.title.to_lowercase().contains(&word)).collect()
}

/// A section that says every one of `words`, with how much it is about them.
/// How many of the words `s` says, how much, and the line that says most of them; `None`
/// when it says none.
fn score(s: &Section, words: &[Vec<String>]) -> Option<(usize, usize, String)> {
    let title = s.title.to_lowercase();
    let body = s.own.to_lowercase();
    let mut total = 0;
    let mut has = 0;
    for spelt in words {
        let said = spelt.iter().map(|w| body.matches(w.as_str()).count()).sum::<usize>().min(5);
        let named = if words::says(&title, spelt) { 10 } else { 0 };
        if said + named > 0 {
            has += 1;
        }
        total += said + named;
    }
    if has == 0 {
        return None;
    }
    // The line that says most of them, past the heading.
    let line = s
        .own
        .lines()
        .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
        .max_by_key(|l| {
            let l = l.to_lowercase();
            words.iter().filter(|spelt| words::says(&l, spelt)).count()
        })
        .unwrap_or("");
    let line: String = line.trim().chars().take(100).collect();
    Some((has, total, line))
}

/// The sections that say the most of `words`, best first, and how many of them that is: all
/// of them when any section says them all (T-0415).
fn search(words: &[String]) -> (Vec<(String, String, String)>, usize) {
    let words: Vec<Vec<String>> = words.iter().map(|w| words::spellings(w)).collect();
    // The changelog says everything once more, as history: not what a search is after.
    let mut all: Vec<Section> =
        spec().into_iter().filter(|s| !s.reference.starts_with("§21")).collect();
    all.extend(primer());
    all.extend(decisions());
    for name in examples() {
        for (file, body) in example_files(name) {
            let reference = format!("examples show {name} {file}");
            let title = format!("{name}/{file}");
            all.push(Section { reference, title, own: body.clone(), whole: body });
        }
    }
    let mut hits: Vec<(usize, usize, String, String, String)> = all
        .into_iter()
        .filter_map(|s| {
            let (has, score, line) = score(&s, &words)?;
            // What the language is, before why it was decided or how it is used.
            let first = s.reference.starts_with('§') || s.reference == "primer";
            Some((has, score + if first { 5 } else { 0 }, s.reference, s.title, line))
        })
        .collect();
    let most = hits.iter().map(|h| h.0).max().unwrap_or(0);
    hits.retain(|h| h.0 == most);
    // Stable, so equal scores keep the order above: specification first.
    hits.sort_by_key(|h| std::cmp::Reverse(h.1));
    (hits.into_iter().take(12).map(|(_, _, r, t, l)| (r, t, l)).collect(), most)
}

fn json(value: serde_json::Value) {
    println!("{value}");
}

/// `dz doc …`, with `--format=json` for a tool.
pub fn doc(args: &[String]) -> ExitCode {
    let as_json = args.iter().any(|a| a == "--format=json");
    let args: Vec<String> = args.iter().filter(|a| *a != "--format=json").cloned().collect();
    match args.first().map(String::as_str) {
        None => print!("{}", index()),
        Some("primer") if args.len() == 1 => {
            let whole = text("docs/primer.md").unwrap_or_default();
            if as_json {
                json(serde_json::json!({ "reference": "primer", "text": whole }));
            } else {
                print!("{whole}");
            }
        }
        Some("search") => {
            if args.len() < 2 {
                eprintln!("error: `dz doc search` needs the words to look for");
                return ExitCode::FAILURE;
            }
            let (hits, most) = search(&args[1..]);
            if as_json {
                let hits: Vec<_> = hits
                    .iter()
                    .map(|(r, t, l)| serde_json::json!({ "reference": r, "title": t, "line": l }))
                    .collect();
                json(serde_json::Value::Array(hits));
            } else {
                let asked = args.len() - 1;
                if !hits.is_empty() && most < asked {
                    println!("nothing says all {asked} of those words; these say {most}:\n");
                }
                for (reference, title, line) in &hits {
                    let read = match reference.strip_prefix("examples ") {
                        Some(rest) => format!("dz examples {rest}"),
                        None => format!("dz doc {reference}"),
                    };
                    println!("{read:<28} {title}\n    {line}");
                }
            }
            if hits.is_empty() {
                eprintln!("nothing says any of those words");
                return ExitCode::FAILURE;
            }
        }
        Some(_) => {
            let wanted = args.join(" ");
            let found = find(&wanted);
            if as_json {
                let found: Vec<_> = found
                    .iter()
                    .map(|s| {
                        serde_json::json!({
                            "reference": s.reference, "title": s.title, "text": s.whole
                        })
                    })
                    .collect();
                json(serde_json::Value::Array(found));
            } else {
                match found.as_slice() {
                    [one] => print!("{}", one.whole),
                    many => {
                        for s in many {
                            println!("{:<8} {}", s.reference, s.title);
                        }
                    }
                }
            }
            if found.is_empty() {
                eprintln!("error: nothing is called `{wanted}`; try `dz doc search {wanted}`");
                return ExitCode::FAILURE;
            }
        }
    }
    ExitCode::SUCCESS
}

/// `dz examples`, and `dz examples show <name> [file]`.
pub fn examples_command(args: &[String]) -> ExitCode {
    match args {
        [] => {
            for name in examples() {
                println!("{name:<12} {}", about(name));
            }
            println!("\n`dz examples show <name> [file]` prints one.");
            ExitCode::SUCCESS
        }
        [show, name, rest @ ..] if show == "show" && rest.len() <= 1 => {
            let files = example_files(name);
            if files.is_empty() {
                eprintln!("error: there is no example `{name}`; `dz examples` lists them");
                return ExitCode::FAILURE;
            }
            if let Some(wanted) = rest.first() {
                let Some((_, body)) =
                    files.iter().find(|(f, _)| f == wanted || *f == format!("src/{wanted}"))
                else {
                    let has: Vec<&str> = files.iter().map(|(f, _)| *f).collect();
                    eprintln!("error: `{name}` has no `{wanted}`; it has {}", has.join(", "));
                    return ExitCode::FAILURE;
                };
                print!("{body}");
                return ExitCode::SUCCESS;
            }
            // Its C libraries are fetched with git by the recipes printed here, so the files
            // are the whole example.
            for (file, body) in &files {
                println!("==> {file} <==\n{body}");
            }
            ExitCode::SUCCESS
        }
        _ => {
            eprintln!("error: `dz examples` takes nothing, or `show <name> [file]`");
            ExitCode::FAILURE
        }
    }
}
