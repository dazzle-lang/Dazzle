//! `dz query` and `dz rename` (T-0063): the language server's answers for whoever has a
//! shell rather than a client.
//!
//! What an agent's own text search cannot do is follow a name to what it means: the `health`
//! of `Player` and not of `Enemy`, a trait's method and every implementation of it. The
//! answers are `dz_lsp::ide`'s, the same the editor gives. What this adds is asking by name
//! (`Player::hit`) as well as by place (`src/main.dz:12:9`), and a rename that is tried
//! against the checker before a file is written.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dz_driver::{Analysis, Mode};
use dz_lsp::ide::{self, Decl, DeclKind, Outside};
use dz_project::ModuleId;
use dz_span::{FileId, Span};
use serde_json::{json, Value};

use crate::project::Loaded;

const QUERY_USAGE: &str = "usage:
    dz query <target>              what it is: where it is declared, its signature and comment
    dz query references <target>   every use of it, and which function each is in
    dz query outline <file>        the declarations in a file, with their lines
    dz query uses                  what the project touches outside itself, and where: files,
                                   other programs, the environment, the input, threads, the
                                   time, randomness, C code, and the libraries it is built with
    dz query uses <library>        what the project uses of a library, or of a C header, and where

    <target> is a name, `hit`, `Player::hit` or `game::Player::hit`, a name as the program
    writes it, `rl::Window`, a dependency, `rl`, or a place, `src/main.dz:12:9` (as
    diagnostics print it) or `src/main.dz:12:health`

    --path <dir>                   the project (default: here)
    --format=json                  the same, as JSON";

const RENAME_USAGE: &str = "usage:
    dz rename <target> <new name>  rename it everywhere it is used
    dz rename --dry-run …          say what would change, and change nothing

    <target> as `dz query` takes it. The renamed program is checked first, and nothing is
    written when it would have errors the program does not have now. Comments, and `#if`
    branches this build leaves out, are not read: search for the old name there. Only the
    project's own files and those of what it depends on are: a project that depends on this
    one is renamed in from there.

    --path <dir>                   the project (default: here)";

struct Args {
    words: Vec<String>,
    path: String,
    json: bool,
    dry_run: bool,
}

fn parse(args: &[String], usage: &str, rename: bool) -> Result<Args, ExitCode> {
    let mut out = Args { words: Vec::new(), path: ".".to_owned(), json: false, dry_run: false };
    let mut rest = args.iter();
    let wrong = |what: String| {
        eprintln!("error: {what}\n\n{usage}");
        Err(ExitCode::FAILURE)
    };
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--format=json" if !rename => out.json = true,
            "--dry-run" if rename => out.dry_run = true,
            "--path" => match rest.next() {
                Some(p) => out.path = p.clone(),
                None => return wrong("`--path` needs a folder".to_owned()),
            },
            "--help" | "-h" => {
                println!("{usage}");
                return Err(ExitCode::SUCCESS);
            }
            other if other.starts_with("--") => return wrong(format!("unknown option `{other}`")),
            other => out.words.push(other.to_owned()),
        }
    }
    Ok(out)
}

fn load(path: &str) -> Result<Loaded, ExitCode> {
    Loaded::at(path).map_err(|e| {
        eprintln!("error: {e}");
        ExitCode::FAILURE
    })
}

// ---------------------------------------------------------------------------
// what a target names
// ---------------------------------------------------------------------------

/// A declaration by its path, `game::Player::hit`.
struct Named {
    path: String,
    file: FileId,
    decl: Decl,
}

/// The name each module is written by from the project: its dependency key.
fn module_keys(a: &Analysis) -> HashMap<ModuleId, String> {
    let Some(ws) = &a.ws else { return HashMap::new() };
    let root = ws.module(ws.root);
    ws.modules()
        .map(|m| {
            let alias = root.deps.iter().find(|d| d.module == m.id).map(|d| d.alias.clone());
            (m.id, alias.unwrap_or_else(|| m.name.clone()))
        })
        .collect()
}

