//! `dz query` and `dz rename` (T-0063): the language server's answers for whoever has a
//! shell rather than a client.
//!
//! What an agent's own text search cannot do is follow a name to what it means: the `health`
//! of `Player` and not of `Enemy`, a trait's method and every implementation of it. The
//! answers are `dz_lsp::ide`'s, the same the editor gives. What this adds is asking by name
//! (`Player::hit`) as well as by place (`src/main.dz:12:9`), and a rename that is tried
//! against the checker before a file is written.

use std::collections::{BTreeMap, HashMap};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use dz_driver::{Analysis, Mode};
use dz_lsp::ide::{self, Decl, DeclKind};
use dz_project::ModuleId;
use dz_span::{FileId, Span};
use serde_json::{json, Value};

use crate::project::Loaded;

const QUERY_USAGE: &str = "usage:
    dz query <target>              what it is: where it is declared, its signature and comment
    dz query references <target>   every use of it, and which function each is in
    dz query outline <file>        the declarations in a file, with their lines

    <target> is a name, `hit`, `Player::hit` or `game::Player::hit`, or a place,
    `src/main.dz:12:9` (as diagnostics print it) or `src/main.dz:12:health`

    --path <dir>                   the project (default: here)
    --format=json                  the same, as JSON";

const RENAME_USAGE: &str = "usage:
    dz rename <target> <new name>  rename it everywhere it is used
    dz rename --dry-run …          say what would change, and change nothing

    <target> as `dz query` takes it. The renamed program is checked first, and nothing is
    written when it would have errors the program does not have now. Comments, and `#if`
    branches this build leaves out, are not read: search for the old name there.

    --path <dir>                   the project (default: here)";

macro_rules! say {
    ($($t:tt)*) => {{
        let _ = writeln!(std::io::stdout(), $($t)*);
    }};
}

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

/// A target found: where its name is written, which is what every query starts from.
struct Target {
    file: FileId,
    offset: u32,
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
        Ok(Target { file, offset: (start + within) as u32 })
    })())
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
        }
        let std = files(ws.prelude);
        if found.iter().any(|n| !std.contains(&n.file)) {
            found.retain(|n| !std.contains(&n.file));
        }
    }
    let at = |n: &Named| Target { file: n.file, offset: n.decl.name_span.start };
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
        [asked] if !matches!(*asked, "outline" | "references") => show(&loaded, asked, args.json),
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
    let t = target(loaded, asked)?;
    let info = ide::info_at(&loaded.analysis, t.file, t.offset)
        .ok_or_else(|| format!("nothing is known about `{asked}`"))?;
    let defined = info.definition.map(|(f, s)| position(loaded, f, s.start));
    let hover = info.hover.map(|h| plain(&h)).unwrap_or_default();
    if as_json {
        let out = json!({
            "what": hover,
            "file": defined.as_ref().map(|d| &d.0),
            "line": defined.as_ref().map(|d| d.1),
            "column": defined.as_ref().map(|d| d.2),
        });
        say!("{out}");
        return Ok(());
    }
    if let Some((file, line, column)) = defined {
        say!("declared at {file}:{line}:{column}\n");
    }
    say!("{hover}");
    Ok(())
}

fn references(loaded: &Loaded, asked: &str, as_json: bool) -> Result<(), String> {
    let t = target(loaded, asked)?;
    let a = &loaded.analysis;
    let declared = ide::info_at(a, t.file, t.offset).and_then(|i| i.definition);
    let uses = ide::references(a, t.file, t.offset, true);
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
        say!("{}", Value::Array(rows));
        return Ok(());
    }
    for r in &rows {
        let what = match (r["declaration"].as_bool(), r["in"].as_str()) {
            (Some(true), _) => "  (declaration)".to_owned(),
            (_, Some(f)) => format!("  in {f}"),
            _ => String::new(),
        };
        let (file, text) = (r["file"].as_str().unwrap_or(""), r["text"].as_str().unwrap_or(""));
        say!("{file}:{}:{}{what}\n    {text}", r["line"], r["column"]);
    }
    let n = rows.len();
    say!("{n} place{}", if n == 1 { "" } else { "s" });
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
        say!("{}", Value::Array(out));
        return Ok(());
    }
    for r in out {
        let depth = r["depth"].as_u64().unwrap_or(0) as usize;
        let signature = r["signature"].as_str().unwrap_or("");
        let line = r["line"].as_u64().unwrap_or(0);
        say!("{line:>5}  {}{signature}", "    ".repeat(depth));
    }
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

