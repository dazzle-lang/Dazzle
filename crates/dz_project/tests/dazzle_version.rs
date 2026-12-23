//! `dazzle = "0.5.1"` in `[module]` (spec §3.1, D-0195): a module for another version of Dazzle
//! is one error, before anything else is said of it. What each form of the text takes is
//! `src/compat.rs`'s tests; no version is written here that a release could reach.

use std::path::{Path, PathBuf};

use dz_diag::{Diagnostic, Diagnostics};
use dz_project::compat::Version;
use dz_span::SourceMap;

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
