//! The Cranelift backend over the programs of `tests/run/` (T-1060), those that use C and C++
//! libraries among them (T-1061): each builds and prints its `expected.txt`.
//! `cargo test --release -p dz --features cranelift --test cranelift`; without the feature there
//! is nothing here.
#![cfg(feature = "cranelift")]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;
mod tcc;

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (p, to) = (e.path(), to.join(e.file_name()));
        match p.is_dir() {
            true if e.file_name() == "build" => {}
            true => copy(&p, &to),
            false => {
                std::fs::copy(&p, to).unwrap();
            }
        }
    }
}

/// A copy of the program `from`, whose dependencies outside it are named by where they are.
fn copied(from: &Path, name: &str) -> PathBuf {
    let to = std::env::temp_dir().join(format!("dz_cranelift_{name}"));
    let _ = std::fs::remove_dir_all(&to);
    copy(from, &to);
    let manifest = std::fs::read_to_string(from.join("dazzle.toml")).unwrap();
    let tests = from.join("../..").canonicalize().unwrap();
    let tests = tests.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
    let manifest = manifest
        .replace("\"../../../", &format!("\"{tests}/../"))
        .replace("\"../../", &format!("\"{tests}/"));
    std::fs::write(to.join("dazzle.toml"), manifest).unwrap();
    to
}

fn programs() -> Vec<(String, PathBuf)> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run");
    let mut found: Vec<(String, PathBuf)> = std::fs::read_dir(root)
        .unwrap()
        .flatten()
        .filter(|e| e.path().join("expected.txt").is_file())
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    found.sort();
    found
}

/// Those that a debug build makes through C, as `dz` itself chooses to: they pass a struct aligned past 16
/// bytes on the stack, which System V aligns there, and Cranelift aligns no stack past 16 (T-1064).
fn through_c(name: &str) -> bool {
    cfg!(all(unix, target_arch = "x86_64"))
        && matches!(name, "cpp_over_aligned" | "parallel_over_aligned" | "stack_over_aligned")
}

#[test]
fn every_program_runs() {
    if tcc::no_linker() {
        return;
    }
    let wrong = Mutex::new(Vec::new());
    let say = |name: &str, what: String| wrong.lock().unwrap().push(format!("{name}: {what}"));
    parallel::for_each(&programs(), |(name, dir)| {
        let to = copied(dir, name);
        let out = Command::new(env!("CARGO_BIN_EXE_dz"))
            .arg("run")
            .args(if through_c(name) { &[][..] } else { &["--backend", "cranelift"] })
            .arg(&to)
            .env_remove("DZ_REGIONS")
            // A release build of `dz` leaves Cranelift's verifier out (T-1240).
            .env("DZ_CLIF_FLAGS", "enable_verifier=true")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&to);
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
        let expected = text(&std::fs::read(dir.join("expected.txt")).unwrap());
        match expected.strip_prefix("panic!\n") {
            Some(lines) if out.status.success() => say(name, format!("no panic: {lines}")),
            Some(lines) => {
                for line in lines.lines().map(str::trim) {
                    if !stderr.contains(line) && !stdout.contains(line) {
                        say(name, format!("did not say {line:?}:\n{stdout}{stderr}"));
                    }
                }
            }
            None if !out.status.success() => say(name, format!("failed:\n{stderr}")),
            None if stdout != expected => {
                let at = stdout.lines().zip(expected.lines()).find(|(a, b)| a != b);
                say(name, format!("printed {at:?} (what it printed, what it should)"));
            }
            None => {}
        }
    });
    let wrong = wrong.into_inner().unwrap();
    assert!(wrong.is_empty(), "{} wrong:\n{}", wrong.len(), wrong.join("\n"));
}

/// A function that can only fail where it calls something links its trace frame there, and one that
/// calls nothing links none (T-1067): a panic's trace is the one C's prints all the same, whatever
/// failed and wherever in the function.
#[test]
fn a_panic_s_trace_is_the_one_of_c() {
    if tcc::no_linker() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("dz_failing_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let manifest = "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    std::fs::write(dir.join("src/main.dz"), include_str!("failing.dz")).unwrap();
    let said = |backend: &str| -> Vec<String> {
        let run = |way: usize| {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_dz"));
            cmd.arg("run").arg(&dir).args(["--backend", backend, "--", &way.to_string()]);
            let out = cmd.env("DZ_CLIF_FLAGS", "enable_verifier=true").output().unwrap();
            let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
            format!("{}{}", text(&out.stdout), text(&out.stderr))
        };
        (0..=12).map(run).collect()
    };
    let (c, cranelift) = (said("c"), said("cranelift"));
    assert!(
        c[10].contains("stack, innermost first:\n  failing::until at src/main.dz:"),
        "{}",
        c[10]
    );
    for (way, (c, cranelift)) in c.iter().zip(&cranelift).enumerate() {
        assert_eq!(c, cranelift, "way {way} (what C's prints, what Cranelift's does)");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