/// Each error by its code and its line, which a rename moves neither of: not by how many
/// there are, since a rename may mend one and cause another (T-0830).
fn errors(a: &dz_driver::Analysis) -> Vec<(Option<&'static str>, PathBuf, u32)> {
    a.diags
        .iter()
        .filter(|d| d.severity == dz_diag::Severity::Error)
        .map(|d| {
            let at = d.labels.first().map(|l| {
                let f = a.map.get(l.file);
                (f.path().to_path_buf(), f.location(l.span.start as usize).line)
            });
            let (path, line) = at.unwrap_or_default();
            (d.code, path, line)
        })
        .collect()
}

fn renamed(loaded: &Loaded, asked: &str, new: &str, dry_run: bool) -> Result<(), String> {
    let a = &loaded.analysis;
    // A tree with a syntax error is a guess, and a rename through it would miss uses.
    if !a.parsed_cleanly {
        return Err("the project has syntax errors; fix them first (`dz check`)".to_owned());
    }
    let t = target(loaded, asked)?;
    let spans = ide::rename(a, t.file, t.offset, new)?;
    let mut by_file: BTreeMap<FileId, Vec<Span>> = BTreeMap::new();
    for (file, span) in &spans {
        by_file.entry(*file).or_default().push(*span);
    }

    // The text each file would have, last span first so the earlier offsets stay true
    // (invariant 2: the file as it is on disk, line endings and all).
    let cache = dz_project::user_cache_dir().and_then(|c| std::fs::canonicalize(c).ok());
    let mut texts: BTreeMap<PathBuf, (FileId, String)> = BTreeMap::new();
    for (file, spans) in &mut by_file {
        let source = a.map.get(*file);
        let path = std::fs::canonicalize(source.path())
            .map_err(|e| format!("cannot change {}: {e}", source.path().display()))?;
        if dz_project::fetch::is_pinned_checkout(&path)
            || cache.as_ref().is_some_and(|c| path.starts_with(c))
        {
            return Err(format!(
                "`{asked}` is used in {}, a fetched dependency, which is not yours to change",
                path.display()
            ));
        }
        spans.sort_by_key(|s| s.start);
        spans.dedup();
        let mut text = source.text().to_owned();
        for span in spans.iter().rev() {
            text.replace_range(span.range(), new);
        }
        texts.insert(path, (*file, text));
    }

    // Tried on the checker before anything is written: a name already taken is an error the
    // program did not have, and one that now hides another changes what a place means.
    let manifest = loaded.root.as_ref().ok_or("there is no project here")?.join("dazzle.toml");
    let overlay = |p: &Path| {
        let p = std::fs::canonicalize(p).ok()?;
        texts.get(&p).map(|(_, text)| text.clone())
    };
    let after = dz_driver::analyse_with(&manifest, &overlay, Mode::Editor);
    let (had, has) = (errors(a), errors(&after));
    if has.iter().any(|e| !had.contains(e)) {
        dz_diag::emit_to_stderr(&after.map, &after.diags);
        return Err(format!("renaming to `{new}` would cause the errors above; nothing changed"));
    }
    if let Some((file, span)) = ide::rename_changes_meaning(a, &after, &spans, new) {
        let (path, line, column) = position(loaded, file, span.start);
        return Err(format!(
            "renaming to `{new}` would change what {path}:{line}:{column} means: another `{new}` \
             is in scope there; nothing changed"
        ));
    }

    for (file, spans) in &by_file {
        for span in spans {
            let (path, line, column) = position(loaded, *file, span.start);
            say!("{path}:{line}:{column}");
        }
    }
    let places: usize = by_file.values().map(Vec::len).sum();
    let s = if places == 1 { "" } else { "s" };
    let f = if by_file.len() == 1 { "" } else { "s" };
    if dry_run {
        say!("would change {places} place{s} in {} file{f}", by_file.len());
        return Ok(());
    }
    for (path, (_, text)) in &texts {
        std::fs::write(path, text).map_err(|e| format!("cannot write {}: {e}", path.display()))?;
    }
    say!("changed {places} place{s} in {} file{f}", by_file.len());
    Ok(())
}
