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
        std::fs::write(dir.join(p).join("src/main.dz"), "on start() {\n  let x = 1\n}\n").unwrap();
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
        assert_eq!(text.replace("\r\n", "\n"), "on start() {\n    let x = 1\n}\n");
    }
    let out = dz(&["fmt", "."], &dir);
    assert!(errors(&out).contains("no dazzle.toml"), "{}", errors(&out));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz build lone.dz` read the program as a manifest, with an error for each of its lines; and a
/// file that a project lists is the project's, never one of its own (spec §3.1, D-0234).
#[test]
fn a_source_file_of_a_project_is_refused() {
    let dir = two_projects("lone");
    std::fs::write(dir.join("lone.dz"), "on start() {\n    let x = 1\n}\n").unwrap();
    for command in ["build", "test", "c"] {
        let out = dz(&[command, "lone.dz"], &dir);
        assert!(!out.status.success(), "{command}");
        let said = errors(&out);
        assert_eq!(said.matches("error[").count(), 1, "{command}: {said}");
        assert!(said.contains("lone.dz is a source file") && said.contains("dz new"), "{said}");
    }
    let folder = std::fs::canonicalize(dir.join("a")).unwrap().display().to_string();
    let folder = folder.trim_start_matches(r"\\?\").to_owned();
    for command in ["run", "check", "build"] {
        let said = errors(&dz(&[command, "a/src/main.dz"], &dir));
        assert_eq!(said.matches("error[").count(), 1, "{command}: {said}");
        assert!(said.contains(&folder), "{folder} in {said}");
    }
    // What is refused leaves no build folder behind.
    assert!(!dir.join("build").exists() && !dir.join("a/src/build").exists());
    // Read as JSON, the refusal is a diagnostic as any other is.
    let out = dz(&["check", "a/src/main.dz", "--format=json"], &dir);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stdout).contains("DZ0001"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz check` and `dz run` of a file that is in no project (spec §3.1, D-0234): a path with spaces
