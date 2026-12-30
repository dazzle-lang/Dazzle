//! A fix `dz fix` applies unasked leaves the program meaning what it did (T-0828): over every
//! program of the flow and error corpora and of `tests/run`, all of them taken at once, no error
//! appears that was not there, and the warning each was for is gone.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use dz_driver::{analyse_with, Analysis, Mode};

fn tests() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests")
}

/// The manifest of a project holding `text` alone.
fn project(name: &str, text: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_fixes_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let output = text.lines().find_map(|l| l.strip_prefix("// output:")).unwrap_or("executable");
    let manifest = format!(
        "[module]\nname = \"fixes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n\n[build]\noutput = \"{}\"\n",
        output.trim()
    );
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
    dir.join("dazzle.toml")
}

fn analyse(manifest: &Path, texts: &BTreeMap<PathBuf, String>) -> Analysis {
    let changed = |p: &Path| texts.get(&std::fs::canonicalize(p).ok()?).cloned();
    analyse_with(manifest, &changed, Mode::Build)
}

/// How many times each code is reported.
fn codes(a: &Analysis) -> HashMap<&'static str, usize> {
    let mut found = HashMap::new();
    for c in a.diags.iter().filter_map(|d| d.code) {
        *found.entry(c).or_insert(0) += 1;
    }
    found
}

/// What goes wrong when the certain fixes of `code` are applied, or how many there were.
fn apply(manifest: &Path, code: &str) -> Result<usize, String> {
    let before = analyse(manifest, &BTreeMap::new());
    let mut edits: Vec<&dz_diag::Edit> = Vec::new();
    let mut fixes = 0;
    for d in before.diags.iter().filter(|d| d.code == Some(code)) {
        if let Some(fix) = d.fix.as_ref().filter(|f| f.certain) {
            fixes += 1;
            edits.extend(&fix.edits);
        }
    }
    if fixes == 0 {
        return Ok(0);
    }
    edits.sort_by_key(|e| std::cmp::Reverse((e.file.0, e.span.start)));
    let mut texts = BTreeMap::new();
    for e in edits {
        let file = before.map.get(e.file);
        let path = std::fs::canonicalize(file.path()).map_err(|e| e.to_string())?;
        let text = texts.entry(path).or_insert_with(|| file.text().to_owned());
        text.replace_range(e.span.range(), &e.text);
    }
    let after = analyse(manifest, &texts);
    let (had, has) = (codes(&before), codes(&after));
    for (c, n) in &has {
        if *n > had.get(c).copied().unwrap_or(0) {
            let said = dz_diag::render_to_string(&after.map, &after.diags);
            return Err(format!("{fixes} fixes of {code} brought {c}:\n{said}"));
        }
    }
    let left = has.get(code).copied().unwrap_or(0);
    if left + fixes > had[code] {
        return Err(format!("{fixes} fixes of {code} left {left} of {}", had[code]));
    }
    Ok(fixes)
}

#[test]
fn naming_what_is_unread_breaks_nothing() {
    let mut manifests = Vec::new();
    for corpus in ["flow", "errors"] {
        for entry in std::fs::read_dir(tests().join(corpus)).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|x| x == "dz") {
                let name = format!("{corpus}_{}", path.file_stem().unwrap().to_string_lossy());
                let text = std::fs::read_to_string(&path).unwrap();
                manifests.push((name.clone(), project(&name, &text), true));
            }
        }
    }
    // Of the programs that run, the ones that have such a name.
    for name in ["unused", "drop_ledger", "rc_drops_beside_a_view", "exits_inside_an_expression"] {
        manifests.push((
            name.to_owned(),
            tests().join("run").join(name).join("dazzle.toml"),
            false,
        ));
    }
    let next = AtomicUsize::new(0);
    let fixed = AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(8);
    std::thread::scope(|s| {
        for _ in 0..threads {
            let work = || {
                while let Some((name, manifest, ours)) =
                    manifests.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    match apply(manifest, dz_diag::codes::UNUSED_VARIABLE) {
                        Ok(n) => drop(fixed.fetch_add(n, Ordering::Relaxed)),
                        Err(e) => failures.lock().unwrap().push(format!("{name}: {e}")),
                    }
                    if *ours {
                        let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
                    }
                }
            };
            std::thread::Builder::new().stack_size(64 << 20).spawn_scoped(s, work).unwrap();
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(failures.is_empty(), "{}:\n\n{}", failures.len(), failures.join("\n\n"));
    assert!(fixed.into_inner() > 50, "the corpora have sixty names nothing reads");
}

/// The file once its certain fixes are applied, and the titles of those only offered.
fn fixed(name: &str, text: &str) -> (String, Vec<String>) {
    let manifest = project(name, text);
    let a = analyse(&manifest, &BTreeMap::new());
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    let _ = std::fs::remove_dir_all(manifest.parent().unwrap());
    let mut edits = Vec::new();
    let mut offered = Vec::new();
    for fix in a.diags.iter().filter_map(|d| d.fix.as_ref()) {
        match fix.certain {
            true => edits.extend(&fix.edits),
            false => offered.push(fix.title.clone()),
        }
    }
    edits.sort_by_key(|e| std::cmp::Reverse(e.span.start));
    let mut text = text.to_owned();
    for e in edits {
        text.replace_range(e.span.range(), &e.text);
    }
    (text, offered)
}

#[test]
fn an_unread_parameter_is_renamed_in_its_functions_clauses() {
    let (text, offered) = fixed(
        "clauses",
        "fn keep(xs: &mut List<i32>) kills xs@items {}\n\non start() {\n    let mut xs = List<i32>()\n    keep(&mut xs)\n}\n",
    );
    assert!(text.contains("fn keep(_xs: &mut List<i32>) kills _xs@items {}"), "{text}");
    assert!(offered.is_empty());
}

#[test]
fn a_name_something_else_uses_is_only_offered() {
    // A call passes it by name; and one parameter of that name in another function is not it.
    let labelled = "fn f(n: i32, extra: i32 = 1) -> i32 {\n    return n\n}\n\nfn g(extra: i32) {}\n\non start() {\n    println!(\"{}\", f(1, extra: 2))\n    g(1)\n}\n";
    let (text, offered) = fixed("labelled", labelled);
    assert_eq!(text, labelled.replace("g(extra", "g(_extra"));
    assert_eq!(offered, ["rename it `_extra`"]);
    // The same after a parameter that takes any number of arguments.
    let many = "fn f(xs: ..i32, extra: i32 = 1) -> usize {\n    return xs.len()\n}\n\non start() {\n    println!(\"{}\", f(1, 2, extra: 2))\n}\n";
    assert_eq!(fixed("many", many), (many.to_owned(), vec!["rename it `_extra`".to_owned()]));
    // It would be hidden, or bound twice.
    let taken = "on start() {\n    let a = 1\n    let _a = 2\n}\n";
    assert_eq!(fixed("taken", taken), (taken.to_owned(), vec!["rename it `_a`".to_owned()]));
    // Another project may pass it by name.
    let public = "pub fn f(extra: i32) {}\n\non start() {\n    f(1)\n}\n";
    assert_eq!(fixed("public", public), (public.to_owned(), vec!["rename it `_extra`".to_owned()]));
}
