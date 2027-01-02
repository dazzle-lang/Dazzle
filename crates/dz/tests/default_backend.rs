//! Which backend makes a build that names none (T-1606): Cranelift for a debug build, C where it cannot
//! and where the build says something of C. With the TCC shipped with `dz` beside it, but
//! on macOS, which has none.
#![cfg(feature = "cranelift")]

use std::path::{Path, PathBuf};
use std::process::Command;

mod tcc;
use tcc::tcc;

/// Whether Cranelift is what nobody names here: on Windows only with the TCC a release ships, which links it.
fn chosen() -> bool {
    cfg!(not(windows)) || tcc().is_some()
}

struct Project(PathBuf);

impl Project {
    fn new(name: &str, manifest: &str, main: &str) -> Project {
        let dir = std::env::temp_dir().join(format!("dz_default_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        let text = format!(
            "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open \
             = true }}\n{manifest}"
        );
        std::fs::write(dir.join("dazzle.toml"), text).unwrap();
        let p = Project(dir);
        p.main(main);
        p
    }

    fn main(&self, text: &str) {
        std::fs::write(self.0.join("src/main.dz"), text).unwrap();
    }

    /// What `dz` with `args` printed, and what it said beside it.
    fn dz(&self, args: &[&str], env: &[(&str, &Path)]) -> (String, String) {
        let mut c = Command::new(env!("CARGO_BIN_EXE_dz"));
        c.args(args).arg(&self.0);
        for var in ["DZ_CC", "DZ_CFLAGS", "DZ_LDFLAGS"] {
            c.env_remove(var);
        }
        let out = c.envs(env.iter().copied()).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        let (printed, said) = (text(&out.stdout), text(&out.stderr));
        assert!(out.status.success(), "{args:?}: {printed}{said}");
        (printed, said)
    }

    fn cranelift(&self) -> bool {
        self.0.join("build/clif/obj/program.o").is_file()
    }

    fn c(&self) -> bool {
        self.0.join("build/c/app.c").is_file()
    }
}

impl Drop for Project {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const HELLO: &str = "on start() {\n    println!(\"hello\")\n}\n";

#[test]
fn a_debug_build_is_made_by_cranelift() {
    if !chosen() {
        return;
    }
    let p = Project::new("debug", "", HELLO);
    assert_eq!(p.dz(&["run"], &[]), ("hello\n".into(), String::new()));
    assert!(p.cranelift() && !p.c());
    // Where a debug build has always put it.
    let exe = format!("build/c/bin/app{}", std::env::consts::EXE_SUFFIX);
    assert!(p.0.join(exe).is_file());
    assert!(!p.0.join("build/clif/bin").exists());
}

#[test]
fn a_build_that_says_something_of_c_is_made_through_it() {
    if !chosen() {
        return;
    }
    // Where there is none, the system's.
    let tcc = tcc().unwrap_or_else(|| PathBuf::from("cc"));
    let path = tcc.to_string_lossy().replace('\\', "/");
    let p = Project::new("backend", "", HELLO);
    p.dz(&["run", "--backend", "c"], &[]);
    assert!(p.c() && !p.cranelift(), "--backend c");
    let p = Project::new("cc", "", HELLO);
    p.dz(&["run", "--cc", &path], &[]);
    assert!(p.c() && !p.cranelift(), "--cc");
    let p = Project::new("env", "", HELLO);
    p.dz(&["run"], &[("DZ_CC", &tcc)]);
    assert!(p.c() && !p.cranelift(), "DZ_CC");
    let p = Project::new("flags", "", HELLO);
    p.dz(&["run"], &[("DZ_CFLAGS", Path::new("-DDZ_DEFAULT_TEST"))]);
    assert!(p.c() && !p.cranelift(), "DZ_CFLAGS");
    let here = format!("build.target.{}", std::env::consts::OS);
    for table in ["build", &here] {
        let p = Project::new(table, &format!("\n[{table}]\ncc = \"{path}\"\n"), HELLO);
        p.dz(&["run"], &[]);
        assert!(p.c() && !p.cranelift(), "[{table}] cc");
    }
}

/// On Linux TCC hands some structs to functions by rules of its own, which code by Cranelift would read
/// as others.
#[test]
#[cfg(target_os = "linux")]
fn tcc_does_not_link_it_on_linux() {
    let Some(tcc) = tcc() else { return };
    let p = Project::new("by_tcc", "", HELLO);
    let out = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(["build", "--backend", "cranelift", "--cc"])
        .args([&tcc, &p.0])
        .output()
        .unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("name another C compiler"), "{said}");
}

/// The two put the program in one place, so each build is of what was asked for last.
#[test]
fn one_after_the_other_each_makes_its_own() {
    if !chosen() {
        return;
    }
    let p = Project::new("turns", "", HELLO);
    for i in 0..3 {
        let text = format!("turn {i}");
        p.main(&HELLO.replace("hello", &text));
        for args in [&["run"][..], &["run", "--backend", "c"], &["run"]] {
            assert_eq!(p.dz(args, &[]).0, format!("{text}\n"), "{args:?}");
        }
    }
}

/// A program Cranelift refuses is built through C, which is said once, with its warnings once; and
/// by Cranelift again when it can be.
#[test]
fn what_cranelift_refuses_is_built_through_c() {
    if !chosen() {
        return;
    }
    // Far more than any stack, in a function that is never called.
    let main = "fn never() -> u8 {\n    let mut many: [1500000000]u8\n    many[7] = 7\n    \
                return many[7]\n}\n\non start() -> i32 {\n    if Process::args().len() > 90 {\n        \
                return never() as i32\n    }\n    println!(\"7\")\n    return 3\n}\n";
    let p = Project::new("refused", "", main);
    let (printed, said) = p.dz(&["run"], &[]);
    assert_eq!(printed, "7\n");
    assert_eq!(said.matches("note: built through C").count(), 1, "{said}");
    assert!(said.contains("too large for the stack"), "{said}");
    assert_eq!(said.matches("warning[").count(), 1, "{said}");

    // The same again: nothing is built, and the warning is said as it always is.
    let (printed, said) = p.dz(&["run"], &[]);
    assert_eq!(printed, "7\n");
    assert!(!said.contains("built through C"), "{said}");
    assert_eq!(said.matches("warning[").count(), 1, "{said}");

    // Asked for by name, it is an error, as nothing else was asked for.
    let out = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(["build", "--backend", "cranelift"])
        .arg(&p.0)
        .output()
        .unwrap();
    assert!(!out.status.success());

    p.main(HELLO);
    assert_eq!(p.dz(&["run"], &[]), ("hello\n".into(), String::new()));
    assert!(p.cranelift());
    assert!(!p.0.join("build/clif/refused.txt").exists());
}

/// A mistake in the program is said once, and by neither backend.
#[test]
fn a_mistake_is_said_once() {
    if !chosen() {
        return;
    }
    let p = Project::new("mistake", "", "on start() {\n    let x: i32 = \"a\"\n}\n");
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("run").arg(&p.0).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert_eq!(said.matches("error[").count(), 1, "{said}");
    assert!(!said.contains("through C"), "{said}");
}