/// Every declaration in every Dazzle file, with its path. An `impl`'s members are under the
/// type it is for, which is how a person names them.
fn declarations(a: &Analysis) -> Vec<Named> {
    fn walk(file: FileId, prefix: &str, decls: Vec<Decl>, out: &mut Vec<Named>) {
        for mut d in decls {
            let children = std::mem::take(&mut d.children);
            if d.kind == DeclKind::Impl {
                let owner = d.impl_for.clone().unwrap_or_default();
                walk(file, &format!("{prefix}::{owner}"), children, out);
                continue;
            }
            let path = format!("{prefix}::{}", d.name);
            walk(file, &path, children, out);
            out.push(Named { path, file, decl: d });
        }
    }
    let keys = module_keys(a);
    let mut out = Vec::new();
    for (m, files) in &a.files {
        let key = keys.get(m).cloned().unwrap_or_default();
        for f in files {
            let decls = ide::decls(a.map.get(f.file).text(), &f.ast);
            walk(f.file, &key, decls, &mut out);
        }
    }
    out.sort_by_key(|n| (n.file, n.decl.name_span.start));
    out
}

fn names(path: &str, asked: &str) -> bool {
    path == asked || path.strip_suffix(asked).is_some_and(|head| head.ends_with("::"))
}

/// A target found.
enum Target {
    /// Where its name is written, which is what every query of a Dazzle name starts from.
    Place { file: FileId, offset: u32 },
    /// What has no name in a Dazzle file to start from: a dependency, and what a C header
    /// declares (T-1638).
    Named(Box<ide::Named>),
}

/// `src/main.dz`, as given on the command line, among the analysed files.
fn file_named(loaded: &Loaded, name: &str) -> Result<FileId, String> {
    let a = &loaded.analysis;
    let wanted = Path::new(name);
    let absolute = |p: &Path| std::fs::canonicalize(p).ok();
    let given = [Some(wanted.to_owned()), loaded.root.as_ref().map(|r| r.join(wanted))]
        .into_iter()
        .flatten()
        .find_map(|p| absolute(&p));
    let found = a
        .files
        .values()
        .flatten()
        .map(|f| f.file)
        .find(|f| given.is_some() && absolute(a.map.get(*f).path()) == given);
    found.ok_or_else(|| format!("`{name}` is not a source file of this project"))
}

/// `file:line:column` or `file:line:name`; `None` when `asked` is not of that shape.
fn place(loaded: &Loaded, asked: &str) -> Option<Result<Target, String>> {
    let mut parts = asked.rsplitn(3, ':');
    let (last, line, file) = (parts.next()?, parts.next()?, parts.next()?);
    let line: usize = line.parse().ok()?;
    Some((|| {
        let file = file_named(loaded, file)?;
        let source = loaded.analysis.map.get(file);
        let text = line
            .checked_sub(1)
            .and_then(|l| source.line_text(l).map(|t| (l, t)))
            .ok_or_else(|| format!("there is no line {line}"))?;
        let (index, text) = text;
        let start = source.line_range(index).map_or(0, |r| r.start);
        let within = match last.parse::<usize>() {
            // A column counts characters, as diagnostics print it.
            Ok(column) => text
                .char_indices()
                .nth(column.saturating_sub(1))
                .map(|(i, _)| i)
                .ok_or_else(|| format!("line {line} has no column {column}"))?,
            Err(_) => {
                let lexed = dz_lex::lex(file, source.text()).tokens;
                lexed
                    .iter()
                    .find(|t| {
                        t.span.start as usize >= start
                            && (t.span.end as usize) <= start + text.len()
                            && t.text(source.text()) == last
                    })
                    .map(|t| t.span.start as usize - start)
                    .ok_or_else(|| format!("line {line} does not say `{last}`"))?
            }
        };
        Ok(Target::Place { file, offset: (start + within) as u32 })
    })())
}

