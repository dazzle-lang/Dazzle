//! The Cranelift backend over the programs of `tests/run/` (T-1060): each builds and prints its
//! `expected.txt`, or is refused and is in [`REFUSED`], which is the measure of what is left.
//! `cargo test --release -p dz --features cranelift --test cranelift`; without the feature there
//! is nothing here.
#![cfg(all(feature = "cranelift", windows))]

use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

/// What it does not build yet. One that builds is taken off; one it stopped building is a
/// regression, never an addition.
const REFUSED: &[&str] = &[
    "array_compare",
    "atomics",
    "c_behind_cpp",
    "c_array_params",
    "c_members",
    "c_name_clash",
    "c_number_names",
    "c_only",
    "c_renamed",
    "c_tagged_union",
    "c_untagged",
    "callback_left_out",
    "cinterop",
    "cinterop_header",
    "cmake",
    "cpp_over_aligned",
    "cpp_statics_at_the_end",
    "cpphazards",
    "cppinterop",
    "cppthrow",
    "enum_defaults",
    "foreign_grids",
    "foreign_nested",
    "foreign_numbers",
    "foreign_send",
    "foreign_thread_regions",
    "function_pointers",
    "library_run",
    "mutex",
    "parallel_over_aligned",
    "parse_numbers",
    "region_refilled",
    "region_stack",
    "shared_types",
    "stack_over_aligned",
    "static_text",
    "thread_statics",
    "waiting_sleeps",
];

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

#[test]
fn every_program_runs_or_is_refused() {
    let tcc = Path::new(env!("CARGO_BIN_EXE_dz")).parent().unwrap().join("lib/tcc/tcc.exe");
    if !tcc.is_file() {
        eprintln!("skipping: no TCC beside dz (tools/release.py tcc builds one)");
        return;
    }
    let wrong = Mutex::new(Vec::new());
    let say = |name: &str, what: String| wrong.lock().unwrap().push(format!("{name}: {what}"));
    parallel::for_each(&programs(), |(name, dir)| {
        let to = copied(dir, name);
        let out = Command::new(env!("CARGO_BIN_EXE_dz"))
            .args(["run", "--backend", "cranelift"])
            .arg(&to)
            .env_remove("DZ_REGIONS")
            // A release build of `dz` leaves Cranelift's verifier out (T-1240).
            .env("DZ_CLIF_FLAGS", "enable_verifier=true")
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&to);
        let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
        let (stdout, stderr) = (text(&out.stdout), text(&out.stderr));
        let refused = stderr.contains("the Cranelift backend cannot build this program yet");
        match (refused, REFUSED.contains(&name.as_str())) {
            (true, true) => return,
            (true, false) => return say(name, format!("refused: {stderr}")),
            (false, true) => return say(name, "builds now: take it off `REFUSED`".to_owned()),
            (false, false) => {}
        }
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
