//! Renaming (spec §17.4): every use of the name, or a refusal, and never a program that no
//! longer checks (T-0829).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Mutex;

use dz_driver::{analyse_with, Analysis, Mode};
use dz_lsp::ide::{self, Broken};
use dz_span::{FileId, Span};

fn project(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_rename_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"names\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
    dir.join("dazzle.toml")
}

fn analyse(manifest: &Path, texts: &BTreeMap<PathBuf, String>) -> Analysis {
    let changed = |p: &Path| texts.get(&std::fs::canonicalize(p).ok()?).cloned();
    analyse_with(manifest, &changed, Mode::Editor)
}

/// The analysis with `spans` renamed, on no file.
fn renamed(manifest: &Path, a: &Analysis, spans: &[(FileId, Span)], new: &str) -> Analysis {
    let texts = ide::renamed_texts(a, spans, new)
        .into_iter()
        .map(|(f, text)| (std::fs::canonicalize(a.map.get(f).path()).unwrap(), text))
        .collect();
    analyse(manifest, &texts)
}

/// Why the rename of the name at `offset` is not made, or how many places it changes.
fn rename(manifest: &Path, a: &Analysis, file: FileId, offset: u32) -> Result<usize, String> {
    let new = "zz_renamed";
    let spans = ide::rename(a, file, offset, new).map_err(|e| format!("not started: {e}"))?;
    let after = renamed(manifest, a, &spans, new);
    let broken = ide::rename_breaks(a, &after, &spans, new).map(|b| match b {
        Broken::Error(d) => {
            let at = d.primary_span().map(|(f, s)| {
                let f = after.map.get(f);
                let line = f.location(s.start as usize).line;
                format!("{line}: {}", f.text().lines().nth(line as usize - 1).unwrap_or("").trim())
            });
            format!("{} {} | {}", d.code.unwrap_or(""), d.message, at.unwrap_or_default())
        }
        Broken::Meaning(f, s) => {
            format!("meaning at {}", a.map.get(f).location(s.start as usize).line)
        }
    });
    broken.map_or(Ok(spans.len()), Err)
}

/// Each name `wanted` of the program is renamed in as many places as the text has it, and the
/// program still checks.
fn all_renamed(name: &str, text: &str, wanted: &[&str]) {
    let manifest = project(name, text);
    let a = analyse(&manifest, &BTreeMap::new());
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    let file = a.map.iter().find(|f| f.path().ends_with("main.dz")).unwrap().id();
    for w in wanted {
        let part = |c: char| c == '_' || c.is_alphanumeric();
        let places: Vec<usize> = text
            .match_indices(w)
            .map(|(at, _)| at)
            .filter(|at| !text[..*at].ends_with(part) && !text[at + w.len()..].starts_with(part))
            .collect();
        // From any of its places: a use is as good as the declaration.
        for at in &places {
            assert_eq!(rename(&manifest, &a, file, *at as u32), Ok(places.len()), "`{w}` at {at}");
        }
    }
    let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
}

#[test]
fn a_parameter_is_renamed_in_its_clauses() {
    all_renamed(
        "clauses",
        "struct Shelf {\n    pub books: List<String>\n}\n\nfn first(shelf: &Shelf, other: &Shelf) -> &String in shelf.books[*] {\n    let _ = other.books.len()\n    return &shelf.books[0]\n}\n\nfn empty(target: &mut Shelf) kills target.books@items, target.books[*] {\n    target.books.clear()\n}\n\non start() {\n    let mut s = Shelf{ books: List<String>() }\n    s.books.push(String(\"a\"))\n    println!(\"{}\", first(&s, &s))\n    empty(&mut s)\n}\n",
        &["shelf", "target", "books"],
    );
}

#[test]
fn a_field_is_renamed_in_ties_and_through_a_static() {
    all_renamed(
        "ties",
        "struct Log {\n    tie @lines = m_lines@items\n    pub m_lines: List<i32>\n\n    pub fn all(&self) -> &[]i32 in self@lines {\n        return m_lines[..]\n    }\n}\n\nstruct Unit {\n    pub seen: List<i32>\n}\n\nstatic KEPT: Unit = Unit{ seen: List<i32>() }\n\n#[main_thread]\nfn record(v: i32) kills KEPT.seen@items {\n    KEPT.seen.push(v)\n}\n\nfn forget(units: &mut List<Unit>) kills units[*].seen@items, units[*].seen[*] {\n    for &mut u in units {\n        u.seen.clear()\n    }\n}\n\non start() {\n    let l = Log{ m_lines: List<i32>() }\n    println!(\"{}\", l.all().len())\n    let mut us = List<Unit>()\n    forget(&mut us)\n    record(1)\n}\n",
        &["m_lines", "seen", "units", "KEPT"],
    );
}

