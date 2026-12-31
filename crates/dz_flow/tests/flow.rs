//! Ownership tests (spec §6, §17.5).
//!
//! One file per rule in `tests/flow/`, each naming the code it must produce in an
//! `// expect:` line. A regression then names the rule it broke instead of producing a
//! large diff, and `clean.dz` is the other half of the pair: an analysis that rejects
//! valid code is as broken as one that accepts invalid code.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dz_diag::codes::UNUSED_VARIABLE;
use dz_diag::Diagnostics;
use dz_hir as hir;
use dz_project::ModuleId;
use dz_span::SourceMap;

struct Outcome {
    codes: Vec<&'static str>,
    rendered: String,
}

impl Outcome {
    /// The codes, less the unused-binding warning. A fixture for one rule — or `typed/`,
    /// which declares values only to type-check them — has throwaway bindings, and a
    /// warning about them says nothing about the rule under test.
    fn without_unused(&self) -> Vec<&'static str> {
        self.codes.iter().copied().filter(|c| *c != UNUSED_VARIABLE).collect()
    }
}

fn corpus() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/flow")
}

/// Run the pipeline through flow analysis on one source file.
fn run(source_path: &Path) -> Outcome {
    let dir = std::env::temp_dir()
        .join(format!("dz_flow_{}", source_path.file_stem().unwrap().to_string_lossy()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"flow\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::copy(source_path, dir.join("src/main.dz")).unwrap();
    let outcome = analyse(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    outcome
}

fn analyse(dir: &Path) -> Outcome {
    analyse_with(dir, dz_flow::check)
}

/// [`analyse`], with `last` as the ownership pass.
fn analyse_with(
    dir: &Path,
    last: impl Fn(
        &dz_hir::Hir,
        &dz_check::TypeTable,
        &dz_resolve::Resolution,
        &SourceMap,
    ) -> Diagnostics,
) -> Outcome {
    let dir = dir.to_path_buf();
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();
    let ws = dz_project::load(&dir, &mut map, &mut diags).expect("fixture manifest");

    let mut files: HashMap<ModuleId, Vec<dz_resolve::ParsedFile>> = HashMap::new();
    for module in ws.modules() {
        let mut parsed = Vec::new();
        for (n, path) in module.sources.iter().enumerate() {
            // `std`'s files are in the map already, and by those is it known which are of `json`.
            let id = module.embedded_files.get(n).copied().unwrap_or_else(|| {
                let bytes = module.read_source(path).expect("fixture source");
                map.add_bytes(path, &bytes).expect("fixture is UTF-8")
            });
            let text = map.get(id).text().to_owned();
            let lexed = dz_lex::lex(id, &text);
            let p = dz_parse::parse(id, &text, &lexed.tokens);
            diags.extend(lexed.diagnostics);
            diags.extend(p.diagnostics);
            parsed.push(dz_resolve::ParsedFile { file: id, ast: p.ast.into() });
        }
        files.insert(module.id, parsed);
    }
    assert!(
        !diags.has_errors(),
        "fixture should lex and parse cleanly:\n{}",
        dz_diag::render_to_string(&map, &diags)
    );

    // `std` declares some of itself under `#if`, `String` by pointer width (T-0489): keep the
    // branches a default build keeps, as the driver does.
    let flags = dz_driver::cfg::resolve_flags(&ws, &Default::default(), &mut diags);
    for (id, parsed) in files.iter_mut() {
        dz_driver::cfg::strip(&ws, &flags, *id, parsed, &mut diags);
    }
    // What `#load` names, read as the driver reads it (spec §12.7).
    dz_driver::load::read(&mut files, &mut map);
    // Declarations in a body lifted to module level, as the driver does (D-0172).
    let _ = dz_macro::hoist(&mut files, &mut diags);
    dz_resolve::join_methods(&mut files, &mut diags);
    let resolution = dz_resolve::resolve(&ws, &files);
    diags.extend(resolution.diagnostics.clone());
    let checked = dz_check::check(&ws, &resolution, &files, &map);
    diags.extend(checked.diagnostics.clone());
    if !checked.diagnostics.has_errors() {
        diags.extend(last(&checked.hir, &checked.table, &resolution, &map));
    }
    diags.sort_by_position();

    let rendered = dz_diag::render_to_string(&map, &diags);
    Outcome { codes: diags.iter().filter_map(|d| d.code).collect(), rendered }
}

/// The `typed/` fixture is the checker's "valid code is accepted" half (invariant 8), and
/// ownership has to hold it to the same standard: a `move` that a correct program makes is
/// not an error, and a pass that says otherwise is as broken as one that misses a real one.
#[test]
fn the_typed_workspace_is_ownership_clean() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/workspace/typed");
    let got = analyse(&dir);
    assert!(
        got.without_unused().is_empty(),
        "valid code produced ownership diagnostics: {:?}\n{}",
        got.codes,
        got.rendered
    );
}

/// `std` passes every ownership check, its `sends` and `in x@home` true of its bodies
/// (D-0097, T-0200) included. A build leaves `std` out, since it is the same for every
/// program (T-0025), so this is where a mistake in it is caught. Here with every `#if`
/// branch in place; `dz_driver`'s `std_is_ownership_clean_with_each_branch` checks each
/// build's.
#[test]
fn std_is_ownership_clean() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/workspace/typed");
    let got = analyse_with(&dir, dz_flow::check_std);
    assert!(got.codes.is_empty(), "std fails its own ownership checks:\n{}", got.rendered);
}

/// The codes an `// expect:` header asks for. `(none)` means the file must be clean.
fn expected(source: &str) -> Vec<String> {
    source
        .lines()
        .take_while(|l| l.starts_with("//") || l.trim().is_empty())
        .filter_map(|l| l.strip_prefix("// expect:"))
        .flat_map(|l| l.split(',').map(|c| c.trim().to_owned()))
        .filter(|c| c != "(none)")
        .collect()
}

#[test]
fn every_ownership_rule_has_a_case() {
    let mut seen: Vec<String> = Vec::new();
    let mut files: Vec<PathBuf> = std::fs::read_dir(corpus())
        .expect("tests/flow exists")
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|x| x == "dz"))
        .collect();
    files.sort();
    assert!(!files.is_empty(), "the flow corpus is empty");

    for path in &files {
        let source = std::fs::read_to_string(path).unwrap();
        let want = expected(&source);
        let outcome = run(path);
        // Unused-binding warnings count only in a fixture that asks for them.
        let got = if want.iter().any(|c| c == UNUSED_VARIABLE) {
            outcome.codes.clone()
        } else {
            outcome.without_unused()
        };
        let name = path.file_name().unwrap().to_string_lossy().to_string();

        for code in &want {
            assert!(
                got.iter().any(|c| c == code),
                "{name}: expected {code}, got {:?}\n{}",
                got,
                outcome.rendered
            );
            seen.push(code.clone());
        }
        if want.is_empty() {
            assert!(
                got.is_empty(),
                "{name}: expected no diagnostics, got {:?}\n{}",
                got,
                outcome.rendered
            );
        } else {
            // One mistake, one diagnostic (invariant 6 in CLAUDE.md). A rule that fires
            // twice for one violation is a regression even though the assertion above
            // would still pass.
            assert_eq!(
                got.len(),
                want.len(),
                "{name}: expected exactly {:?}, got {:?}\n{}",
                want,
                got,
                outcome.rendered
            );
        }
    }

    // Every code this pass can produce needs a file, or the corpus quietly stops
    // covering a rule that still exists.
    use dz_diag::codes::*;
    for code in [
        USE_AFTER_MOVE,
        MOVE_OUT_OF_BORROW,
        IMPLICIT_COPY,
        USE_OF_PARTIAL_MOVE,
        MISSING_RETURN,
        UNUSED_VARIABLE,
        DUPLICATE_SPECIAL_MEMBER,
        OWN_FIELD_WITHOUT_DROP,
    ] {
        assert!(seen.iter().any(|s| s == code), "no tests/flow case produces {code}");
    }
}

