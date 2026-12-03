//! `dz test` and `dz bench` for a program to read (T-0066): `--format=json` puts one
//! document on standard output, and the exit code says whether the project failed to build
//! (1) or what ran failed (2). Through the C++ output and the C one alike (T-0342).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn project(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-harness-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"sums\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

/// The exit code, and standard output, which must be the document and nothing else.
fn dz(dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).args(args).current_dir(dir).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let document = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "`dz {}` did not print JSON ({e}):\n{stdout}{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap_or(-1), document)
}

fn told_apart(name: &str, backend: &[&str]) {
    let dir = project(
        name,
        "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\n\n\
         #[test]\nfn adds() {\n    println!(\"adding\")\n    assert(add(1, 2) == 3)\n}\n\n\
         #[test]\nfn wrong() {\n    assert(add(1, 1) == 3, \"one and one\")\n}\n\n\
         #[bench]\nfn adding() {\n    let _sum = add(1, 2)\n}\n\nfn main() {}\n",
    );
    let with = |args: &[&str]| -> Vec<String> {
        args.iter().chain(backend).map(|s| (*s).to_owned()).collect()
    };
    let run = |args: &[&str]| {
        let args = with(args);
        dz(&dir, &args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let (code, ran) = run(&["test", "--format=json"]);
    assert_eq!(code, 2, "{ran}");
    assert_eq!((ran["passed"].as_u64(), ran["failed"].as_u64()), (Some(1), Some(1)), "{ran}");
    let tests = ran["tests"].as_array().unwrap();
    let named = |n: &str| tests.iter().find(|t| t["name"].as_str().unwrap().ends_with(n)).unwrap();
    assert_eq!(named("adds")["ok"], Value::Bool(true));
    assert!(named("adds")["stdout"].as_str().unwrap().starts_with("adding"), "{ran}");
    assert_eq!(named("wrong")["ok"], Value::Bool(false));
    assert!(named("wrong")["stderr"].as_str().unwrap().contains("one and one"), "{ran}");

    // A filter that leaves only the passing one, and one that leaves nothing.
    let (code, ran) = run(&["test", "--format=json", ".", "adds"]);
    assert_eq!((code, ran["passed"].as_u64()), (0, Some(1)), "{ran}");
    let (code, ran) = run(&["test", "--format=json", ".", "nothing"]);
    assert_eq!((code, ran["tests"].as_array().map(Vec::len)), (0, Some(0)), "{ran}");

    let (code, ran) = run(&["bench", "--format=json", "--debug"]);
    assert_eq!(code, 0, "{ran}");
    assert!(ran["benchmarks"][0]["ns_per_iteration"].as_f64().is_some(), "{ran}");

    // Without the flag the codes are the same, for whoever reads only those.
    let human =
        Command::new(env!("CARGO_BIN_EXE_dz")).args(with(&["test"])).current_dir(&dir).output();
    assert_eq!(human.unwrap().status.code(), Some(2));

    std::fs::write(dir.join("src/main.dz"), "fn main() {\n    let n: i32 = \"x\"\n}\n").unwrap();
    let (code, broken) = run(&["test", "--format=json"]);
    assert_eq!(code, 1, "{broken}");
    assert_eq!(broken["diagnostics"][0]["code"].as_str(), Some("DZ0501"), "{broken}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failing_test_is_told_from_a_project_that_does_not_build() {
    told_apart("tests", &[]);
}

#[test]
fn a_failing_test_is_told_from_a_project_that_does_not_build_through_c() {
    told_apart("tests-c", &["--backend", "c"]);
}
