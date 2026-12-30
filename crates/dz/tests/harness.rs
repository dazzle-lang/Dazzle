//! `dz test` and `dz bench` for a program to read (T-0066): `--format=json` puts one
//! document on standard output, and the exit code says whether the project failed to build
//! (1) or what ran failed (2).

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
         #[bench]\nfn adding() {\n    let _sum = add(1, 2)\n}\n\non start() {}\n",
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

    std::fs::write(dir.join("src/main.dz"), "on start() {\n    let n: i32 = \"x\"\n}\n").unwrap();
    let (code, broken) = run(&["test", "--format=json"]);
    assert_eq!(code, 1, "{broken}");
    assert_eq!(broken["diagnostics"][0]["code"].as_str(), Some("DZ0501"), "{broken}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_failing_test_is_told_from_a_project_that_does_not_build() {
    told_apart("tests", &[]);
}

/// The tests of the project are its root's and those of the modules it reaches by `path` inside
/// its folder (spec §17.3, T-0940). A library's, fetched with git or beside the project, run
/// where it is: they read files of its own, and in its user's folder they failed.
#[test]
fn a_librarys_tests_are_not_the_projects() {
    let dir = std::env::temp_dir().join(format!("dz-harness-whose-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let module = |at: &Path, name: &str, deps: &str, called: &str| {
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             std = {{ open = true }}\n{deps}\n[build]\noutput = \"executable\"\n"
        );
        std::fs::write(at.join("dazzle.toml"), manifest).unwrap();
        let text = format!(
            "pub fn f_{name}() {{}}\n\n#[test]\nfn t_{name}() {{\n    assert({called})\n}}\n\n\
             #[bench]\nfn b_{name}() {{}}\n"
        );
        std::fs::write(at.join("src/lib.dz"), text).unwrap();
    };
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(dir.join("far"))
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    module(&dir.join("beside"), "beside", "", "false");
    module(&dir.join("far"), "far", "", "false");
    let mut deps = "near = { path = \"near\" }\nbeside = { path = \"../beside\" }\n".to_owned();
    let fetched = git(&["init", "-q"])
        && git(&["add", "-A"])
        && git(&["commit", "-q", "-m", "release"])
        && git(&["tag", "-a", "v1.0.0", "-m", "v1.0.0"]);
    if fetched {
        let url = dir.join("far").to_string_lossy().replace('\\', "/");
        deps += &format!("far = {{ git = \"{url}\", version = \"1.0.0\" }}\n");
    }
    let app = dir.join("app");
    module(&app, "app", &deps, "true");
    module(&app.join("near"), "near", "", "true");
    let mut main = std::fs::read_to_string(app.join("src/lib.dz")).unwrap();
    main += "\non start() {}\n";
    std::fs::write(app.join("src/lib.dz"), main).unwrap();

    let names = |ran: &Value, key: &str| {
        let mut names: Vec<String> = (ran[key].as_array().unwrap().iter())
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    let (code, ran) = dz(&app, &["test", "--format=json"]);
    assert_eq!((code, names(&ran, "tests")), (0, vec!["app::t_app".into(), "near::t_near".into()]));
    let (_, ran) = dz(&app, &["bench", "--format=json", "--debug"]);
    assert_eq!(names(&ran, "benchmarks"), ["app::b_app", "near::b_near"]);
    // The library's own, where it is.
    let (code, ran) = dz(&dir.join("beside"), &["test", "--format=json"]);
    assert_eq!((code, names(&ran, "tests")), (2, vec!["beside::t_beside".into()]));
    let _ = std::fs::remove_dir_all(&dir);
}
