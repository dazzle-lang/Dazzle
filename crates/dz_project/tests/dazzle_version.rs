//! `dazzle = "0.5.1"` in `[module]` (spec §3.1, D-0195): a module for another version of Dazzle
//! is one error, before anything else is said of it. What each form of the text takes is
//! `src/compat.rs`'s tests; no version is written here that a release could reach.

use std::path::{Path, PathBuf};

use dz_diag::{codes, Diagnostic, Diagnostics, Severity};
use dz_project::compat::{note_older_modules, Version};
use dz_span::{SourceMap, Span};

/// A folder of modules, each a name, its `[module]` lines after `name`, and its dependencies.
fn modules(tag: &str, all: &[(&str, &str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_version_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (name, keys, deps) in all {
        std::fs::create_dir_all(dir.join(name).join("src")).unwrap();
        std::fs::write(dir.join(name).join("src/a.dz"), "fn f() {}\n").unwrap();
        let text = format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n{keys}\n\
             [dependencies]\nstd = {{ open = true }}\n{deps}\n"
        );
        std::fs::write(dir.join(name).join("dazzle.toml"), text).unwrap();
    }
    dir
}

/// Whether `app` loads, and what is said.
fn load(dir: &Path) -> (bool, Vec<Diagnostic>) {
    let mut diags = Diagnostics::default();
    let loaded = dz_project::load(&dir.join("app"), &mut SourceMap::new(), &mut diags).is_some();
    let _ = std::fs::remove_dir_all(dir);
    (loaded, diags.iter().cloned().collect())
}

#[test]
fn a_module_for_this_dazzle_loads() {
    for (i, keys) in [
        String::new(),
        format!("dazzle = \"{}\"", Version::this()),
        "dazzle = \"0.1\"".to_owned(),
        "dazzle = \">=0.1, <999\"".to_owned(),
    ]
    .iter()
    .enumerate()
    {
        let (loaded, said) = load(&modules(&format!("fits{i}"), &[("app", keys, "")]));
        assert!(loaded && said.is_empty(), "{keys}: {said:?}");
    }
}

#[test]
fn a_module_for_another_dazzle_is_one_error() {
    // `future` is a key a newer Dazzle may have, and is not judged.
    let this = Version::this();
    let (loaded, said) =
        load(&modules("newer", &[("app", "dazzle = \"999.1\"\nfuture = true", "")]));
    assert!(!loaded);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].code, Some("DZ0011"));
    assert_eq!(said[0].message, format!("`app` needs Dazzle 999.1.0 or newer, and this is {this}"));
    assert!(said[0].notes.concat().contains("dz upgrade"), "{said:?}");

    let (loaded, said) = load(&modules("older", &[("app", "dazzle = \"<0.1\"", "")]));
    assert!(!loaded);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].message, format!("`app` needs Dazzle older than 0.1.0, and this is {this}"));
    assert!(!said[0].notes.concat().contains("dz upgrade"), "{said:?}");
}

/// The library's own line is what counts, and one two modules depend on is said once.
#[test]
fn a_dependency_for_another_dazzle_is_named() {
    let dir = modules(
        "dependency",
        &[
            ("app", "dazzle = \"0.1\"", "mid = { path = \"../mid\" }\nlib = { path = \"../lib\" }"),
            ("mid", "", "lib = { path = \"../lib\" }"),
            ("lib", "dazzle = \">=998, <999\"", ""),
        ],
    );
    let (loaded, said) = load(&dir);
    assert!(!loaded);
    assert_eq!(said.len(), 1, "{said:?}");
    assert!(
        said[0].message.starts_with("`lib` needs Dazzle 998.0.0 or newer, and older than 999.0.0"),
        "{said:?}"
    );
}

#[test]
fn a_bad_version_is_an_error_and_the_module_still_loads() {
    for (i, (keys, says)) in [
        ("dazzle = \"^0.5\"", "`^0.5` is not a version of Dazzle"),
        ("dazzle = \">=0.7, <0.6\"", "no version is in `>=0.7, <0.6`"),
        ("dazzle = 5", "module.dazzle"),
    ]
    .iter()
    .enumerate()
    {
        let (loaded, said) = load(&modules(&format!("bad{i}"), &[("app", keys, "")]));
        assert!(loaded, "{keys}");
        assert_eq!(said.len(), 1, "{said:?}");
        assert_eq!(said[0].code, Some("DZ0004"));
        assert!(said[0].message.contains(says), "{said:?}");
    }
}

/// Where the module at `dir/lib` is once fetched, as `dz` names a checkout.
const FETCHED: &str = "app/build/deps/lib-0123456789ab";