/// A variant that carries the struct of its name is written with that name alone, so they are
/// one name (spec §7.5).
#[test]
fn a_struct_is_renamed_with_the_variant_that_carries_it() {
    all_renamed(
        "carried",
        "struct Hit {\n    pub n: i32\n}\n\nunion Event {\n    Hit\n    Miss {}\n}\n\nfn says(e: &Event) -> i32 {\n    switch e {\n        case Hit(h) { return h.n }\n        case Miss { return 0 }\n    }\n}\n\non start() {\n    let h = Hit{ n: 2 }\n    println!(\"{} {} {}\", h.n, says(&Event::Hit{ n: 1 }), says(&Event::Miss{}))\n}\n",
        &["Hit", "Miss"],
    );
}

/// What a clause or a `case` names is known to hover and go-to-definition too.
#[test]
fn a_name_in_a_clause_or_a_case_leads_to_its_declaration() {
    let text = "enum Mood {\n    Calm\n    Angry\n}\n\nfn first(xs: &List<i32>) -> &i32 in xs[*] {\n    return &xs[0]\n}\n\nfn says(m: Mood) -> i32 {\n    switch m {\n        case Calm { return 1 }\n        case Angry { return 2 }\n    }\n}\n\non start() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    println!(\"{} {}\", first(&xs), says(Mood::Calm))\n}\n";
    let manifest = project("leads", text);
    let a = analyse(&manifest, &BTreeMap::new());
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    let file = a.map.iter().find(|f| f.path().ends_with("main.dz")).unwrap().id();
    for (used, declared) in [("in xs[*]", "xs: &List"), ("case Angry", "Angry\n}")] {
        let at = text.find(used).unwrap() + used.find(' ').unwrap() + 1;
        let info = ide::info_at(&a, file, at as u32).unwrap_or_else(|| panic!("at `{used}`"));
        let (_, span) = info.definition.unwrap();
        assert_eq!(span.start as usize, text.find(declared).unwrap(), "at `{used}`");
    }
    let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
}

#[test]
fn a_variant_is_renamed_in_every_case() {
    all_renamed(
        "cases",
        "enum Mood {\n    Calm\n    Angry\n}\n\nunion Shape {\n    Circle{ r: f32 }\n    Dot {}\n}\n\nfn size(s: &Shape) -> f32 {\n    switch s {\n        case Circle(c) { return c.r }\n        case Dot { return 0.0 }\n    }\n}\n\nfn says(m: Mood) -> i32 {\n    return switch m {\n        case Calm { 1 }\n        case Angry { 2 }\n    }\n}\n\non start() {\n    println!(\"{} {}\", size(&Shape::Circle{ r: 1.0 }), size(&Shape::Dot{}))\n    println!(\"{} {}\", says(Mood::Calm), says(Mood::Angry))\n}\n",
        &["Circle", "Dot", "Calm", "Angry"],
    );
}

#[test]
fn a_parameter_is_renamed_where_a_call_names_it() {
    all_renamed(
        "labels",
        "struct Pen {\n    pub width: i32\n\n    pub Pen(thick: i32) {\n        width = thick\n    }\n\n    pub fn draw(&self, across: i32, down: i32 = 0) -> i32 {\n        return across * width + down\n    }\n}\n\nfn area(wide: i32, high: i32) -> i32 {\n    return wide * high\n}\n\non start() {\n    let p = Pen(thick: 2)\n    println!(\"{} {}\", area(high: 2, wide: 3), p.draw(1, down: 4))\n}\n",
        &["wide", "high", "down", "thick"],
    );
}

#[test]
fn a_virtual_method_is_renamed_with_its_overrides() {
    all_renamed(
        "virtuals",
        "struct Base {\n    pub n: i32\n\n    pub virtual fn act(&self) -> i32 {\n        return n\n    }\n}\n\nstruct Middle : Base {\n    pub m: i32\n}\n\nstruct Last : Middle {\n    pub override fn act(&self) -> i32 {\n        return m + Base::act(self)\n    }\n}\n\non start() {\n    let l = Last{ n: 1, m: 2 }\n    let b: &Base = &l\n    println!(\"{} {}\", b.act(), l.act())\n}\n",
        &["act"],
    );
}

/// A name a rename must not touch, or would break, is refused with the reason.
#[test]
fn a_rename_that_breaks_the_program_is_refused() {
    let text = "on start() {\n    let a = 1\n    let b = 2\n    println!(\"{} {}\", a, b)\n}\n";
    let manifest = project("taken", text);
    let a = analyse(&manifest, &BTreeMap::new());
    let file = a.map.iter().find(|f| f.path().ends_with("main.dz")).unwrap().id();
    let at = text.find("b = 2").unwrap() as u32;
    let spans = ide::rename(&a, file, at, "a").unwrap();
    let after = renamed(&manifest, &a, &spans, "a");
    assert!(matches!(ide::rename_breaks(&a, &after, &spans, "a"), Some(Broken::Error(_))));
    let main = text.find("start").unwrap() as u32;
    assert!(ide::rename(&a, file, main, "begin").unwrap_err().contains("is an event"));
    let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
}

