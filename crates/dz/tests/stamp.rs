//! The build stamp (T-0192): a build with nothing changed skips straight to the executable,
//! and every kind of input a build reads makes the next one run again when it changes.
//!
//! Each test builds a small project in a folder of its own, then builds it again after one
//! change, and asks `--timings` which happened: a skipped build reports one phase, `up to
//! date`. The `dz` identity is pinned through `DZ_STAMP_IDENTITY`, so a test never depends on
//! when this `dz` was built, and every variable the stamp keys on is set or cleared here,
//! never inherited from the machine.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

const MANIFEST: &str = "[module]\nname = \"stamped\"\nsources = [\"src/**/*.dz\"]\n\n\
                        [dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n";

/// A program with one warning, `unused`, so a skipped build can be seen to print it again.
const MAIN: &str = "on start() {\n    let unused = 1\n    println!(\"one\")\n}\n";

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_stamp_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), MANIFEST).unwrap();
    std::fs::write(dir.join("src/main.dz"), MAIN).unwrap();
    dir
}

/// `dz <args> --timings` in `dir`, with the environment the stamp keys on under the test's
/// control: `env` sets variables, everything else in `KEYED` is cleared.
fn dz(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Output {
    let out = dz_command(dir, args, env).output().expect("failed to run dz");
    assert!(out.status.success(), "dz {args:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    out
}

fn dz_command(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Command {
    const KEYED: &[&str] = &["DZ_REGIONS", "DZ_CFLAGS", "DZ_FUZZ_ALLOW", "DZ_STAMP_IDENTITY"];
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dz"));
    cmd.args(args).arg("--timings").current_dir(dir);
    for name in KEYED {
        cmd.env_remove(name);
    }
    // One cache for every test here: what it holds is the same for all of them.
    cmd.env("DZ_CACHE_DIR", std::env::temp_dir().join("dz_stamp_cache"));
    cmd.env("DZ_STAMP_IDENTITY", "test");
    for (k, v) in env {
        cmd.env(k, v);
    }
    cmd
}

fn skipped(out: &Output) -> bool {
    String::from_utf8_lossy(&out.stderr).contains("up to date")
}

/// Build, and check a second build with nothing changed is skipped: the state each test
/// changes one thing from.
fn built(dir: &Path) {
    let first = dz(dir, &["build"], &[]);
    assert!(!skipped(&first), "a first build cannot be up to date");
    assert!(skipped(&dz(dir, &["build"], &[])), "nothing changed, so the build is skipped");
}

#[test]
fn nothing_changed_skips_the_build_and_prints_its_warnings_again() {
    let dir = project("unchanged");
    let first = dz(&dir, &["build"], &[]);
    let again = dz(&dir, &["build"], &[]);
    assert!(skipped(&again));
    let stderr = String::from_utf8_lossy(&again.stderr);
    assert!(stderr.contains("DZ0406"), "the warning is printed again:\n{stderr}");
    assert!(!stderr.contains("type check"), "nothing is analysed:\n{stderr}");
    // Named the way the build that made it named it.
    assert_eq!(first.stdout, again.stdout);
    // `dz run` runs it.
    let run = dz(&dir, &["run"], &[]);
    assert!(skipped(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "one");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edited_source_builds_again() {
    let dir = project("edited");
    built(&dir);
    std::fs::write(dir.join("src/main.dz"), MAIN.replace("one", "two")).unwrap();
    let run = dz(&dir, &["run"], &[]);
    assert!(!skipped(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "two");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same size and the same time as the stamp recorded: only the contents tell. A file
/// whose time was within 2 s of the stamp's when it was written is not trusted by its time,
/// since a file system's clock may tick that coarsely, and is read. Its time is set after
/// the build here, which no clock tick can settle.
#[test]
fn a_source_edited_to_the_same_size_and_time_builds_again() {
    let dir = project("same_size");
    let path = dir.join("src/main.dz");
    let time = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    dz(&dir, &["build"], &[]);
    std::fs::write(&path, MAIN.replace("one", "eno")).unwrap();
    std::fs::File::options().write(true).open(&path).unwrap().set_modified(time).unwrap();
    let run = dz(&dir, &["run"], &[]);
    assert!(!skipped(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "eno");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_file_added_to_or_removed_from_the_sources_builds_again() {
    let dir = project("added");
    built(&dir);
    let extra = dir.join("src/extra.dz");
    std::fs::write(&extra, "fn helper() -> i32 {\n    return 1\n}\n").unwrap();
    assert!(!skipped(&dz(&dir, &["build"], &[])), "a file was added");
    assert!(skipped(&dz(&dir, &["build"], &[])));
    std::fs::remove_file(&extra).unwrap();
    assert!(!skipped(&dz(&dir, &["build"], &[])), "a file was removed");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_edited_manifest_builds_again() {
    let dir = project("manifest");
    built(&dir);
    std::fs::write(dir.join("dazzle.toml"), format!("{MANIFEST}# edited\n")).unwrap();
    assert!(!skipped(&dz(&dir, &["build"], &[])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Another option is another build with a stamp of its own, so switching back finds the
/// first still up to date. Both write the same executable, so each sees it changed and
/// builds again, which the link stamp makes cheap.
#[test]
fn an_option_or_a_variable_is_another_build() {
    let dir = project("options");
    built(&dir);
    assert!(!skipped(&dz(&dir, &["build", "--no-line-directives"], &[])));
    assert!(skipped(&dz(&dir, &["build", "--no-line-directives"], &[])));
    assert!(!skipped(&dz(&dir, &["build"], &[("DZ_REGIONS", "0")])));
    assert!(skipped(&dz(&dir, &["build"], &[("DZ_REGIONS", "0")])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program names its sources as the command line named the project (T-0188), so building
/// it from beside the project makes a different program, which the stamp must not skip.
#[test]
fn a_build_named_from_another_folder_is_another_build() {
    let dir = project("elsewhere");
    built(&dir);
    let parent = dir.parent().unwrap();
    let name = dir.file_name().unwrap().to_str().unwrap();
    assert!(!skipped(&dz(parent, &["build", name], &[])));
    assert!(skipped(&dz(parent, &["build", name], &[])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `dz` built again may generate other C from the same source.
#[test]
fn another_dz_builds_again() {
    let dir = project("identity");
    built(&dir);
    assert!(!skipped(&dz(&dir, &["build"], &[("DZ_STAMP_IDENTITY", "another dz")])));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_deleted_executable_builds_again() {
    let dir = project("deleted");
    built(&dir);
    std::fs::remove_dir_all(dir.join("build/c/bin")).unwrap();
    let run = dz(&dir, &["run"], &[]);
    assert!(!skipped(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "one");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A C header the program imports, and a library's own source, are inputs as much as a
/// `.dz` file is: `tests/run/cinterop_header` imports and compiles one single-header library.
#[test]
fn an_edited_c_header_builds_again() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/cinterop_header");
    let dir = std::env::temp_dir().join(format!("dz_stamp_header_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&from, &dir);
    built(&dir);
    let header = dir.join("vendor/shl/shl.h");
    let text = std::fs::read_to_string(&header).unwrap();
    std::fs::write(&header, format!("{text}\n/* edited */\n")).unwrap();
    assert!(!skipped(&dz(&dir, &["build"], &[])));
    assert!(skipped(&dz(&dir, &["build"], &[])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same under a folder whose name is not all ASCII, which TCC names in the system's code
/// page (T-1166).
#[test]
fn an_edited_c_header_builds_again_under_any_name() {
    let dir = with_library("caf\u{e9}");
    built(&dir);
    std::fs::write(dir.join("value.h"), "#define VALUE 600000\n").unwrap();
    let out = dz(&dir, &["run"], &[]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "600000");
    assert!(skipped(&dz(&dir, &["build"], &[])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `from` into `to`, without its `build/`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (e.path(), to.join(e.file_name()));
        if e.file_type().unwrap().is_dir() {
            if e.file_name() != "build" {
                copy_tree(&src, &dst);
            }
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// A C compiler of the test's own, `dir/compiler`: a script around the machine's, which runs
/// `after` once a compile of the library `tally.c` has ended, and `before` as it starts, each
/// written for `sh` and for `cmd`. `None` where there is no compiler to stand in for.
fn standing_in(dir: &Path, before: (&str, &str), after: (&str, &str)) -> Option<String> {
    let runs = |cc: &&str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    let Some(real) = ["clang", "gcc", "cc"].into_iter().find(runs) else {
        eprintln!("skipping: no C compiler available");
        return None;
    };
    let (path, text) = if cfg!(windows) {
        let step = |s: &str| match s {
            "" => String::new(),
            s => format!("if %tally%==1 {s}\r\n"),
        };
        let text = format!(
            "@echo off\r\nset tally=0\r\necho %* | findstr /c:\"tally.c\" >nul && set tally=1\r\n\
             {}{real} %*\r\nset code=%errorlevel%\r\n{}exit /b %code%\r\n",
            step(before.1),
            step(after.1)
        );
        (dir.join("compiler.bat"), text)
    } else {
        let step = |s: &str| match s {
            "" => String::new(),
            s => format!("[ $tally = 1 ] && {{ {s}; }}\n"),
        };
        let text = format!(
            "#!/bin/sh\ntally=0\ncase \"$*\" in *tally.c*) tally=1;; esac\n\
             {}{real} \"$@\"\ncode=$?\n{}exit $code\n",
            step(before.0),
            step(after.0)
        );
        (dir.join("compiler.sh"), text)
    };
    std::fs::write(&path, text).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    }
    Some(path.display().to_string())
}

/// A project over a C library of one file, `tally.c`, whose header says what it returns.
fn with_library(name: &str) -> PathBuf {
    let dir = project(name);
    let recipe = "\n[cpp.libs.tally]\nsources = [\"tally.c\"]\nimport = [\"tally.h\"]\n\
                  include_dirs = [\".\"]\nkeeps = []\n";
    let deps = "[dependencies]\n";
    let manifest = MANIFEST.replace(deps, &format!("{deps}tally = {{ cpp = \"tally\" }}\n"));
    std::fs::write(dir.join("dazzle.toml"), manifest + recipe).unwrap();
    std::fs::write(dir.join("tally.h"), "int tally(void);\n").unwrap();
    std::fs::write(dir.join("value.h"), "#define VALUE 1\n").unwrap();
    let source = "#include \"tally.h\"\n#include \"value.h\"\nint tally(void) { return VALUE; }\n";
    std::fs::write(dir.join("tally.c"), source).unwrap();
    let main = "on start() {\n    println!(\"{}\", tally::tally())\n}\n";
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    dir
}

/// A library's object is compiled where the old one is, so what the old one's stamp says goes
/// first: a build stopped part-way would leave it saying the new object is of the old header
/// (T-0850).
#[test]
fn an_objects_stamp_goes_before_it_is_compiled_again() {
    let dir = with_library("stopped");
    let Some(cc) = standing_in(
        &dir,
        (
            "echo compiled >>seen.log; ls build/c/obj/tally/tally-*.stamp >>seen.log 2>/dev/null",
            "(echo compiled& if exist build\\c\\obj\\tally\\tally-*.stamp echo there)>>seen.log",
        ),
        ("", ""),
    ) else {
        return;
    };
    let run = |want: &str| {
        let out = dz(&dir, &["run", "--cc", &cc], &[]);
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), want);
    };
    run("1");
    std::fs::write(dir.join("value.h"), "#define VALUE 22\n").unwrap();
    run("22");
    let seen = std::fs::read_to_string(dir.join("seen.log")).unwrap_or_default();
    let seen: Vec<&str> = seen.split_whitespace().collect();
    assert_eq!(
        seen, ["compiled"; 2],
        "the old object's stamp was there while the new one was compiled"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A step for `standing_in` that waits a second, long enough for another build to begin.
const WAIT: (&str, &str) =
    ("echo compiled >>seen.log; sleep 1", "(echo compiled>>seen.log& ping -n 2 127.0.0.1 >nul)");

/// A step that puts `next.h` in place of `file`, once.
fn edits(file: &str) -> (String, String) {
    (
        format!("[ -f edited ] || {{ cat next.h > {file}; echo > edited; }}"),
        format!("if not exist edited (type next.h>{file}& echo x>edited)"),
    )
}

/// An edit made while a library is compiled is not in the object, so the next build makes the
/// object again (T-0851).
#[test]
fn a_library_edited_while_it_is_compiled_is_compiled_again() {
    let dir = with_library("during");
    std::fs::write(dir.join("next.h"), "#define VALUE 2\n").unwrap();
    let (sh, cmd) = edits("value.h");
    let Some(cc) = standing_in(&dir, ("", ""), (&sh, &cmd)) else { return };
    let run = || {
        let out = dz(&dir, &["run", "--cc", &cc], &[]);
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(run(), "1");
    assert_eq!(run(), "2", "the edit was recorded as built");
    assert!(skipped(&dz(&dir, &["build", "--cc", &cc], &[])));
    let _ = std::fs::remove_dir_all(&dir);
}

/// So is one made after the import to a header that declared nothing when it was read, though
/// the C compiled since is of the new text (T-0851).
#[test]
fn a_header_edited_after_it_is_read_is_read_again() {
    let dir = with_library("reread");
    std::fs::write(dir.join("tally.h"), "#include \"value.h\"\nint tally(void);\n").unwrap();
    std::fs::write(dir.join("value.h"), "/* nothing yet */\n").unwrap();
    std::fs::write(dir.join("next.h"), "#define LIMIT 20\n").unwrap();
    // The library does not include it: only the import says it was read.
    std::fs::write(dir.join("tally.c"), "int tally(void) { return 1; }\n").unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        "on start() {\n    println!(\"{}\", tally::tally())\n}\n",
    )
    .unwrap();
    let (sh, cmd) = edits("value.h");
    let Some(cc) = standing_in(&dir, ("", ""), (&sh, &cmd)) else { return };
    let build = || dz(&dir, &["build", "--cc", &cc], &[]);
    assert!(!skipped(&build()));
    assert!(!skipped(&build()), "the edit was recorded as read");
    assert!(skipped(&build()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two builds of one project at once: the second waits, and then has nothing to do (T-0851).
#[test]
fn two_builds_at_once_take_turns() {
    let dir = with_library("turns");
    let Some(cc) = standing_in(&dir, WAIT, ("", "")) else { return };
    let outs: Vec<Output> = std::thread::scope(|scope| {
        let runs: Vec<_> =
            (0..2).map(|_| scope.spawn(|| dz(&dir, &["run", "--cc", &cc], &[]))).collect();
        runs.into_iter().map(|r| r.join().unwrap()).collect()
    });
    for out in &outs {
        assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1");
    }
    let seen = std::fs::read_to_string(dir.join("seen.log")).unwrap();
    assert_eq!(seen.split_whitespace().count(), 1, "both built the library");
    assert_eq!(outs.iter().filter(|o| skipped(o)).count(), 1, "one found it up to date");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build stopped half way, by whoever closed the terminal: the next one makes what the sources say,
/// wherever it stopped (T-0880).
#[test]
fn a_build_stopped_half_way_is_finished_by_the_next() {
    let dir = with_library("killed");
    let write = |n: u128| {
        std::fs::write(dir.join("tally.c"), format!("int tally(void) {{ return {n}; }}\n"))
            .unwrap();
        let main = format!("on start() {{\n    println!(\"{{}} {n}\", tally::tally())\n}}\n");
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
    };
    std::fs::write(dir.join("tally.h"), "int tally(void);\n").unwrap();
    write(0);
    dz(&dir, &["build"], &[]);
    write(1);
    let start = std::time::Instant::now();
    dz(&dir, &["build"], &[]);
    let whole = start.elapsed().as_millis();
    for n in 2..10 {
        write(n);
        let mut build = dz_command(&dir, &["build"], &[])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis((whole * (n - 1) / 9) as u64));
        // It may be over already.
        let _ = build.kill();
        build.wait().unwrap();
        let run = dz(&dir, &["run"], &[]);
        assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), format!("{n} {n}"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a killed build left compiling is waited for, so it writes nothing under the next build
/// (T-1650).
#[test]
fn a_build_waits_for_the_compiler_a_killed_one_left() {
    let dir = with_library("left");
    // Slow while `slow` is there, which the test takes away once it has killed the first.
    let Some(cc) = standing_in(
        &dir,
        (
            "echo began >>seen.log; [ -f slow ] && { rm slow; sleep 3; }",
            "(echo began>>seen.log& if exist slow (del slow& ping -n 4 127.0.0.1 >nul))",
        ),
        ("echo ended >>seen.log", "echo ended>>seen.log"),
    ) else {
        return;
    };
    let seen = || {
        let text = std::fs::read_to_string(dir.join("seen.log")).unwrap_or_default();
        text.split_whitespace().map(str::to_owned).collect::<Vec<_>>()
    };
    std::fs::write(dir.join("slow"), "").unwrap();
    let mut first = dz_command(&dir, &["build", "--cc", &cc], &[])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .unwrap();
    let start = std::time::Instant::now();
    // `slow` is gone once the compiler waits.
    while dir.join("slow").exists() {
        assert!(start.elapsed().as_secs() < 60, "the library was never compiled");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    first.kill().unwrap();
    first.wait().unwrap();
    assert_eq!(seen(), ["began"]);
    std::fs::write(dir.join("value.h"), "#define VALUE 2\n").unwrap();
    let out = dz(&dir, &["run", "--cc", &cc], &[]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "2");
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(said.contains("waiting for the compiler that a stopped `dz` left"), "{said}");
    assert_eq!(seen(), ["began", "ended", "began", "ended"], "two compiles at once");
    // A build that ended leaves nothing to wait for.
    std::fs::write(dir.join("value.h"), "#define VALUE 3\n").unwrap();
    let out = dz(&dir, &["run", "--cc", &cc], &[]);
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "3");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("waiting for"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A lockfile that names another commit, as one pulled after somebody's `dz update` does, builds
/// that commit's code (T-0880).
#[test]
fn a_changed_lockfile_builds_again() {
    let dir = project("lockfile");
    let repo = dir.join("greet");
    let git = |args: &[&str]| {
        let mut cmd = Command::new("git");
        cmd.arg("-C").arg(&repo).args(["-c", "user.name=t", "-c", "user.email=t@t"]);
        cmd.args(["-c", "commit.gpgsign=false", "-c", "tag.gpgsign=false"]);
        let out = cmd.args(args).output().ok()?;
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        Some(String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    let hello = |n: i32| {
        let text = format!("pub fn hello() -> i32 {{\n    return {n}\n}}\n");
        std::fs::write(repo.join("src/lib.dz"), text).unwrap();
    };
    std::fs::create_dir_all(repo.join("src")).unwrap();
    let lib = MANIFEST.replace("stamped", "greet").replace("executable", "static-lib");
    std::fs::write(repo.join("dazzle.toml"), lib).unwrap();
    hello(1);
    if git(&["init", "-q"]).is_none() {
        eprintln!("skipping: git is not available");
        return;
    }
    let commit = |message: &str| {
        git(&["add", "-A"]);
        git(&["commit", "-q", "-m", message]);
        git(&["rev-parse", "HEAD"]).unwrap()
    };
    let first = commit("one");
    git(&["tag", "v1.0.0"]);
    let url = repo.to_string_lossy().replace('\\', "/");
    let dep =
        format!("std = {{ open = true }}\ngreet = {{ git = \"{url}\", version = \"1.0.0\" }}");
    let manifest = MANIFEST.replace("std = { open = true }", &dep);
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    let main = "on start() {\n    println!(\"{}\", greet::hello())\n}\n";
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    assert_eq!(String::from_utf8_lossy(&dz(&dir, &["run"], &[]).stdout).trim(), "1");
    assert!(skipped(&dz(&dir, &["build"], &[])));

    hello(2);
    let second = commit("two");
    git(&["tag", "-f", "v1.0.0"]);
    assert!(skipped(&dz(&dir, &["build"], &[])), "the lockfile holds the first");
    let lock = dir.join("dazzle.lock");
    let text = std::fs::read_to_string(&lock).unwrap();
    assert!(text.contains(&first), "{text}");
    std::fs::write(&lock, text.replace(&first, &second)).unwrap();
    let run = dz(&dir, &["run"], &[]);
    assert!(!skipped(&run));
    assert_eq!(String::from_utf8_lossy(&run.stdout).trim(), "2");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A compiler upgraded in place, the same path with another file at it, compiles everything
/// again: the new one's link may refuse the old one's objects (T-0852).
#[test]
fn an_upgraded_compiler_compiles_everything_again() {
    let dir = with_library("upgraded");
    let Some(cc) = standing_in(&dir, ("", ""), ("", "")) else { return };
    let build = || dz(&dir, &["build", "--cc", &cc], &[]);
    // What the program's own objects were made by and from.
    let keys = || -> Vec<String> {
        let files = std::fs::read_dir(dir.join("build/c/obj")).unwrap().flatten();
        let mut keys: Vec<_> =
            files.map(|f| f.path()).filter(|p| p.extension().is_some_and(|e| e == "key")).collect();
        keys.sort();
        keys.iter().map(|p| std::fs::read_to_string(p).unwrap()).collect()
    };
    build();
    let first = keys();
    assert!(!first.is_empty());
    let script = std::fs::read_to_string(&cc).unwrap();
    std::fs::write(&cc, script + "\n").unwrap();
    let again = build();
    let stderr = String::from_utf8_lossy(&again.stderr);
    assert!(stderr.contains("compiling tally"), "the library is the old compiler's:\n{stderr}");
    let second = keys();
    assert_eq!(first.len(), second.len());
    assert!(first.iter().zip(&second).all(|(a, b)| a != b), "an object is the old compiler's");
    assert!(skipped(&build()));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A page's text is the same whatever the program, so a debug build after a release one was
/// said to be up to date with the release's `.wasm`, and so was one whose `.wasm` was gone
/// (T-0849). Only with Emscripten, and slow: CI's web job runs it, with `--ignored`.
#[test]
#[ignore = "needs Emscripten"]
fn a_web_build_is_judged_by_its_program_too() {
    let dir = project("web");
    let web = |more: &[&str]| dz(&dir, &[&["build", "--target", "web"], more].concat(), &[]);
    let wasm = dir.join("build/web/stamped.wasm");
    let find = || {
        assert!(wasm.is_file(), "{} is where the program is", wasm.display());
        std::fs::read(&wasm).unwrap()
    };
    assert!(!skipped(&web(&[])));
    assert!(skipped(&web(&[])));
    let debug = find();
    assert!(!skipped(&web(&["--release"])));
    assert_ne!(find(), debug);
    assert!(!skipped(&web(&[])));
    assert_eq!(find(), debug);
    std::fs::remove_file(&wasm).unwrap();
    assert!(!skipped(&web(&[])));
    assert_eq!(find(), debug);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project's own path is no pattern: one in `a[b]` had no sources, and its C library none
/// either (T-0863). `ab` beside it is what `a[b]` would match.
#[test]
fn a_folder_with_brackets_in_its_name_builds() {
    let outer = std::env::temp_dir().join(format!("dz_stamp_brackets_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&outer);
    let manifest = MANIFEST
        .replace("[dependencies]\n", "exclude = [\"src/not*.dz\"]\n\n[dependencies]\none = { cpp = \"one\" }\n")
        + "\n[cpp.libs.one]\nroot = \"vendor\"\ninclude_dirs = [\".\"]\nsources = [\"*.c\"]\nimport = [\"one.h\"]\n";
    for (name, n) in [("ab", 1), ("a[b]", 2)] {
        let dir = outer.join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::create_dir_all(dir.join("vendor")).unwrap();
        std::fs::write(dir.join("dazzle.toml"), &manifest).unwrap();
        std::fs::write(
            dir.join("src/main.dz"),
            "on start() {\n    println!(\"{}\", one::one())\n}\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/not_this.dz"), "on start( {").unwrap();
        std::fs::write(dir.join("vendor/one.h"), "int one(void);\n").unwrap();
        std::fs::write(dir.join("vendor/one.c"), format!("int one(void) {{ return {n}; }}\n"))
            .unwrap();
    }
    let dir = outer.join("a[b]");
    built(&dir);
    // Named from outside, as well as from inside.
    let out = dz(&outer, &["run", dir.to_str().unwrap()], &[]);
    assert!(String::from_utf8_lossy(&out.stdout).contains('2'), "{out:?}");
    std::fs::write(dir.join("src/more.dz"), "fn more() {}\n").unwrap();
    assert!(!skipped(&dz(&dir, &["build"], &[])), "a new source is found");
    let _ = std::fs::remove_dir_all(&outer);
}