/// A missing clause names the widest path the body kills, and its label goes where that
/// path is killed, not at a kill under it that comes first: `ui.line.clear()` kills only
/// `ui.line@text`, and labelling it "kills `ui.line`" sent a reader to the wrong line (T-0453).
#[test]
fn a_missing_clause_is_labelled_where_its_path_is_killed() {
    let dir = std::env::temp_dir().join(format!("dz_flow_label_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"flow\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    let source = "struct Ui {\n    pub line: String\n    pub last: String\n}\n\n\
                  fn recall(ui: &mut Ui) {\n    ui.line.clear()\n    ui.line = ui.last.clone()\n}\n\n\
                  on start() {\n    let mut ui = Ui{}\n    recall(&mut ui)\n}\n";
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    let outcome = analyse(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(outcome.codes, ["DZ0415"], "{}", outcome.rendered);
    let lines: Vec<&str> = outcome.rendered.lines().collect();
    let label = lines.iter().position(|l| l.contains("^ kills `ui.line`"));
    let label = label.unwrap_or_else(|| panic!("no label names `ui.line`:\n{}", outcome.rendered));
    assert!(
        lines[label - 1].contains("ui.line = ui.last.clone()"),
        "the label is not under the assignment:\n{}",
        outcome.rendered
    );
}

/// A program whose `host` runs `block`, an `i32`, from `root`. `None` for a root that can hold
/// no such block.
fn hosted_in(root: hir::BodyRoot, block: &str) -> Option<String> {
    let host = match root {
        hir::BodyRoot::Root(_) => format!("fn host() -> i32 {{ return {block} }}"),
        hir::BodyRoot::BaseInit(_) => format!(
            "struct Base {{\n    pub n: i32\n    pub Base(m: i32) {{ n = m }}\n}}\n\
             struct Derived : Base {{\n    pub Derived() : Base({block}) {{}}\n}}\n\
             fn host() -> i32 {{ return Derived().n }}"
        ),
        hir::BodyRoot::ParamDefault(..) => format!(
            "fn taking(n: i32 = {block}) -> i32 {{ return n }}\n\
             fn host() -> i32 {{ return taking() }}"
        ),
        hir::BodyRoot::Closure(_) => format!(
            "fn host() -> i32 {{\n    let f = fn() -> i32 {{ return {block} }}\n    return f()\n}}"
        ),
        // Built from constants alone, so it moves, kills and allocates nothing.
        hir::BodyRoot::Lifted(_) => return None,
    };
    Some(format!(
        "fn made() -> String {{ return String(\"text too long to be kept in place\") }}\n{host}\n\
         #[no_heap]\nfn quiet() -> i32 {{ return host() }}\n\
         on start() {{ println!(\"{{}}\", host() + quiet()) }}\n"
    ))
}

/// Every place a body starts from is held to every rule: one mistake of each kind is found in
/// each, once, and a block with none is not refused. The moves of a base's arguments and all
/// that a parameter's default does were followed by nothing (T-1221), as each walk began at the
/// body's block alone. A new kind of root does not compile until it is said here how a program
/// reaches it.
#[test]
fn every_root_of_a_body_is_checked() {
    use hir::BodyRoot;
    let roots = [
        BodyRoot::Root(hir::BlockId(0)),
        BodyRoot::BaseInit(hir::ExprId(0)),
        BodyRoot::ParamDefault(0, hir::ExprId(0)),
        BodyRoot::Closure(0),
        BodyRoot::Lifted(0),
    ];
    // The rule, the walk that has it, and a block that breaks it.
    let mistakes = [
        ("DZ0401", "{ let a = made(); let b = a; let c = a; b.byte_len() as i32 + c.byte_len() as i32 }"),
        ("DZ0402", "{ let a = [made(), made()]; let b = &a; let c = b[0]; c.byte_len() as i32 }"),
        ("DZ0413", "{ let mut a = List<String>(); a.push(made()); let b = a[0].as_str(); a.clear(); b.byte_len as i32 }"),
        ("DZ0406", "{ let a = 4; 5 }"),
        ("DZ0437", "{ let a = Rc<i32>(5); if a.is_null() { 1 } else { 2 } }"),
        ("", "{ let a = made(); let b = a; let mut c = List<String>(); c.push(b); let d = c[0].as_str(); d.byte_len as i32 }"),
    ];
    let check = |hir: &hir::Hir, table: &_, res: &_, map: &_| {
        let mut diags = dz_flow::check(hir, table, res, map);
        let placed = dz_flow::placement::place(hir, table, res);
        diags.extend(dz_flow::no_heap::check(hir, table, res, &placed, true));
        diags
    };
    let mut wrong = String::new();
    for root in roots {
        for (code, block) in mistakes {
            let Some(source) = hosted_in(root, block) else { continue };
            let dir = std::env::temp_dir().join(format!("dz_flow_roots_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(dir.join("src")).unwrap();
            std::fs::write(
                dir.join("dazzle.toml"),
                "[module]\nname = \"flow\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
            )
            .unwrap();
            std::fs::write(dir.join("src/main.dz"), &source).unwrap();
            let got = analyse_with(&dir, check);
            let _ = std::fs::remove_dir_all(&dir);
            // What allocates is told of apart from the rest: a function value may do anything,
            // and a default is given no place to build in, so there `made()` does.
            let mut codes = got.codes.clone();
            if code != "DZ0437" {
                codes.retain(|c| *c != "DZ0437");
            }
            let want: &[&str] = if code.is_empty() { &[] } else { &[code] };
            if codes != want {
                wrong += &format!("{root:?}: wanted {want:?}, got {codes:?}\n{}\n", got.rendered);
            }
        }
    }
    assert!(wrong.is_empty(), "{wrong}");
}