/// What `asked` names as the program writes it, `rl::Window` or `rl` alone: by its names for
/// what it depends on, which are not the ones that `declarations` has (spec §3.2).
fn as_written(loaded: &Loaded, asked: &str) -> Result<Option<Target>, String> {
    let a = &loaded.analysis;
    let path: Vec<&str> = asked.split("::").collect();
    let mut found = ide::named(a, &path);
    if found.len() > 1 {
        let list: Vec<String> = found
            .iter()
            .filter_map(|n| {
                let (file, span) = n.declared.or(n.definition)?;
                let (file, line, _) = position(loaded, file, span.start);
                Some(format!("    {file}:{line}"))
            })
            .collect();
        return Err(format!(
            "`{asked}` names one thing in one file and another in another; give a place:\n{}",
            list.join("\n")
        ));
    }
    let Some(one) = found.pop() else { return Ok(None) };
    let dazzle = |f: FileId| a.files.values().flatten().any(|s| s.file == f);
    Ok(Some(match one.definition.filter(|(f, _)| !one.is_module && dazzle(*f)) {
        Some((file, span)) => Target::Place { file, offset: span.start },
        None => Target::Named(Box::new(one)),
    }))
}

/// What `asked` names. Several declarations of one name are listed rather than guessed at,
/// unless they are one thing under two paths, as a struct and its constructor are.
fn target(loaded: &Loaded, asked: &str) -> Result<Target, String> {
    if let Some(found) = place(loaded, asked) {
        return found;
    }
    let a = &loaded.analysis;
    let all = declarations(a);
    let mut found: Vec<&Named> = all.iter().filter(|n| n.path == asked).collect();
    if found.is_empty() {
        found = all.iter().filter(|n| names(&n.path, asked)).collect();
    }
    // The project's own over a dependency's of the same name, and a dependency's over `std`'s.
    if let Some(ws) = &a.ws {
        let files = |m| a.files.get(&m).into_iter().flatten().map(|f| f.file).collect::<Vec<_>>();
        let own = files(ws.root);
        if found.iter().any(|n| own.contains(&n.file)) {
            found.retain(|n| own.contains(&n.file));
        } else if let Some(t) = as_written(loaded, asked)? {
            return Ok(t);
        }
        let std = files(ws.prelude);
        if found.iter().any(|n| !std.contains(&n.file)) {
            found.retain(|n| !std.contains(&n.file));
        }
    }
    let at = |n: &Named| Target::Place { file: n.file, offset: n.decl.name_span.start };
    let mut distinct: Vec<(&Named, Vec<(FileId, Span)>)> = Vec::new();
    for n in found {
        let uses = ide::references(a, n.file, n.decl.name_span.start, true);
        let known = !uses.is_empty() && distinct.iter().any(|(_, u)| *u == uses);
        if !known {
            distinct.push((n, uses));
        }
    }
    match distinct.as_slice() {
        [] => Err(format!(
            "nothing in this project is called `{asked}`; `dz api search {asked}` looks wider, \
             and a local is named by its place, `file:line:{asked}`"
        )),
        [(one, _)] => Ok(at(one)),
        several => {
            let list: Vec<String> = several
                .iter()
                .map(|(n, _)| {
                    let (file, line, _) = position(loaded, n.file, n.decl.name_span.start);
                    format!("    {}   ({file}:{line})", n.path)
                })
                .collect();
            Err(format!(
                "`{asked}` names several things; give more of the path, or a place:\n{}",
                list.join("\n")
            ))
        }
    }
}

/// The file, line and column of an offset, as diagnostics print them.
fn position(loaded: &Loaded, file: FileId, offset: u32) -> (String, u32, u32) {
    let source = loaded.analysis.map.get(file);
    let at = source.location(offset as usize);
    (loaded.shown(source.path()), at.line, at.column)
}