/// Every name the programs of `tests/run` declare, renamed one at a time: how many are refused,
/// and why. Ignored: some four thousand analyses. `cargo test --release -p dz_lsp --test rename
/// -- --ignored --nocapture`, with `DZ_RENAME` a part of the programs' names to take only those.
#[test]
#[ignore]
fn every_declaration_of_every_program() {
    let run = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run");
    let only = std::env::var("DZ_RENAME").unwrap_or_default();
    let mut manifests: Vec<PathBuf> = std::fs::read_dir(run)
        .unwrap()
        .map(|e| e.unwrap().path().join("dazzle.toml"))
        .filter(|m| m.is_file() && m.to_string_lossy().contains(&only))
        .collect();
    manifests.sort();
    let (next, made) = (AtomicUsize::new(0), AtomicUsize::new(0));
    let refused = Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..std::thread::available_parallelism().map_or(4, |n| n.get()).min(12) {
            let work = || {
                while let Some(m) = manifests.get(next.fetch_add(1, Ordering::Relaxed)) {
                    let a = analyse(m, &BTreeMap::new());
                    if a.diags.has_errors() || !a.parsed_cleanly {
                        continue;
                    }
                    let project = m.parent().unwrap().file_name().unwrap().to_string_lossy();
                    for (file, span, what) in declared(&a, m.parent().unwrap()) {
                        match rename(m, &a, file, span.start) {
                            Ok(_) => drop(made.fetch_add(1, Ordering::Relaxed)),
                            Err(e) => {
                                let f = a.map.get(file);
                                let line = f.location(span.start as usize).line;
                                let name = &f.text()[span.range()];
                                let say = format!("{project}:{line} {what} `{name}`: {e}");
                                refused.lock().unwrap().push(say);
                            }
                        }
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let mut refused = refused.into_inner().unwrap();
    refused.sort();
    for r in &refused {
        println!("{r}");
    }
    println!("{} renamed, {} refused", made.into_inner(), refused.len());
}

/// Every declaration and every local of the project in `dir`, by the place it is named.
fn declared(a: &Analysis, dir: &Path) -> Vec<(FileId, Span, String)> {
    let mut out = Vec::new();
    fn walk(file: FileId, decls: &[ide::Decl], out: &mut Vec<(FileId, Span, String)>) {
        for d in decls {
            let kind = format!("{:?}", d.kind);
            if kind != "Impl" {
                out.push((file, d.name_span, kind));
            }
            walk(file, &d.children, out);
        }
    }
    let dir = std::fs::canonicalize(dir).unwrap();
    let ours = |f: FileId| {
        let path = a.map.get(f).path();
        path.extension().is_some_and(|x| x == "dz")
            && std::fs::canonicalize(path).is_ok_and(|p| p.starts_with(&dir))
    };
    for f in a.files.values().flatten().filter(|f| ours(f.file)) {
        walk(f.file, &ide::decls(a.map.get(f.file).text(), &f.ast), &mut out);
    }
    for (_, body) in a.hir.iter().flat_map(|h| h.bodies_and_closures()) {
        if !ours(body.file) {
            continue;
        }
        for l in &body.locals {
            let text = a.map.get(body.file).text();
            if text.get(l.span.range()) == Some(l.name.as_str()) && l.name != "self" {
                out.push((body.file, l.span, format!("{:?}", l.kind)));
            }
        }
    }
    out.sort_by_key(|(f, s, _)| (f.0, s.start));
    out.dedup_by_key(|(f, s, _)| (*f, *s));
    out
}

/// A thread's own, and what it is merged into, are one name (spec §22.3, D-0289).
#[test]
fn what_a_loop_gathers_into_is_renamed_in_its_body() {
    all_renamed(
        "gathered",
        "struct Found {\n    pub ids: List<i32>\n\n    pub fn look(&mut self, n: i32) kills self.ids@items {\n        parallel for i in 0..n into ids {\n            ids.push(i)\n        }\n    }\n}\n\nfn fill(given: &mut List<i32>) kills given@items {\n    parallel for i in 0..9 into given {\n        given.push(i)\n    }\n}\n\non start() {\n    let mut names = List<i32>([1])\n    let n = names.len()\n    parallel for i in 0..9 into names {\n        names.push(i)\n        names.push(i)\n    }\n    fill(&mut names)\n    let mut f = Found{ ids: List<i32>() }\n    f.look(3)\n    println!(\"{} {} {}\", names, n, f.ids)\n}\n",
        &["names", "given", "ids"],
    );
}
