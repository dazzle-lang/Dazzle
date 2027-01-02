//! What the `dz` command takes and prints: arguments, `dz test`, `dz bench`, `--timings`.

use super::*;

/// `Process::args`, `Process::env` and `Process::exit` (spec §14.4), on the built binary run
/// directly: a non-ASCII argument arrives as UTF-8 (on Windows it is re-read from the wide
/// command line), a variable set for the child is seen, and the exit code is the program's.
#[test]
fn process_arguments_environment_and_exit_code() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("process", "dz_process_args");
    let built = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().expect("run dz");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let exe = dir.join("build/c/bin").join(if cfg!(windows) { "process.exe" } else { "process" });
    let out = Command::new(&exe)
        // Quotes, backslashes before a quote and at the end, a tab and an empty argument: on
        // Windows the runtime splits the command line itself (T-0537), by the rules Rust
        // quotes these by.
        .args(["héllo wörld", "two", r#"say "hi""#, r"c:\dir\", r#"a\\"b"#, "tab\there", "", "7"])
        .env("DZ_PROCESS_GREETING", "✓ hi")
        .output()
        .expect("run the program");
    assert_eq!(out.status.code(), Some(7), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(
        stdout,
        concat!(
            "program named true\narguments 8\narg 1 héllo wörld\narg 2 two\n",
            r#"arg 3 say "hi""#,
            "\n",
            r"arg 4 c:\dir\",
            "\n",
            r#"arg 5 a\\"b"#,
            "\narg 6 tab\there\narg 7 \narg 8 7\nPATH set true\n",
            "unset true\ngreeting ✓ hi\nexiting with 7"
        )
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where a file's name may hold a `\`, the paths worked out from a listed one keep it (T-1493),
/// where they named another file. No name on Windows holds one, so no fixture can.
#[cfg(unix)]
#[test]
fn the_parent_of_a_listed_path_keeps_a_backslash() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_path_backslash",
        "[module]\nname = \"slashes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        r#"on start() {
    let folders = Directory::list(&Path("in")) or { return }
    for &d in folders {
        let files = Directory::list(&d) or { return }
        for &f in files {
            println!("{} {}", f.as_str(), f.parent() == d)
            println!("{} {}", f.with_extension("md").as_str(), f.join("") == f)
        }
    }
}
"#,
    );
    std::fs::create_dir_all(dir.join(r"in/a\b")).expect("a folder with a backslash in its name");
    std::fs::write(dir.join(r"in/a\b/c\d.txt"), "").expect("a file with one");
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap()])
        .current_dir(&dir)
        .output()
        .expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(stdout, "in/a\\b/c\\d.txt true\nin/a\\b/c\\d.md true");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `eprint`/`eprintln` write to stderr and `print`/`println` to stdout, each formatting as
/// the other does (spec §12.9). A fixture's `expected.txt` sees only stdout, so this is
/// asserted on the two streams directly.
#[test]
fn eprintln_writes_to_stderr() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_stderr",
        "[module]\nname = \"streams\"\nsources = [\"src/**/*.dz\"]\n",
        "on start() {\n    println!(\"out {}\", 1)\n    eprintln!(\"err {:x}\", 255)\n    print!(\"a\")\n    eprint!(\"b{{}}\")\n    println!(\"\")\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "out 1\na");
    let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
    assert!(stderr.ends_with("err ff\nb{}"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--release` overrides the manifest's `[build] optimize` for one command.
///
/// Asserted through behaviour rather than through the command line the driver built: the
/// point is that the program still compiles and runs identically at every level, which is
/// what makes the flag safe to reach for when measuring.
#[test]
fn a_build_mode_can_be_chosen_on_the_command_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    // A scratch copy, not `tests/run/hello` itself: cargo runs tests in parallel and
    // `hello_world_runs` builds that directory too, so sharing one would race in `build/`.
    let dir = scratch(
        "dz_build_modes",
        "[module]\nname = \"hello\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "on start() {\n    println!(\"Hello, world!\")\n}\n",
    );
    for mode in ["--debug", "--release", "--shipping"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
            .output()
            .expect("failed to run dz");
        assert!(
            out.status.success(),
            "{mode}: dz run failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        assert_eq!(
            normalise(&String::from_utf8_lossy(&out.stdout)),
            "Hello, world!",
            "{mode}: stdout differs"
        );
    }

    let bad = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), "--nonsense"])
        .output()
        .expect("failed to run dz");
    assert!(!bad.status.success(), "an unknown option should be refused");
}

/// What follows `--` is the program's, options and all (T-0870).
#[test]
fn dz_run_gives_the_program_what_follows_two_dashes() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("hello", "dz_run_args");
    let main = "on start() {\n    let args = Process::args()\n    for i in 1..args.len() {\n        println!(\"[{}]\", args[i])\n    }\n}\n";
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), "--", "--release", "two words", "--", ""])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let said = normalise(&String::from_utf8_lossy(&out.stdout));
    assert_eq!(said, "[--release]\n[two words]\n[--]\n[]");
}

/// `dz test` finds `#[test]` functions, runs each one, and reports (spec §19 M14).
///
/// Also asserts the half that is easy to lose: a **normal build leaves the tests out**.
/// `every_program_produces_its_expected_output` covers the other side of it — running the
/// same project prints only what `main` prints.
#[test]
fn dz_test_runs_the_projects_tests() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("tests", "dz_test_fixture");

    let out = Command::new(dz())
        .args(["test", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "dz test failed\n{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("running 3 tests"), "{stdout}");
    assert!(stdout.contains("ok    tests::addition_works"), "{stdout}");
    assert!(stdout.contains("3 passed"), "{stdout}");

    // A filter selects by substring.
    let filtered = Command::new(dz())
        .args(["test", dir.to_str().unwrap(), "commutes"])
        .output()
        .expect("failed to run dz");
    let text = String::from_utf8_lossy(&filtered.stdout);
    assert!(text.contains("running 1 test"), "{text}");
    assert!(text.contains("addition_commutes"), "{text}");

    // The program build must not carry them: `addition_works` exists only in the test
    // binary, and linking tests into a shipped program is exactly the mistake to catch.
    let cpp =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(cpp.status.success(), "{}", String::from_utf8_lossy(&cpp.stderr));
    let generated = std::fs::read_to_string(dir.join("build/c/tests.c")).unwrap();
    assert!(
        !generated.contains("addition_works"),
        "a normal build must not contain the tests:\n{generated}"
    );
}

/// A test that panics is reported as a failure, by name, with its own message — and the
/// tests after it still run, which is the reason each one gets its own process.
#[test]
fn a_failing_test_is_reported_and_does_not_stop_the_rest() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let source = "#[test]\nfn passes() {}\n\n\
                  #[test]\nfn fails() {\n    panic!(\"deliberately broken\")\n}\n\n\
                  #[test]\nfn also_passes() {}\n\non start() {}\n";
    let dir = scratch(
        "dz_test_failing",
        "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        source,
    );
    let out = Command::new(dz())
        .args(["test", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    let stdout = String::from_utf8_lossy(&out.stdout);

    assert!(!out.status.success(), "a failing test must fail the run\n{stdout}");
    assert!(stdout.contains("FAIL  failing::fails"), "{stdout}");
    assert!(stdout.contains("deliberately broken"), "the panic message is the report\n{stdout}");
    // The point of one process per test: what follows a failure still runs.
    assert!(stdout.contains("ok    failing::also_passes"), "{stdout}");
    assert!(stdout.contains("2 passed, 1 failed"), "{stdout}");
}

/// `dz bench` times `#[bench]` functions and reports ns/iter (spec §19 M15).
///
/// The comparison suite itself is not asserted on — a number from one machine is not a
/// fact about the language — but the machinery is: benchmarks are found, timed, and
/// excluded from the program, and the two halves of each pair agree on what they compute,
/// which is what makes comparing them meaningful at all.
#[test]
fn dz_bench_times_the_projects_benchmarks() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let source = "fn work(n: i32) -> i32 {\n    let mut t = 0\n    let mut i = 0\n    \
                  while i < n {\n        t += i\n        i += 1\n    }\n    return t\n}\n\n\
                  #[bench]\nfn adding() {\n    blackbox(work(blackbox(64)))\n}\n\n\
                  on start() {\n    println!(\"{}\", work(4))\n}\n";
    let dir =
        scratch("dz_bench_smoke", "[module]\nname = \"b\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n", source);
    let out = Command::new(dz())
        .args(["bench", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success(),
        "dz bench failed\n{stdout}{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(stdout.contains("running 1 benchmark"), "{stdout}");
    assert!(stdout.contains("b::adding"), "{stdout}");
    assert!(stdout.contains("ns/iter"), "a benchmark reports a time\n{stdout}");

    // The program build carries neither the benchmark nor `blackbox`'s work.
    let cpp =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(cpp.status.success(), "{}", String::from_utf8_lossy(&cpp.stderr));
    let generated = std::fs::read_to_string(dir.join("build/c/b.c")).unwrap();
    assert!(!generated.contains("adding"), "a normal build must not contain benchmarks");
}

/// `--timings` names every phase a build ran, each with a time, then the total, all on
/// standard error, so a program's own output on standard output is unchanged.
/// `tools/bench_programs.py` reads these lines, so the names are pinned here.
#[test]
fn timings_name_every_phase_on_standard_error() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("hello", "dz_timings");
    let out = Command::new(dz())
        .args(["run", "--timings", "--backend", "c", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr).replace("\r\n", "\n");
    let phases: Vec<&str> = stderr
        .lines()
        .skip_while(|l| *l != "timings:")
        .skip(1)
        .map(|l| {
            let l = l.trim();
            assert!(l.ends_with(" ms"), "not a timing: {l:?}");
            l.trim_end_matches(" ms").rsplit_once(' ').unwrap().0.trim()
        })
        // "CMake builds" is shown only when finding there is nothing to build took a
        // millisecond or more, which a loaded CI runner can take for `hello`: whether it
        // appears depends on the host, so the test accepts it in its place and no more.
        .filter(|p| *p != "CMake builds")
        .collect();
    if let Some(i) = stderr.find("CMake builds") {
        let headers = stderr.find("C and C++ headers").unwrap_or(0);
        assert!(i > stderr.find("manifests").unwrap() && i < headers, "{stderr}");
    }
    let expected = [
        "manifests",
        "C and C++ headers",
        "lex and parse",
        "#if and macros",
        "resolve names",
        "type check",
        // Before ownership: what placement decided is part of choosing which modules
        // ownership runs for (T-0198).
        "placement",
        "ownership",
        "instantiate generics",
        "emit C",
        "C libraries",
        "C compiler",
        "link",
        // Recording what the build read, so the next one can be skipped if nothing changed
        // (T-0192).
        "build stamp",
        "total",
    ];
    assert_eq!(phases, expected, "{stderr}");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(!stdout.contains("timings"), "timings leaked onto standard output: {stdout}");
}

#[test]
fn a_project_without_main_is_reported() {
    let dir = std::env::temp_dir().join("dz_m4_nomain");
    let _ = std::fs::create_dir_all(dir.join("src"));
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"n\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/a.dz"), "fn helper() -> i32 {\n    return 1\n}\n").unwrap();

    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("DZ0802"), "expected DZ0802:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program that dies of a fault says so, with what it had printed, in `dz run` and in
/// `dz test`; both said nothing, or `FAIL` alone (T-0856).
#[test]
fn a_crash_is_said() {
    let dir = scratch(
        "dz_crash",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n",
        "fn poke() -> i32 {\n    unsafe {\n        let p: ^i32 = 16 as usize as ^i32\n        \
         return p^\n    }\n}\n\non start() {\n    println!(\"before\")\n    \
         println!(\"{}\", poke())\n}\n\n#[test]\nfn t() {\n    assert(poke() == 3)\n}\n",
    );
    let what = if cfg!(windows) { "access violation" } else { "(signal 1" };
    let run = |cmd: &str| {
        let out = Command::new(dz()).args([cmd, dir.to_str().unwrap()]).output().unwrap();
        let text = |b: &[u8]| String::from_utf8_lossy(b).into_owned();
        (out.status.code(), text(&out.stdout), text(&out.stderr))
    };
    let (code, stdout, stderr) = run("run");
    assert!(stderr.contains("the program crashed: ") && stderr.contains(what), "{stderr}");
    assert_eq!(normalise(&stdout), "before");
    // As a shell has it: 128 and the signal, a segmentation fault or macOS's bus error.
    assert!(if cfg!(windows) { code == Some(1) } else { matches!(code, Some(138 | 139)) });
    let (_, stdout, _) = run("test");
    assert!(stdout.contains("crashed: ") && stdout.contains(what), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `io::flush` sends out what `println!` holds (spec §14.4, D-0233). Into a pipe, C keeps it
/// until its buffer is full or the program ends, so the line is read while the program still
/// waits for a file this test makes only once it has it. What `eprintln!` writes needs no call,
/// though Windows' C keeps it as it does the other (T-1655).
#[test]
fn io_flush_sends_out_what_was_printed() {
    use std::io::BufRead;

    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_flush",
        "[module]\nname = \"flushes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        concat!(
            "on start() {\n    eprintln!(\"said\")\n    println!(\"first\")\n    print!(\"sec\")\n",
            "    println!(\"ond\")\n",
            "    io::flush()\n    let args = Process::args()\n    let go = Path(args[1])\n",
            "    for _ in 0..6000 {\n        if go.exists() { break }\n",
            "        Time::sleep(Duration::from_millis(10))\n    }\n    println!(\"last\")\n}\n"
        ),
    );
    let built = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().expect("run dz");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let exe = dir.join("build/c/bin").join(if cfg!(windows) { "flushes.exe" } else { "flushes" });
    let go = dir.join("go");
    let mut child = Command::new(&exe)
        .arg(&go)
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run the program");
    fn read(from: impl std::io::Read + Send + 'static) -> std::sync::mpsc::Receiver<String> {
        let (send, lines) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            for line in std::io::BufReader::new(from).lines().map_while(Result::ok) {
                let _ = send.send(line);
            }
        });
        lines
    }
    let lines = read(child.stdout.take().unwrap());
    let errors = read(child.stderr.take().unwrap());
    let wait = std::time::Duration::from_secs(30);
    let early: Vec<_> = (0..2).map(|_| lines.recv_timeout(wait).ok()).collect();
    let said = errors.recv_timeout(std::time::Duration::from_secs(5)).ok();
    std::fs::write(&go, "").unwrap();
    assert!(child.wait().unwrap().success());
    assert_eq!(said.as_deref(), Some("said"));
    assert_eq!(early, [Some("first".to_owned()), Some("second".to_owned())]);
    assert_eq!(lines.iter().collect::<Vec<_>>(), ["last"]);
    let _ = std::fs::remove_dir_all(&dir);
}