/// Each note `this` Dazzle has of the project in `dir`, and the severities of all that is shown,
/// when each of `wrong` is an error or a warning in that module's source.
fn noted(
    dir: &Path,
    this: &str,
    wrong: &[(&str, Severity, &'static str)],
) -> (Vec<Diagnostic>, Vec<Severity>) {
    let (mut map, mut diags) = (SourceMap::new(), Diagnostics::default());
    let ws = dz_project::load(&dir.join("app"), &mut map, &mut diags).expect("it loads");
    assert!(diags.is_empty(), "{diags:?}");
    for &(module, severity, code) in wrong {
        let m = ws.modules().find(|m| m.name == module).expect("a module");
        let file = map.add(m.sources[0].clone(), "fn f() {}\n".to_owned());
        let d = Diagnostic::error(code, "wrong").at(file, Span::at(0), "");
        diags.push(Diagnostic { severity, ..d });
    }
    note_older_modules(&ws, &map, Version::parse(this).unwrap(), &mut diags);
    let order = diags.iter().map(|d| d.severity).collect();
    (diags.into_iter().filter(|d| d.severity == Severity::Note).collect(), order)
}

const WRONG: &str = codes::TYPE_MISMATCH;

/// A library for an older release line says so once, above the first of its errors, and one of
/// this line, or that builds, does not (D-0196).
#[test]
fn an_older_module_with_errors_is_noted_once() {
    use Severity::{Error, Note, Warning};
    let dir = modules(
        "older_lib",
        &[("app", "", "lib = { path = \"../lib\" }"), ("lib", "dazzle = \"0.1.3\"", "")],
    );
    let wrong = [("app", Error, WRONG), ("lib", Warning, WRONG), ("lib", Error, WRONG)];
    let twice = [wrong[0], wrong[1], wrong[2], wrong[2]];
    let (notes, order) = noted(&dir, "0.2", &twice);
    assert_eq!(order, [Error, Warning, Note, Error, Error]);
    assert_eq!(notes[0].code, Some("DZ0012"));
    assert_eq!(notes[0].message, "`lib` was written for Dazzle 0.1, and this is 0.2");
    let help = notes[0].notes.concat();
    assert!(help.contains("a newer version of it, or, if it is yours"), "{help}");

    // The same line, whatever the patch.
    assert!(noted(&dir, "0.1.9", &twice).0.is_empty());
    // It builds, with a warning or none; the error is the program's.
    assert!(noted(&dir, "0.2", &wrong[..2]).0.is_empty());
    // What is missing around it is missing for any version of it.
    for code in [codes::CPP_UNAVAILABLE, codes::GIT_NOT_FETCHED, codes::MANIFEST_MISSING] {
        assert!(noted(&dir, "0.2", &[("lib", Error, code)]).0.is_empty(), "{code}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whose the module is decides what is said: the program's own, one git fetched, and one that
/// says no version, which is told of only where it was fetched.
#[test]
fn a_note_is_for_who_can_change_the_module() {
    let error = |m: &'static str| [(m, Severity::Error, WRONG)];
    let lib = format!("lib = {{ path = \"../{FETCHED}\" }}");
    let written = |tag: &str, app: &str, keys: &str| {
        let dir = modules(tag, &[("app", app, &lib), ("lib", keys, "")]);
        std::fs::create_dir_all(dir.join("app/build/deps")).unwrap();
        std::fs::rename(dir.join("lib"), dir.join(FETCHED)).unwrap();
        dir
    };

    let dir = written("whose", "dazzle = \"0.1\"", "dazzle = \">=0.1, <999\"");
    let (notes, _) = noted(&dir, "0.2", &error("app"));
    assert_eq!(notes[0].message, "`app` was written for Dazzle 0.1, and this is 0.2");
    let help = notes[0].notes.concat();
    assert!(help.contains("`dz fix`") && !help.contains("newer version"), "{help}");
    let (notes, _) = noted(&dir, "0.2", &error("lib"));
    assert_eq!(notes[0].message, "`lib` was written for Dazzle 0.1, and this is 0.2");
    assert_eq!(notes[0].notes, ["help: look for a newer version of it"]);
    // Each of them has its own.
    assert_eq!(noted(&dir, "0.2", &[error("app"), error("lib")].concat()).0.len(), 2);
    let _ = std::fs::remove_dir_all(&dir);

    let dir = written("unsaid", "", "");
    let (notes, _) = noted(&dir, "0.2", &error("lib"));
    assert_eq!(
        notes[0].message,
        "`lib` does not say which Dazzle it was written for, and this is 0.2"
    );
    assert!(noted(&dir, "0.2", &error("app")).0.is_empty());
    let _ = std::fs::remove_dir_all(&dir);

    // Only an end: what it is not for, and not what it is.
    let dir = written("end", "", "dazzle = \"<999\"");
    assert!(noted(&dir, "0.2", &error("lib")).0.is_empty());
    let _ = std::fs::remove_dir_all(&dir);

    // A module by `path` with no line may well be the reader's own.
    let deps = "lib = { path = \"../lib\" }";
    let dir = modules("unsaid_path", &[("app", "", deps), ("lib", "", "")]);
    assert!(noted(&dir, "0.2", &error("lib")).0.is_empty());
    let _ = std::fs::remove_dir_all(&dir);
}
