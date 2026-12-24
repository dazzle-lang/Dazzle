//! How `dz` answers a command line it cannot follow, and what the commands that take several
//! things do with each (T-0870). Nothing here is built, so no C compiler is needed; what a
//! program is given by `dz run -- args` is in `run.rs`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dz(args: &[&str], dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dz")).args(args).current_dir(dir).output().unwrap()
}

fn errors(out: &Output) -> String {
    String::from_utf8_lossy(&out.stderr).into_owned()
}

/// A folder with two projects, `a` and `b`.
fn two_projects(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_command_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for p in ["a", "b"] {
        std::fs::create_dir_all(dir.join(p).join("src")).unwrap();
        let toml = format!("[module]\nname = \"{p}\"\nsources = [\"src/**/*.dz\"]\n");
        std::fs::write(dir.join(p).join("dazzle.toml"), toml).unwrap();
        std::fs::write(dir.join(p).join("src/main.dz"), "fn main() {\n  let x = 1\n}\n").unwrap();
    }
    dir
}

/// The usage is a hundred lines, which put the error itself off the screen.
#[test]
fn a_command_line_error_is_short() {
    let dir = two_projects("short");
    for args in [&["frob"][..], &["check", "a", "--nope"], &["fmt", "--nope"], &["test", "--nope"]]
    {
        let out = dz(args, &dir);
        assert!(!out.status.success(), "{args:?}");
        let said = errors(&out);
        assert!(said.lines().count() <= 3 && said.contains("dz --help"), "{args:?}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A second project was taken in place of the first, and nothing said so.
#[test]
fn a_second_project_is_refused() {
    let dir = two_projects("second");
    for args in [&["check", "a", "b"][..], &["build", "a", "b"], &["test", "a", "name", "b"]] {
        let out = dz(args, &dir);
        assert!(!out.status.success(), "{args:?}");
        assert!(errors(&out).contains("`b`"), "{args:?}: {}", errors(&out));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn fmt_takes_folders() {
    let dir = two_projects("fmt");
    assert!(!dz(&["fmt", "--check", "a", "b"], &dir).status.success());
    let out = dz(&["fmt", "a", "b"], &dir);
    assert!(out.status.success(), "{}", errors(&out));
    for p in ["a", "b"] {
        let text = std::fs::read_to_string(dir.join(p).join("src/main.dz")).unwrap();
        assert_eq!(text.replace("\r\n", "\n"), "fn main() {\n    let x = 1\n}\n");
    }
    let out = dz(&["fmt", "."], &dir);
    assert!(errors(&out).contains("no dazzle.toml"), "{}", errors(&out));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz run lone.dz` read the program as a manifest, with an error for each of its lines.
#[test]
fn a_source_file_is_not_a_project() {
    let dir = two_projects("lone");
    std::fs::write(dir.join("lone.dz"), "fn main() {\n    let x = 1\n}\n").unwrap();
    for command in ["run", "check", "build", "test"] {
        let out = dz(&[command, "lone.dz"], &dir);
        assert!(!out.status.success(), "{command}");
        let said = errors(&out);
        assert_eq!(said.matches("error[").count(), 1, "{command}: {said}");
        assert!(said.contains("lone.dz is a source file") && said.contains("dz new"), "{said}");
    }
    // One of a project's own names the project.
    let said = errors(&dz(&["run", "a/src/main.dz"], &dir));
    assert_eq!(said.matches("error[").count(), 1, "{said}");
    let folder = dir.join("a").display().to_string();
    assert!(said.contains(&folder), "{folder} in {said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build that is not a release names its commit (T-1009), where there is one to name: seven
/// digits, whatever the repository. The tests are built with it, from the same sources.
#[test]
fn the_version_names_the_commit() {
    let out = dz(&["--version"], &std::env::temp_dir());
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let version = said.strip_prefix("dz ").unwrap_or_else(|| panic!("{said}"));
    if option_env!("DZ_RELEASE").is_some() {
        return;
    }
    match version.split_once('+') {
        Some((version, commit)) => {
            assert_eq!(version, env!("CARGO_PKG_VERSION"));
            assert!(commit.len() == 7 && commit.bytes().all(|b| b.is_ascii_hexdigit()), "{said}");
        }
        None => assert_eq!(version, env!("CARGO_PKG_VERSION")),
    }
}

#[test]
fn explain_takes_several_codes() {
    let here = Path::new(".");
    let out = dz(&["explain", "DZ0401", "0402"], here);
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(out.status.success() && said.contains("DZ0401:") && said.contains("DZ0402:"), "{said}");
    let out = dz(&["explain", "DZ0401", "nonsense"], here);
    assert!(!out.status.success() && !out.stdout.is_empty());
    assert!(errors(&out).contains("`nonsense`"), "{}", errors(&out));
}

/// A library written for an older Dazzle that does not build says so above its errors, for a
/// person and for a program (D-0196, T-0937). 0.1 is older than any Dazzle that reads the line.
#[test]
fn an_older_library_that_does_not_build_says_so() {
    let dir = two_projects("older");
    let toml = |name: &str, keys: &str| {
        let text = format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n{keys}\n");
        std::fs::write(dir.join(name).join("dazzle.toml"), text).unwrap();
    };
    toml("a", "[dependencies]\nstd = { open = true }\nb = { path = \"../b\" }");
    toml("b", "dazzle = \"0.1\"");
    std::fs::write(dir.join("a/src/main.dz"), "fn main() {\n    b::f()\n}\n").unwrap();
    let library = |body: &str| {
        let text = format!("pub fn f() {{\n    {body}\n}}\n");
        std::fs::write(dir.join("b/src/main.dz"), text).unwrap();
    };

    library("let _x: i32 = true\n    let _y: i32 = true");
    let out = dz(&["check", "a"], &dir);
    assert!(!out.status.success());
    let said = errors(&out);
    assert_eq!(said.matches("note[DZ0012]").count(), 1, "{said}");
    assert!(said.contains("`b` was written for Dazzle 0.1, and this is "), "{said}");
    assert!(said.find("DZ0012") < said.find("error["), "{said}");
    assert!(said.contains("2 errors emitted"), "a note is no error: {said}");

    let out = dz(&["check", "--format=json", "a"], &dir);
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let first = &doc["diagnostics"][0];
    assert_eq!((&first["code"], &first["severity"]), (&"DZ0012".into(), &"note".into()), "{doc}");
    assert!(first["file"].as_str().unwrap().ends_with("b/dazzle.toml"), "{doc}");
    assert_eq!((&doc["errors"], &doc["warnings"]), (&2.into(), &0.into()), "{doc}");

    // Nor is it anything `dz fix` leaves.
    let out = dz(&["fix", "a"], &dir);
    let said = String::from_utf8_lossy(&out.stdout).into_owned();
    assert!(said.contains("2 diagnostics not fixed"), "{said}");

    library("let x = 1");
    let said = errors(&dz(&["check", "a"], &dir));
    assert!(said.contains("warning[") && !said.contains("DZ0012"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
