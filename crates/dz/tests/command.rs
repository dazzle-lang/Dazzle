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