/// The innermost declaration whose body holds `offset`.
fn inside(all: &[Named], file: FileId, offset: u32) -> Option<&Named> {
    all.iter()
        .filter(|n| n.file == file && n.decl.name_span.start != offset)
        .filter(|n| n.decl.span.start <= offset && offset < n.decl.span.end)
        .min_by_key(|n| n.decl.span.end - n.decl.span.start)
}

// ---------------------------------------------------------------------------
// dz query
// ---------------------------------------------------------------------------

pub fn query(args: &[String]) -> ExitCode {
    let args = match parse(args, QUERY_USAGE, false) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let words: Vec<&str> = args.words.iter().map(String::as_str).collect();
    if words.is_empty() {
        println!("{QUERY_USAGE}");
        return ExitCode::FAILURE;
    }
    let loaded = match load(&args.path) {
        Ok(l) => l,
        Err(code) => return code,
    };
    loaded.note_errors();
    let done = match words.as_slice() {
        ["outline", file] => outline(&loaded, file, args.json),
        ["references", asked] => references(&loaded, asked, args.json),
        ["uses"] => uses(&loaded, args.json),
        ["uses", library] => uses_of(&loaded, library, args.json),
        [asked] if !matches!(*asked, "outline" | "references") => show(&loaded, asked, args.json),
        ["outline"] => {
            eprintln!("error: `dz query outline` needs a file: `dz query outline src/main.dz`");
            return ExitCode::FAILURE;
        }
        ["references"] => {
            eprintln!(
                "error: `dz query references` needs a name or a place: `dz query references hit`"
            );
            return ExitCode::FAILURE;
        }
        _ => {
            eprintln!("error: ask about one thing\n\n{QUERY_USAGE}");
            return ExitCode::FAILURE;
        }
    };
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

/// Hover's Markdown as plain text.
fn plain(markdown: &str) -> String {
    let kept: Vec<&str> = markdown.lines().filter(|l| !l.starts_with("```")).collect();
    kept.join("\n")
}

fn show(loaded: &Loaded, asked: &str, as_json: bool) -> Result<(), String> {
    let (definition, hover) = match target(loaded, asked)? {
        Target::Place { file, offset } => {
            let info = ide::info_at(&loaded.analysis, file, offset)
                .ok_or_else(|| format!("nothing is known about `{asked}`"))?;
            (info.definition, info.hover)
        }
        Target::Named(n) => (n.definition, n.hover),
    };
    let defined = definition.map(|(f, s)| position(loaded, f, s.start));
    let hover = hover.map(|h| plain(&h)).unwrap_or_default();
    if as_json {
        let out = json!({
            "what": hover,
            "file": defined.as_ref().map(|d| &d.0),
            "line": defined.as_ref().map(|d| d.1),
            "column": defined.as_ref().map(|d| d.2),
        });
        println!("{out}");
        return Ok(());
    }
    if let Some((file, line, column)) = defined {
        println!("declared at {file}:{line}:{column}\n");
    }
    println!("{hover}");
    Ok(())
}

fn references(loaded: &Loaded, asked: &str, as_json: bool) -> Result<(), String> {
    let a = &loaded.analysis;
    let (declared, mut uses) = match target(loaded, asked)? {
        Target::Place { file, offset } => (
            ide::info_at(a, file, offset).and_then(|i| i.definition),
            ide::references(a, file, offset, true),
        ),
        Target::Named(n) => (n.declared, n.uses),
    };
    // A C header is not among the files that uses are looked for in.
    let in_c = |f: FileId| a.map.get(f).path().extension().is_some_and(|x| x != "dz");
    if let Some(d) = declared.filter(|d| in_c(d.0) && !uses.contains(d)) {
        uses.insert(0, d);
    }
    if uses.is_empty() {
        return Err(format!("`{asked}` does not name anything with uses to follow"));
    }
    let all = declarations(a);
    let rows: Vec<Value> = uses
        .iter()
        .map(|&(file, span)| {
            let source = a.map.get(file);
            let (path, line, column) = position(loaded, file, span.start);
            let index = source.line_index(span.start as usize);
            let text = source.line_text(index).unwrap_or("").trim();
            json!({
                "file": path,
                "line": line,
                "column": column,
                "in": inside(&all, file, span.start).map(|n| &n.path),
                "declaration": declared == Some((file, span)),
                "text": text,
            })
        })
        .collect();
    if as_json {
        println!("{}", Value::Array(rows));
        return Ok(());
    }
    for r in &rows {
        let what = match (r["declaration"].as_bool(), r["in"].as_str()) {
            (Some(true), _) => "  (declaration)".to_owned(),
            (_, Some(f)) => format!("  in {f}"),
            _ => String::new(),
        };
        let (file, text) = (r["file"].as_str().unwrap_or(""), r["text"].as_str().unwrap_or(""));
        println!("{file}:{}:{}{what}\n    {text}", r["line"], r["column"]);
    }
    let n = rows.len();
    println!("{n} place{}", if n == 1 { "" } else { "s" });
    Ok(())
}

fn outline(loaded: &Loaded, file: &str, as_json: bool) -> Result<(), String> {
    let id = file_named(loaded, file)?;
    let a = &loaded.analysis;
    let source = a.map.get(id);
    let parsed = a.files.values().flatten().find(|f| f.file == id).ok_or("the file has no tree")?;
    fn rows(source: &dz_span::SourceFile, depth: usize, decls: &[Decl], out: &mut Vec<Value>) {
        for d in decls {
            let line = source.location(d.name_span.start as usize).line;
            out.push(json!({"line": line, "depth": depth, "signature": d.header}));
            rows(source, depth + 1, &d.children, out);
        }
    }
    let mut out = Vec::new();
    rows(source, 0, &ide::decls(source.text(), &parsed.ast), &mut out);
    if as_json {
        println!("{}", Value::Array(out));
        return Ok(());
    }
    for r in out {
        let depth = r["depth"].as_u64().unwrap_or(0) as usize;
        let signature = r["signature"].as_str().unwrap_or("");
        let line = r["line"].as_u64().unwrap_or(0);
        println!("{line:>5}  {}{signature}", "    ".repeat(depth));
    }
    Ok(())
}

/// Rows as lines of columns, each as wide as its widest.
fn columns(rows: &[[String; 3]], indent: &str) {
    let widest = |i: usize| rows.iter().map(|r| r[i].chars().count()).max().unwrap_or(0);
    let (a, b) = (widest(0), widest(1));
    for [x, y, z] in rows {
        println!("{}", format!("{indent}{x:<a$}  {y:<b$}  {z}").trim_end());
    }
}

/// Where a place is, and the function it is in.
fn at(loaded: &Loaded, all: &[Named], file: FileId, span: Span) -> (String, u32, u32, Value) {
    let (path, line, column) = position(loaded, file, span.start);
    (path, line, column, json!(inside(all, file, span.start).map(|n| &n.path)))
}

fn place_of(row: &Value) -> [String; 2] {
    let file = row["file"].as_str().unwrap_or("");
    let inside = row["in"].as_str().map(|f| format!("in {f}")).unwrap_or_default();
    [format!("{file}:{}:{}", row["line"], row["column"]), inside]
}

fn uses(loaded: &Loaded, as_json: bool) -> Result<(), String> {
    let all = declarations(&loaded.analysis);
    let (touches, libraries) = ide::uses(&loaded.analysis);
    let kind = |w: &Outside| match w {
        Outside::Files => "files",
        Outside::Programs => "programs",
        Outside::Environment => "environment",
        Outside::Input => "input",
        Outside::Threads => "threads",
        Outside::Time => "time",
        Outside::Randomness => "randomness",
        Outside::C => "c",
    };
    let rows: Vec<Value> = touches
        .iter()
        .map(|t| {
            let (file, line, column, inside) = at(loaded, &all, t.file, t.span);
            json!({
                "touches": kind(&t.what),
                "by": t.by,
                "file": file,
                "line": line,
                "column": column,
                "in": inside,
            })
        })
        .collect();
    if as_json {
        let libraries: Vec<Value> = libraries
            .iter()
            .map(|l| {
                json!({
                    "name": l.name,
                    "places": l.places,
                    "touches": l.touches.iter().map(kind).collect::<Vec<_>>(),
                })
            })
            .collect();
        println!("{}", json!({"places": rows, "libraries": libraries}));
        return Ok(());
    }
    // C may do anything, so it is never said to touch nothing.
    let named = |w: &Outside| match w {
        Outside::C => "C code, which may do anything".to_owned(),
        other => other.name().to_owned(),
    };
    let mut first = true;
    let mut heading = |text: &str| {
        println!("{}{text}", if first { "" } else { "\n" });
        first = false;
    };
    let mut kinds: Vec<Outside> = touches.iter().map(|t| t.what).collect();
    kinds.dedup();
    for what in kinds {
        heading(&named(&what));
        let of = touches.iter().zip(&rows).filter(|(t, _)| t.what == what);
        let lines: Vec<[String; 3]> = of
            .map(|(t, r)| {
                let [place, inside] = place_of(r);
                [place, t.by.clone(), inside]
            })
            .collect();
        columns(&lines, "    ");
    }
    if !libraries.is_empty() {
        heading("libraries");
        let lines: Vec<[String; 3]> = libraries
            .iter()
            .map(|l| {
                let s = if l.places == 1 { "" } else { "s" };
                let places = format!("{} place{s}", l.places);
                let touched: Vec<String> = l.touches.iter().map(named).collect();
                let touched = match touched.is_empty() {
                    true => "touches nothing outside itself".to_owned(),
                    false => format!("touches {}", touched.join(", ")),
                };
                [l.name.clone(), places, touched]
            })
            .collect();
        columns(&lines, "    ");
    }
    if touches.is_empty() && libraries.is_empty() {
        println!("nothing outside the program, and no library");
    }
    Ok(())
}

fn uses_of(loaded: &Loaded, library: &str, as_json: bool) -> Result<(), String> {
    let all = declarations(&loaded.analysis);
    let found =
        ide::uses_of(&loaded.analysis, library).map_err(|known| match known.as_slice() {
            [] => format!("`{library}` is no library of this project, which has none"),
            _ => format!(
                "`{library}` is no library of this project, which has `{}`; \
             `dz query references {library}` follows any other name",
                known.join("`, `")
            ),
        })?;
    let rows: Vec<Value> = found
        .iter()
        .map(|u| {
            let (file, line, column, inside) = at(loaded, &all, u.file, u.span);
            json!({"uses": u.thing, "file": file, "line": line, "column": column, "in": inside})
        })
        .collect();
    if as_json {
        println!("{}", Value::Array(rows));
        return Ok(());
    }
    let mut last = None;
    for (i, u) in found.iter().enumerate() {
        if last == Some(&u.thing) {
            continue;
        }
        last = Some(&u.thing);
        println!("{}", u.thing);
        let same = found[i..].iter().zip(&rows[i..]).take_while(|(o, _)| o.thing == u.thing);
        let lines: Vec<[String; 3]> = same
            .map(|(_, r)| {
                let [place, inside] = place_of(r);
                [place, inside, String::new()]
            })
            .collect();
        columns(&lines, "    ");
    }
    let n = found.len();
    println!("{n} place{}", if n == 1 { "" } else { "s" });
    Ok(())
}

// ---------------------------------------------------------------------------
// dz rename
// ---------------------------------------------------------------------------

pub fn rename(args: &[String]) -> ExitCode {
    let args = match parse(args, RENAME_USAGE, true) {
        Ok(a) => a,
        Err(code) => return code,
    };
    let [asked, new] = args.words.as_slice() else {
        eprintln!("error: say what to rename, and its new name\n\n{RENAME_USAGE}");
        return ExitCode::FAILURE;
    };
    let loaded = match load(&args.path) {
        Ok(l) => l,
        Err(code) => return code,
    };
    match renamed(&loaded, asked, new, args.dry_run) {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn renamed(loaded: &Loaded, asked: &str, new: &str, dry_run: bool) -> Result<(), String> {
    let a = &loaded.analysis;
    // A tree with a syntax error is a guess, and a rename through it would miss uses.
    if !a.parsed_cleanly {
        return Err("the project has syntax errors; fix them first (`dz check`)".to_owned());
    }
    let (file, offset) = match target(loaded, asked)? {
        Target::Place { file, offset } => (file, offset),
        Target::Named(n) if n.is_module => {
            return Err(format!(
                "`{asked}` is a dependency, whose name is its key in `dazzle.toml`: change it \
                 there, and in the places that `dz query references {asked}` lists"
            ));
        }
        Target::Named(n) => match (n.uses.first(), n.definition) {
            (Some((file, span)), _) => (*file, span.start),
            (None, d) => {
                let at = d.map(|(f, s)| position(loaded, f, s.start).0).unwrap_or_default();
                return Err(format!(
                    "`{asked}` is declared in `{at}`, which is not Dazzle's to change"
                ));
            }
        },
    };
    let spans = ide::rename(a, file, offset, new)?;
    let mut by_file: BTreeMap<FileId, Vec<Span>> = BTreeMap::new();
    for (file, span) in &spans {
        by_file.entry(*file).or_default().push(*span);
    }

    // The text each file would have.
    let mut texts: BTreeMap<PathBuf, String> = BTreeMap::new();
    for (file, text) in ide::renamed_texts(a, &spans, new) {
        let source = a.map.get(file);
        let path = std::fs::canonicalize(source.path())
            .map_err(|e| format!("cannot change {}: {e}", source.path().display()))?;
        if ide::not_ours(&path) {
            return Err(format!(
                "`{asked}` is used in {}, a fetched dependency, which is not yours to change",
                path.display()
            ));
        }
        texts.insert(path, text);
    }
    for spans in by_file.values_mut() {
        spans.sort_by_key(|s| s.start);
        spans.dedup();
    }

    // Tried on the checker before anything is written: a name already taken is an error the
    // program did not have, and one that now hides another changes what a place means.
    let manifest = loaded.root.as_ref().ok_or("there is no project here")?.join("dazzle.toml");
    let overlay = |p: &Path| texts.get(&std::fs::canonicalize(p).ok()?).cloned();
    let after = dz_driver::analyse_with(&manifest, &overlay, Mode::Editor);
    match ide::rename_breaks(a, &after, &spans, new) {
        None => {}
        Some(ide::Broken::Error(_)) => {
            dz_diag::emit_to_stderr(&after.map, &after.diags);
            return Err(format!(
                "renaming to `{new}` would cause the errors above; nothing changed"
            ));
        }
        Some(ide::Broken::Meaning(file, span)) => {
            let (path, line, column) = position(loaded, file, span.start);
            return Err(format!(
                "renaming to `{new}` would change what {path}:{line}:{column} means: another \
                 `{new}` is in scope there; nothing changed"
            ));
        }
    }

    for (file, spans) in &by_file {
        for span in spans {
            let (path, line, column) = position(loaded, *file, span.start);
            println!("{path}:{line}:{column}");
        }
    }
    let places: usize = by_file.values().map(Vec::len).sum();
    let s = if places == 1 { "" } else { "s" };
    let f = if by_file.len() == 1 { "" } else { "s" };
    if dry_run {
        println!("would change {places} place{s} in {} file{f}", by_file.len());
        return Ok(());
    }
    for (path, text) in &texts {
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    println!("changed {places} place{s} in {} file{f}", by_file.len());
    Ok(())
}
