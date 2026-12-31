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

/// Not on ARM Linux, by either backend: C's `char` is unsigned there, so `char*` is a `^mut u8`, and the
/// program has `^mut i8` (T-1610).
fn has_signed_chars(name: &str) -> bool {
    cfg!(all(target_os = "linux", target_arch = "aarch64")) && name == "cinterop"
}

#[test]
fn every_program_runs() {
    if tcc::no_linker() {
        return;
    }
    let wrong = Mutex::new(Vec::new());
    let say = |name: &str, what: String| wrong.lock().unwrap().push(format!("{name}: {what}"));
    parallel::for_each(&programs(), |(name, dir)| {
        if has_signed_chars(name) {
            return;
        }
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
