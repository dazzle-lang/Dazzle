//! What safe code may not do with a C or a C++ library (spec §6.7, §15): the programs of
//! `tests/c_soundness`, each over the library in its folder.
//!
//! One that says `// expect:` is refused with those codes, in the order `dz check` gives them.
//! Any other runs, and prints what its `// prints:` says, a line each.

use std::path::{Path, PathBuf};
use std::process::Command;

use super::{dz, normalise, parallel, repo_root};

/// Every program, with the folder of the library it is over.
fn programs() -> Vec<(String, PathBuf, PathBuf)> {
    let mut out = Vec::new();
    for lib in ["c", "cpp"] {
        let dir = repo_root().join("tests/c_soundness").join(lib);
        for e in std::fs::read_dir(&dir).expect("the folder exists").flatten() {
            let path = e.path();
            if path.extension().is_some_and(|x| x == "dz") {
                let name = path.file_stem().unwrap().to_string_lossy().into_owned();
                out.push((format!("{lib}_{name}"), dir.clone(), path));
            }
        }
    }
    out.sort();
    assert!(!out.is_empty(), "tests/c_soundness has programs");
    out
}

/// A project of its own for `program`, the library's files beside it.
fn project(name: &str, lib: &Path, program: &Path) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_c_soundness_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    for e in std::fs::read_dir(lib).unwrap().flatten() {
        if e.path().extension().is_some_and(|x| x != "dz") {
            std::fs::copy(e.path(), dir.join(e.file_name())).unwrap();
        }
    }
    std::fs::copy(program, dir.join("src/main.dz")).unwrap();
    dir
}

/// What follows `key` on the lines of `source` that begin with it.
fn said(source: &str, key: &str) -> Vec<String> {
    source.lines().filter_map(|l| l.strip_prefix(key)).map(|l| l.trim().to_owned()).collect()
}

#[test]
fn what_a_library_does_ends_what_it_may() {
    parallel::for_each(&programs(), |(name, lib, program)| {
        let source = normalise(&std::fs::read_to_string(program).unwrap());
        let dir = project(name, lib, program);
        let expected = said(&source, "// expect:");
        let verb = if expected.is_empty() { "run" } else { "check" };
        let out = Command::new(dz()).args([verb, dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let _ = std::fs::remove_dir_all(&dir);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        let codes: Vec<&str> =
            stderr.lines().filter_map(|l| l.strip_prefix("error[")?.split(']').next()).collect();
        assert_eq!(codes.join(", "), expected.join(""), "{name}:\n{stderr}");
        if expected.is_empty() {
            let prints = said(&source, "// prints:").join("\n");
            assert_eq!(
                normalise(&String::from_utf8_lossy(&out.stdout)),
                prints,
                "{name}:\n{stderr}"
            );
        }
    });
}