/// and a `[`, two files of one name, what the program is given, its exit code, and nothing written
/// beside it.
#[test]
fn one_file_runs_and_leaves_nothing_beside_it() {
    let dir = std::env::temp_dir().join(format!("dz_command_one_file_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let cache = dir.join("cache");
    let dz_in = |args: &[&str], at: &Path| {
        Command::new(env!("CARGO_BIN_EXE_dz"))
            .args(args)
            .current_dir(at)
            .env("DZ_CACHE_DIR", &cache)
            .output()
            .unwrap()
    };
    let program = |text: &str| {
        format!(
            "on start() {{\n    let args = Process::args()\n    println!(\"{text} {{}}\", args.len() - 1)\n    \
             for &a in args.as_slice()[1..] {{ println!(\"{{}}\", a) }}\n    Process::exit(3)\n}}\n"
        )
    };
    let (one, two) = (dir.join("my [first] files"), dir.join("second"));
    for (folder, text) in [(&one, "one"), (&two, "two")] {
        std::fs::create_dir_all(folder).unwrap();
        std::fs::write(folder.join("try it.dz"), program(text)).unwrap();
    }
    // Beside a project, and not in what it lists.
    std::fs::create_dir_all(two.join("src")).unwrap();
    std::fs::write(two.join("src/main.dz"), "on start() {}\n").unwrap();
    let manifest = "[module]\nname = \"two\"\nsources = [\"src/**/*.dz\"]\n";
    std::fs::write(two.join("dazzle.toml"), manifest).unwrap();

    let names = |folder: &Path| {
        let mut all: Vec<_> =
            std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().file_name()).collect();
        all.sort();
        all
    };
    let before = (names(&one), names(&two));
    let full = one.join("try it.dz");
    for (path, at) in [("try it.dz", &one), ("try it.dz", &two), (full.to_str().unwrap(), &dir)] {
        let out = dz_in(&["check", path], at);
        assert!(out.status.success(), "{}", errors(&out));
    }
    // A mistake is the file's, by its own path.
    std::fs::write(one.join("wrong.dz"), "on start() {\n    let x: i32 = true\n}\n").unwrap();
    let out = dz_in(&["check", "wrong.dz"], &one);
    let said = errors(&out);
    assert!(!out.status.success() && said.contains("DZ0501"), "{said}");
    assert!(said.contains("wrong.dz:2:18") && !said.contains("cache"), "{said}");
    std::fs::remove_file(one.join("wrong.dz")).unwrap();
    // One that is not there is no file to run.
    assert!(!dz_in(&["run", "gone.dz"], &one).status.success());

    // Checking needs no compiler; running does.
    let compiler = ["cc", "clang", "gcc"]
        .iter()
        .find(|c| Command::new(c).arg("--version").output().is_ok_and(|o| o.status.success()));
    if let Some(cc) = compiler {
        let ran = |args: &[&str], at: &Path| {
            let out = dz_in(&[&["run"], args].concat(), at);
            assert_eq!(out.status.code(), Some(3), "{}", errors(&out));
            String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
        };
        assert_eq!(ran(&["try it.dz", "--cc", cc, "--", "a b", "-c"], &one), "one 2\na b\n-c\n");
        assert_eq!(ran(&["try it.dz", "--cc", cc], &two), "two 0\n");
        assert_eq!(ran(&["--release", full.to_str().unwrap(), "--cc", cc], &dir), "one 0\n");
        // Edited, it is built again.
        std::fs::write(one.join("try it.dz"), program("changed")).unwrap();
        assert_eq!(ran(&["try it.dz", "--cc", cc], &one), "changed 0\n");
    } else {
        eprintln!("skipping: no C compiler available");
    }
    assert_eq!((names(&one), names(&two)), before);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Windows' mathematics, which a program built with MinGW's GCC asks for by name (T-1538), is in none that uses no
/// mathematics: GCC kept its fourteen functions, and compiled them in each release link (T-1579).
#[test]
#[cfg(windows)]
fn a_program_without_mathematics_has_none_of_windows() {
    if !Command::new("gcc").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("skipping: no gcc available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("dz_command_maths_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = "[module]\nname = \"sums\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    for (says, has) in [("1 + 2", false), ("(Process::args().len() as f64).sin()", true)] {
        let main = format!("on start() {{\n    println!(\"{{}}\", {says})\n}}\n");
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        let out = dz(&["build", "--release", "--cc", "gcc"], &dir);
        assert!(out.status.success(), "{}", errors(&out));
        let program = std::fs::read(dir.join("build/c/bin/sums.exe")).unwrap();
        let named = program.windows(b"ucrtbase.dll".len()).any(|w| w == b"ucrtbase.dll");
        assert_eq!(named, has, "{says}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build that is not a release names its commit and the commit's day (T-1009, T-1364), where
/// there is one to name: seven digits, whatever the repository. The tests are built with it, from the same sources.
#[test]
fn the_version_names_the_commit() {
    let out = dz(&["--version"], &std::env::temp_dir());
    let said = String::from_utf8_lossy(&out.stdout).trim().to_owned();
    let version = said.strip_prefix("dz ").unwrap_or_else(|| panic!("{said}"));
    if option_env!("DZ_RELEASE").is_some() {
        return;
    }
    match version.split_once('+') {
        Some((version, built)) => {
            assert_eq!(version, env!("CARGO_PKG_VERSION"));
            let (commit, day) = built.split_once(' ').unwrap_or_else(|| panic!("{said}"));
            let shape: String =
                day.chars().map(|c| if c.is_ascii_digit() { '0' } else { c }).collect();
            assert_eq!(shape, "(0000-00-00)", "{said}");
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
    std::fs::write(dir.join("a/src/main.dz"), "on start() {\n    b::f()\n}\n").unwrap();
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

/// What 0.7 removed or refuses and `dz fix` rewrites in a module for 0.6 (D-0196, T-0938).
#[test]
fn a_module_for_an_older_dazzle_is_rewritten() {
    let dir = two_projects("rewritten");
    let toml = |line: &str| {
        let deps = "[dependencies]\nstd = { open = true }";
        let text = format!("[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n{line}\n{deps}\n");
        std::fs::write(dir.join("a/dazzle.toml"), text).unwrap();
    };
    let old = "fn main() {\n    let x: i32 = 5\n    let p: ^i32 = &x\n    let cut = p as i32\n    \
               println!(\"{}\", cut == p as usize as i32)\n    Process::flush()\n    \
               std::Process::flush()\n}\n";
    let main = dir.join("a/src/main.dz");

    // In a newer one `p^` is as likely to be meant, so the cast is left.
    std::fs::write(&main, old).unwrap();
    toml("");
    let _ = dz(&["fix", "a"], &dir);
    assert!(std::fs::read_to_string(&main).unwrap().contains("let cut = p as i32"));

    std::fs::write(&main, old).unwrap();
    toml("dazzle = \"0.6\"");
    let out = dz(&["fix", "a"], &dir);
    assert!(out.status.success(), "{}", errors(&out));
    let new = old
        .replace("fn main", "on start")
        .replace("p as i32", "p as usize as i32")
        .replace("std::Process::flush", "std::io::flush")
        .replace("Process::flush", "io::flush");
    assert_eq!(std::fs::read_to_string(&main).unwrap(), new);
    assert!(dz(&["check", "a"], &dir).status.success());

    // `io` is a name of the module's own here, and `std`'s is written whole.
    std::fs::write(&main, format!("{old}\nstruct io {{}}\n")).unwrap();
    let _ = dz(&["fix", "a"], &dir);
    let fixed = std::fs::read_to_string(&main).unwrap();
    assert_eq!(fixed.matches(" std::io::flush()").count(), 2, "{fixed}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A cast through two references was an address in 0.6, and is the number (r529, T-0939).
#[test]
fn what_means_something_else_is_said_in_an_older_module() {
    let dir = two_projects("meaning");
    let body = "on start() {\n    let x: i32 = 5\n    let mut ids = List<&i32>()\n    ids.push(&x)\n                    println!(\"{} {} {}\", ids[0] as i64, x as i64, ids[0] as f32)\n}\n";
    std::fs::write(dir.join("a/src/main.dz"), body).unwrap();
    for (line, times) in [("dazzle = \"0.6\"", 1), ("dazzle = \"0.7\"", 0), ("", 0)] {
        let deps = "[dependencies]\nstd = { open = true }";
        let text = format!("[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n{line}\n{deps}\n");
        std::fs::write(dir.join("a/dazzle.toml"), text).unwrap();
        let out = dz(&["check", "a"], &dir);
        let said = errors(&out);
        assert!(out.status.success(), "{said}");
        assert_eq!(said.matches("warning[DZ0013]").count(), times, "{line}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz hir | head` ended in a panic: whoever reads may stop, and `dz` then stops quietly
/// (T-1169).
#[test]
fn a_reader_that_stops_is_no_error() {
    let dir = two_projects("pipe");
    let main = "a/src/main.dz";
    for args in [
        &["hir", "a"][..],
        &["parse", main],
        &["lex", main],
        &["expand", main],
        &["fmt", "--stdout", main],
        &["query", "outline", main, "--path", "a"],
        &["api", "std"],
        &["explain", "DZ0401"],
        &["--help"],
        &["--version"],
    ] {
        let mut ran = Command::new(env!("CARGO_BIN_EXE_dz"))
            .args(args)
            .current_dir(&dir)
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .spawn()
            .unwrap();
        drop(ran.stdout.take());
        let out = ran.wait_with_output().unwrap();
        let said = errors(&out);
        assert!(!said.contains("panicked") && !said.contains("cannot write"), "{args:?}: {said}");
        assert_ne!(out.status.code(), Some(101), "{args:?}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz expand` prints one file, and a declaration inside a function where it was written: it was
/// printed under the name it is given at module level, which no program can write (T-1169).
#[test]
fn expand_prints_a_file_that_parses() {
    let dir = two_projects("expand");
    let text = "on start() {\n    struct Pick {\n        pub n: i32\n    }\n\n    fn twice(n: i32) -> i32 {\n        \
                return n * 2\n    }\n\n    let p = Pick{ n: twice(2) }\n    println!(\"{}\", p.n)\n}\n";
    std::fs::write(dir.join("a/src/main.dz"), text).unwrap();
    let out = dz(&["expand", "a/src/main.dz"], &dir);
    let printed = String::from_utf8(out.stdout.clone()).unwrap();
    assert!(out.status.success(), "{}", errors(&out));
    assert!(printed.contains("    struct Pick {") && !printed.contains("::Pick"), "{printed}");
    std::fs::write(dir.join("b/src/main.dz"), &printed).unwrap();
    let parsed = dz(&["parse", "b/src/main.dz"], &dir);
    assert!(parsed.status.success(), "{printed}\n{}", errors(&parsed));

    let said = errors(&dz(&["expand", "a"], &dir));
    assert!(said.contains("is a folder"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Each says what is missing (T-1169).
#[test]
fn a_command_with_nothing_to_work_on_says_what_it_wants() {
    let dir = two_projects("nothing");
    let said = errors(&dz(&["query", "outline"], &dir.join("a")));
    assert!(said.contains(".dz"), "{said}");
    let said = errors(&dz(&["run"], &dir));
    assert!(said.contains("dz new") && said.contains("dz run file.dz"), "{said}");
    let out = dz(&["build", "a", "--cc", "no-such-compiler"], &dir);
    let said = errors(&out);
    assert!(!out.status.success());
    assert_eq!(said.matches("cannot run").count(), 1, "{said}");
    assert!(said.contains("--cc"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
