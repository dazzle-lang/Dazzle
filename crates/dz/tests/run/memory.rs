//! Regions, what leaves them, and freed memory caught by a sanitizer or by tracking.

use super::*;

/// Scope regions (spec §14.6, T-0117) change where memory comes from and nothing else, so
/// every program here prints its `expected.txt` with them off too (`DZ_REGIONS=0`, every
/// value on the heap), and that C is warning-clean on every compiler present (invariant
/// 7). The default build, regions on, is what the other tests here run (T-0152). The switch
/// is set here rather than inherited, so the test means the same everywhere; each program
/// is a copy, so it does not race the run test building the same directory.
#[test]
fn regions_change_nothing() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let compilers = warning_compilers();
    let found = projects();
    parallel::for_each(&found, |(name, dir)| {
        if needs_cmake(dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            return;
        }
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let copy = copy_fixture(name, &format!("dz_heap_{name}"));
        let out = Command::new(dz())
            .args(["run", copy.to_str().unwrap()])
            .env("DZ_REGIONS", "0")
            .output()
            .expect("failed to run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        match expected.strip_prefix("panic!\n") {
            Some(body) => {
                assert!(!out.status.success(), "{name}: expected a panic with regions off");
                for line in body.lines() {
                    assert!(
                        stderr.contains(line.trim()) || stdout.contains(line.trim()),
                        "{name}: expected {line:?} with regions off\nstdout:\n{stdout}\nstderr:\n{stderr}"
                    );
                }
            }
            None => {
                assert!(out.status.success(), "{name}: dz run failed with regions off\n{stderr}");
                assert_eq!(stdout, expected, "{name}: stdout differs with regions off");
            }
        }
        if WARNING_CLEAN.contains(&name.as_str()) {
            for cc in &compilers {
                assert_c_warning_clean(cc, &copy.join("build/c"));
            }
        }
        let _ = std::fs::remove_dir_all(&copy);
    });
}

/// Regions where a thread cannot reserve its region stack (T-0476, D-0156): a
/// process whose address space is capped, as a 32-bit one's is or Valgrind's, takes its
/// regions' chunks from the heap and prints what it prints uncapped. Linux only, where a
/// shell's `ulimit -v` caps a process's address space (`RLIMIT_AS`); 4 GiB is under a
/// stack's 16 and over what these programs use.
#[cfg(target_os = "linux")]
#[test]
fn regions_run_without_their_stack() {
    const PROGRAMS: &[&str] = &[
        "regions",
        "region_reuse",
        "region_large_reuse",
        "large_growth",
        "hash_map_churn",
        "threads",
        "workers",
        "foreign_thread_regions",
    ];
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let found: Vec<(String, PathBuf)> =
        projects().into_iter().filter(|(name, _)| PROGRAMS.contains(&name.as_str())).collect();
    assert_eq!(found.len(), PROGRAMS.len(), "a program this test names is gone: {found:?}");
    parallel::for_each(&found, |(name, dir)| {
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let copy = copy_fixture(name, &format!("dz_nostack_{name}"));
        let built = Command::new(dz()).args(["build", copy.to_str().unwrap()]).output().unwrap();
        assert!(
            built.status.success(),
            "{name}: dz build failed\n{}",
            String::from_utf8_lossy(&built.stderr)
        );
        let exe = copy.join("build/c/bin").join(name);
        let out = Command::new("sh")
            .arg("-c")
            .arg("ulimit -v 4194304 && exec \"$0\"")
            .arg(&exe)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: failed with its address space capped\n{stderr}");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        assert_eq!(stdout, expected, "{name}: stdout differs with its address space capped");
        let _ = std::fs::remove_dir_all(&copy);
    });
}

/// Regions that fill their stack (D-0156, T-0883): the rest of what they hold is the heap's, a region
/// opened there too, and the stack is used again once they end. A stack is 16 GiB of address space, so
/// it is made 4 MiB in the C of the program, where the constant is one function.
#[test]
fn regions_run_past_the_end_of_their_stack() {
    let gnu = |cc: &String| !cc.contains("tcc") && !cc.to_lowercase().ends_with("cl");
    let Some(cc) = c_compiler().filter(gnu) else {
        eprintln!("skipping: no clang or GCC available");
        return;
    };
    let copy = copy_fixture("region_stack_filled", "dz_stack_filled");
    let made = Command::new(dz()).arg("c").arg(&copy).output().unwrap();
    assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
    let c = copy.join("build/c");
    let at = c.join("std.inst.c");
    let text = std::fs::read_to_string(&at).unwrap();
    let full = "UINT64_C(17179869184)";
    assert_eq!(text.matches(full).count(), 1, "`SCOPE_STACK` is not where it was");
    std::fs::write(&at, text.replace(full, "UINT64_C(4194304)")).unwrap();
    // A program that never asks for more would pass whatever is done when it is full.
    let std_c = c.join("std.c");
    let text = std::fs::read_to_string(&std_c).unwrap();
    let past = "> std__SCOPE_STACK()) {";
    assert!(text.contains(past), "`commit_to` does not ask whether the stack is full");
    let told = format!("{past} extern int dz_was_full; dz_was_full = 1;");
    std::fs::write(&std_c, text.replacen(past, &told, 1)).unwrap();
    std::fs::write(
        c.join("full.c"),
        "#include <stdio.h>\n#include <stdlib.h>\nint dz_was_full;\n\
         static void say(void) { fprintf(stderr, \"full: %d\\n\", dz_was_full); }\n\
         __attribute__((constructor)) static void start(void) { atexit(say); }\n",
    )
    .unwrap();
    let sources = std::fs::read_dir(&c).unwrap().map(|e| e.unwrap().path());
    let sources: Vec<PathBuf> =
        sources.filter(|p| p.extension().is_some_and(|e| e == "c")).collect();
    let exe = copy.join("filled.exe");
    let built = Command::new(&cc)
        .args(["-std=c11", "-O1", "-w", "-fno-strict-aliasing", "-o"])
        .arg(&exe)
        .args(&sources)
        .args(if cfg!(windows) { &[][..] } else { &["-lm", "-pthread"] })
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && stderr.contains("full: 1"), "{}: {stderr}", out.status);
    let expected = std::fs::read_to_string(copy.join("expected.txt")).unwrap();
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), normalise(&expected));
    let _ = std::fs::remove_dir_all(&copy);
}

/// Runs the release build of the project in `dir` `times` over: each ends with code `code`, however
/// its threads run on.
fn ends_every_time(dir: &Path, name: &str, times: usize, code: i32) {
    let built = Command::new(dz()).args(["build", "--release"]).arg(dir).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let exe = dir.join("build/c/bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    for run in 0..times {
        let out = Command::new(&exe).output().unwrap();
        assert_eq!(out.status.code(), Some(code), "{name}, run {run}: {}", out.status);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// A program ends with its code though its threads run on, whichever ends it (T-1513). On Windows it
/// crashed now and then, in a quarter of the runs where many threads print as `main` returns, so
/// each is run many times.
#[test]
fn a_program_ends_with_its_code_beside_threads_that_run_on() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = |name: &str| {
        format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = {{ open = true }}\n\n[build]\noutput = \"executable\"\n"
        )
    };
    let prints = "fn prints() {\n    loop {\n        println!(\"a thread that runs on\")\n        \
                  Time::sleep(Duration::from_millis(1))\n    }\n}\n\non start() {\n    for _ in 0..100 {\n        \
                  let _t = spawn(prints)\n    }\n    Time::sleep(Duration::from_millis(40))\n";
    for (name, end, code) in [
        ("returned_beside_threads", "}\n", 0),
        ("exited_beside_threads", "    Process::exit(7)\n}\n", 7),
    ] {
        let dir = scratch(&format!("dz_{name}"), &manifest(name), &format!("{prints}{end}"));
        ends_every_time(&dir, name, 30, code);
    }
    let many = copy_fixture("exit_on_many_threads", "dz_exit_on_many_threads");
    ends_every_time(&many, "exit_on_many_threads", 30, 0);

    // What was printed is there, though the threads end as `main` returns: on Windows, 11 runs in 413
    // had none of it (T-1607).
    let name = "ended_beside_threads";
    let main = "static READY: Atomic<i32> = Atomic<i32>(0)\n\nfn ends() {\n    READY.add(1)\n    \
                while READY.load() <= 16 {\n    }\n}\n\non start() {\n    println!(\"printed\")\n    \
                for _ in 0..16 {\n        let _t = spawn(ends)\n    }\n    \
                while READY.load() < 16 {\n        Time::sleep(Duration::from_millis(1))\n    }\n    \
                READY.add(1)\n}\n";
    let dir = scratch(&format!("dz_{name}"), &manifest(name), main);
    let built = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let exe = dir.join("build/c/bin").join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let runs: Vec<u32> = (0..200).collect();
    parallel::for_each(&runs, |run| {
        let out = Command::new(&exe).output().unwrap();
        let said = normalise(&String::from_utf8_lossy(&out.stdout));
        assert_eq!((out.status.code(), &*said), (Some(0), "printed"), "run {run}");
    });
    let _ = std::fs::remove_dir_all(dir);
}

/// A container asked for more than an allocation holds panics at the line that asked (spec
/// §14.4, T-0788), where it got a small block and wrote past it. A program panics once, so
/// `tests/run/capacity_overflow` runs one request for each name it is given, and each is
/// written beside its line as `// case: name`.
#[test]
fn a_container_asked_for_too_much_panics_at_the_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let copy = copy_fixture("capacity_overflow", "dz_capacity_overflow");
    let built = Command::new(dz()).args(["build", copy.to_str().unwrap()]).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let name = format!("capacity_overflow{}", std::env::consts::EXE_SUFFIX);
    let exe = copy.join("build/c/bin").join(name);
    let source = std::fs::read_to_string(copy.join("src/main.dz")).unwrap();
    let cases: Vec<(usize, String)> = source
        .lines()
        .enumerate()
        .filter_map(|(i, l)| Some((i + 1, l.split_once("// case: ")?.1.trim().to_owned())))
        .collect();
    assert!(cases.len() > 30, "the cases are read from the source: {cases:?}");
    parallel::for_each(&cases, |(line, case)| {
        let out = Command::new(&exe).arg(case).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{case}: expected a panic\n{stderr}");
        assert!(stderr.contains("panic: capacity overflow"), "{case}: {stderr}");
        assert!(stderr.contains(&format!("main.dz:{line}:")), "{case}, line {line}: {stderr}");
    });
    let _ = std::fs::remove_dir_all(&copy);
}

/// Every program here, built with clang under AddressSanitizer and UBSan, regions on and
/// off, prints its `expected.txt` and draws no report (T-0132, D-0094). The checker's
/// promise is that safe code reaches no undefined behaviour (spec §1.1); this is the
/// evidence, and a wrong placement especially is a use after free that may still print
/// the right answer. Ignored by default, since it needs clang with the sanitizer runtimes
/// and doubles the run corpus's time: CI's `sanitizers` job runs it with `--ignored`.
///
/// The checking build (T-0370) is on, so a read of a region's memory after it ended, or of a
/// container's room after it shrank, is a report too. `region_arena` overwrites a region's
/// chunk once it is given back, which the check stops by design: it must run clean with the
/// check, and print its `expected.txt` without it.
#[test]
#[ignore]
fn every_program_is_clean_under_sanitizers() {
    const PRINTS_REUSE: &[&str] = &["region_arena"];
    let found = projects();
    let runs: Vec<(String, &str)> =
        found.iter().flat_map(|(name, _)| [(name.clone(), "1"), (name.clone(), "0")]).collect();
    parallel::for_each(&runs, |(name, regions)| {
        let dir = run_dir(name);
        if needs_cmake(&dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            return;
        }
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let copy = copy_fixture(name, &format!("dz_san_{name}_{regions}"));
        let what = format!("{name} (regions {})", if *regions == "1" { "on" } else { "off" });
        let checked = !PRINTS_REUSE.contains(&name.as_str());
        if !checked {
            let out = sanitized_run(&what, &copy, regions, true);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{what}: dz run failed under the check\n{stderr}");
        }
        let out = sanitized_run(&what, &copy, regions, checked);
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        match expected.strip_prefix("panic!\n") {
            Some(body) => {
                assert!(!out.status.success(), "{what}: expected a panic\n{stderr}");
                for line in body.lines() {
                    assert!(
                        stderr.contains(line.trim()) || stdout.contains(line.trim()),
                        "{what}: expected {line:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                    );
                }
            }
            None => {
                assert!(out.status.success(), "{what}: dz run failed\n{stderr}");
                assert_eq!(stdout, expected, "{what}: stdout differs");
            }
        }
        let _ = std::fs::remove_dir_all(&copy);
    });
}

/// The examples that open no window or audio device, under the same sanitizers (T-0132).
/// They have no `expected.txt`: running to the end without a report is the test. Each runs
/// in its own folder, where `stb` writes the `render.png` it is ignored for.
#[test]
#[ignore]
fn headless_examples_are_clean_under_sanitizers() {
    for name in ["ownership", "stb"] {
        let dir = repo_root().join("examples").join(name);
        for regions in ["1", "0"] {
            let what = format!("examples/{name} (regions {regions})");
            let out = sanitized_run(&what, &dir, regions, true);
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{what}: dz run failed\n{stderr}");
        }
    }
}

/// The checking build (T-0370): under AddressSanitizer a region never hands out memory twice
/// and a container poisons the room it gave up, so a read of memory Dazzle released without
/// freeing it draws a report. Each program keeps an element's address past the point its
/// memory is released, through a raw pointer the ties check does not follow, and reads it:
/// a region's list after the region ends, a list's element after `clear()`, a long string's
/// text after `truncate`. Built again with `-DDZ_CHECK_MEMORY=0`, each runs clean, reading
/// the old bytes, which is what the sanitizers alone saw before. Ignored as the other
/// sanitizer tests are: CI's `sanitizers` job runs it.
#[test]
#[ignore]
fn released_memory_is_caught_under_sanitizers() {
    let manifest = "[module]\nname = \"released\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let cases = [
        (
            "region",
            "heap-use-after-free",
            "\
on start() {
    let mut kept: usize = 0
    {
        let mut xs = List<i64>()
        xs.push(41)
        let p: ^i64 = &xs[0]
        kept = p as usize
        println!(\"{}\", xs.len())
    }
    println!(\"{}\", unsafe { (kept as ^i64)[0] })
}
",
        ),
        (
            "list_clear",
            "use-after-poison",
            "\
on start() {
    let mut xs = List<i64>()
    xs.push(41)
    xs.push(42)
    let p: ^i64 = &xs[1]
    let kept = p as usize
    xs.clear()
    println!(\"{} {}\", xs.len(), unsafe { (kept as ^i64)[0] })
}
",
        ),
        (
            "string_truncate",
            "use-after-poison",
            "\
on start() {
    let mut s = String(\"a text long enough for the heap\")
    let p: ^u8 = &(s.as_str() as &[]u8)[20]
    let kept = p as usize
    s.truncate(5)
    println!(\"{} {}\", s, unsafe { (kept as ^u8)[0] })
}
",
        ),
    ];
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let flags = &asan_flags(&cc);
    for (name, report, source) in cases {
        let dir = scratch(&format!("dz_released_{name}"), manifest, source);
        for checking in [true, false] {
            let flags =
                if checking { flags.to_owned() } else { format!("{flags} -DDZ_CHECK_MEMORY=0") };
            let out = Command::new(dz())
                .args(["run", dir.to_str().unwrap()])
                .current_dir(&dir)
                .env("DZ_CC", &cc)
                .env("DZ_CFLAGS", &flags)
                .env("DZ_REGIONS", "1")
                .env("ASAN_OPTIONS", "detect_leaks=0")
                .output()
                .expect("failed to run dz");
            let stderr = String::from_utf8_lossy(&out.stderr);
            if checking {
                assert!(!out.status.success(), "{name}: ran to the end under the check\n{stderr}");
                assert!(
                    stderr.contains(&format!("AddressSanitizer: {report}")),
                    "{name}: expected a {report} report\n{stderr}"
                );
            } else {
                assert!(out.status.success(), "{name}: failed without the check\n{stderr}");
                assert!(!stderr.contains("AddressSanitizer"), "{name}: reported\n{stderr}");
            }
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Bytes a correct program never reads again, a union's old payload after it changes
/// variant and a moved-from local's, read through a raw pointer the ties check does not
/// follow (T-0371). The checking build and memory tracking fill them with `0xDD`, so each read
/// prints 221; a regular build leaves them as they were.
const STALE_BYTES_SRC: &str = "\
union Shape {
    Circle { radius: u64 }
    Dot {}
}

on start() {
    let mut s = Shape::Circle{ radius: 7 }
    let mut payload: usize = 0
    switch s {
        case Circle(&c) {
            let p: ^u64 = &c.radius
            payload = p as usize
        }
        case Dot {}
    }
    s = Shape::Dot{}
    println!(\"{}\", unsafe { (payload as ^u8)[0] })

    let mut names = List<String>()
    let name = String::from(\"a text long enough for the heap\")
    let p: ^String = &name
    let moved = p as usize
    names.push(name)
    println!(\"{}\", unsafe { (moved as ^u8)[0] })
    println!(\"{}\", names[0])
}
";

/// [`STALE_BYTES_SRC`] under `--track-memory`, with any C compiler.
#[test]
fn stale_bytes_read_as_0xdd_under_memory_tracking() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"stale\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_stale_tracked", manifest, STALE_BYTES_SRC);
    let out = Command::new(dz())
        .args(["run", "--track-memory", dir.to_str().unwrap()])
        .current_dir(&dir)
        .env("DZ_REGIONS", "1")
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "failed under memory tracking\n{stderr}");
    assert_eq!(
        normalise(&String::from_utf8_lossy(&out.stdout)),
        "221\n221\na text long enough for the heap",
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// [`STALE_BYTES_SRC`] in the checking build, under the sanitizers, and built again with
/// `-DDZ_CHECK_MEMORY=0`, which leaves the bytes alone. No report either way: a whole copy
/// of a union reads the old payload's bytes too, so they are overwritten, not poisoned.
/// Ignored as the other sanitizer tests are: CI's `sanitizers` job runs it.
#[test]
#[ignore]
fn stale_bytes_read_as_0xdd_under_sanitizers() {
    let manifest = "[module]\nname = \"stale\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_stale_checked", manifest, STALE_BYTES_SRC);
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let flags = &asan_flags(&cc);
    for checking in [true, false] {
        let flags =
            if checking { flags.to_owned() } else { format!("{flags} -DDZ_CHECK_MEMORY=0") };
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap()])
            .current_dir(&dir)
            .env("DZ_CC", &cc)
            .env("DZ_CFLAGS", &flags)
            .env("DZ_REGIONS", "1")
            .env("ASAN_OPTIONS", "detect_leaks=0")
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "checking {checking}: failed\n{stderr}");
        assert!(!stderr.contains("Sanitizer"), "checking {checking}: reported\n{stderr}");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        if checking {
            assert_eq!(stdout, "221\n221\na text long enough for the heap");
        } else {
            assert!(!stdout.starts_with("221\n221"), "the bytes were filled unchecked");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every program here that starts a thread, built under ThreadSanitizer with clang or gcc
/// (`DZ_CC`), prints its `expected.txt` and draws no report: regions on, off, and with the
/// memory tracker, whose lock is what T-0038 added (T-0248). The other half of the evidence
/// [`every_program_is_clean_under_sanitizers`] gives: that safe code has no data race either
/// (spec §1.1, §22). Ignored by default, since it needs the ThreadSanitizer runtime; CI's
/// `tsan` job runs it with `--ignored`, once with each compiler.
#[test]
#[ignore]
fn threaded_programs_are_clean_under_thread_sanitizer() {
    let threaded: Vec<String> =
        projects().into_iter().filter(|(_, dir)| starts_threads(dir)).map(|(n, _)| n).collect();
    // A guard on the selection itself: a renamed keyword would otherwise run nothing.
    assert!(threaded.len() >= 6, "too few programs start threads: {threaded:?}");
    let runs: Vec<(String, &str, bool)> = threaded
        .iter()
        .flat_map(|n| [(n.clone(), "1", false), (n.clone(), "0", false), (n.clone(), "1", true)])
        .collect();
    parallel::for_each(&runs, |(name, regions, tracked)| {
        let dir = run_dir(name);
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let tag = if *tracked { "tracked" } else { regions };
        let copy = copy_fixture(name, &format!("dz_tsan_{name}_{tag}"));
        let what = format!("{name} (regions {regions}{})", if *tracked { ", tracked" } else { "" });
        let out = thread_sanitized_run(&what, &copy, regions, *tracked);
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr);
        // A program whose `expected.txt` starts `panic!` panics on purpose, as
        // `every_program_produces_its_expected_output` reads it: a panic on another thread
        // must still race with nothing (`hazards_panic_parallel`).
        if let Some(lines) = expected.strip_prefix("panic!\n") {
            assert!(!out.status.success(), "{what}: expected a panic\n{stderr}");
            for line in lines.lines().filter(|l| !l.trim().is_empty()) {
                assert!(
                    stderr.contains(line.trim()) || stdout.contains(line.trim()),
                    "{what}: expected {line:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
        } else {
            assert!(out.status.success(), "{what}: dz run failed\n{stderr}");
            assert_eq!(stdout, expected, "{what}: stdout differs");
        }
        let _ = std::fs::remove_dir_all(&copy);
    });
    // `ecs` runs its systems in parallel, M19's proof, and opens no window.
    let ecs = repo_root().join("examples").join("ecs");
    for regions in ["1", "0"] {
        let what = format!("examples/ecs (regions {regions})");
        let out = thread_sanitized_run(&what, &ecs, regions, false);
        assert!(
            out.status.success(),
            "{what}: dz run failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

/// Whether a project's sources start a thread or synchronise between threads: a `parallel`
/// block or loop, a `spawn`, a `Mutex` or an atomic.
fn starts_threads(dir: &Path) -> bool {
    fn walk(dir: &Path, found: &mut bool) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, found);
            } else if path.extension().is_some_and(|x| x == "dz") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                *found |=
                    ["parallel", "spawn(", "Mutex<", "Atomic<"].iter().any(|w| text.contains(w));
            }
        }
    }
    let mut found = false;
    walk(&dir.join("src"), &mut found);
    found
}

/// `dz run` on `dir` under ThreadSanitizer with `DZ_CC` (clang by default), failing on any
/// report; `regions` is `DZ_REGIONS`, and `tracked` adds `--track-memory`.
fn thread_sanitized_run(
    what: &str,
    dir: &Path,
    regions: &str,
    tracked: bool,
) -> std::process::Output {
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let mut args = vec!["run"];
    if tracked {
        args.push("--track-memory");
    }
    let out = Command::new(dz())
        .args(&args)
        .arg(dir)
        .current_dir(dir)
        .env("DZ_CC", &cc)
        .env("DZ_CFLAGS", "-fsanitize=thread -fno-omit-frame-pointer -g -O1")
        .env("DZ_REGIONS", regions)
        .env("TSAN_OPTIONS", "halt_on_error=1 second_deadlock_stack=1")
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("ThreadSanitizer"), "{what}: ThreadSanitizer reported\n{stderr}");
    out
}

/// The ties check against the sanitizers on programs no one wrote by hand (T-0134): a fixed
/// seed of `tools/fuzz_ties.py`, so a change to the checker that accepts a program reaching
/// freed memory, of a shape the generator writes, fails here. A fixed seed rather than a new
/// one each run, so a failure belongs to the change that caused it; more seeds are run by
/// hand. Needs Python 3, and a debug `dz`, which `cargo test` builds.
#[test]
#[ignore]
fn ties_fuzzer_finds_no_hole_under_sanitizers() {
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let work = repo_root().join("target").join("fuzz_ties_ci");
    let out = Command::new("python3")
        .arg(repo_root().join("tools").join("fuzz_ties.py"))
        .args(["--cases", "200", "--batch", "100", "--seed", "1", "--cc", &cc, "--dz", dz()])
        .arg("--work")
        .arg(&work)
        .output()
        .expect("failed to run python3 tools/fuzz_ties.py");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the ties fuzzer found a hole\n{stdout}\n{stderr}");
}

/// The threads checks against ThreadSanitizer on programs no one wrote by hand (T-0277): a
/// fixed seed of `tools/fuzz_parallel.py`, whose cases write a list on other threads while
/// reading a place that may be the same one, so a change to §22's checks that accepts a data
/// race, of a shape the generator writes, fails here. CI's `tsan` job runs it with
/// `--ignored`, once with each compiler; more seeds are run by hand.
#[test]
#[ignore]
fn parallel_fuzzer_finds_no_race_under_thread_sanitizer() {
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let work = repo_root().join("target").join(format!("fuzz_parallel_ci_{cc}"));
    let out = Command::new("python3")
        .arg(repo_root().join("tools").join("fuzz_parallel.py"))
        .args(["--cases", "200", "--batch", "200", "--seed", "1", "--cc", &cc, "--dz", dz()])
        .arg("--work")
        .arg(&work)
        .output()
        .expect("failed to run python3 tools/fuzz_parallel.py");
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the parallel fuzzer found a race\n{stdout}\n{stderr}");
}

/// `dz run` on `dir` with clang (or `DZ_CC`) under AddressSanitizer and UBSan, failing
/// on any report. `regions` is `DZ_REGIONS`: "1" for scope regions, "0" for the heap only.
/// The checking build (T-0370) is on, as it is in every build under AddressSanitizer;
/// `checking: false` turns it off.
/// The flags every AddressSanitizer and UBSan build here is made with. Line tables, not full
/// debug information: a report needs only a frame's file and line, and full `-g` together
/// with `-fno-sanitize-recover` made clang take 7.7 GB on one program's C once each function
/// kept its debug build's stack frame (T-0577), which ran CI's runner out of memory four
/// programs at a time. GCC spells it `-g1`.
fn asan_flags(cc: &str) -> String {
    let gcc = Path::new(cc).file_stem().is_some_and(|s| s.to_string_lossy().contains("gcc"));
    let debug = if gcc { "-g1" } else { "-gline-tables-only" };
    // What CI's sanitizer job gives in `DZ_CFLAGS`, `-Werror` (T-0607), which setting the
    // variable here would otherwise drop.
    let extra = std::env::var("DZ_CFLAGS").unwrap_or_default();
    format!("-fsanitize=address,undefined -fno-sanitize-recover=all -fno-omit-frame-pointer {debug} -O1 {extra}")
        .trim_end()
        .to_owned()
}

fn sanitized_run(what: &str, dir: &Path, regions: &str, checking: bool) -> std::process::Output {
    let cc = std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()).unwrap_or("clang".into());
    let mut flags = asan_flags(&cc);
    if !checking {
        flags.push_str(" -DDZ_CHECK_MEMORY=0");
    }
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap()])
        .current_dir(dir)
        .env("DZ_CC", &cc)
        .env("DZ_CFLAGS", &flags)
        .env("DZ_REGIONS", regions)
        // A leak is not undefined behaviour, and a program that panics leaks by design.
        .env("ASAN_OPTIONS", "detect_leaks=0")
        .env("UBSAN_OPTIONS", "print_stacktrace=1")
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    for report in ["AddressSanitizer", "runtime error:", "UndefinedBehaviorSanitizer"] {
        assert!(!stderr.contains(report), "{what}: the sanitizer reported\n{stderr}");
    }
    out
}

/// `dz placements` prints every site in the project's own files with the editor hover's
/// label, and none of `std`'s; `--format=json` says the same for a program to read
/// (spec §14.6, T-0117). It only analyses, so it needs no C compiler.
#[test]
fn dz_placements_prints_each_site() {
    let dir = run_dir("regions");
    let out = Command::new(dz())
        .args(["placements", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = normalise(&String::from_utf8_lossy(&out.stdout));
    let lines: Vec<&str> = text.lines().collect();
    assert!(lines.iter().all(|l| !l.contains("<std>")), "{text}");
    // A field left at its default is built by List's constructor, where `Store` is placed
    // (spec §6.2, T-0398).
    assert!(
        lines[0].ends_with("src/main.dz:8:16: List<i32>  result: where `Store`'s caller keeps it"),
        "{text}"
    );
    assert!(
        lines[2].ends_with("src/main.dz:14:18: List<i32>  region: `sum_squares`; drop skipped"),
        "{text}"
    );
    assert!(
        lines[3].ends_with("src/main.dz:27:18: List<i32>  result: where `evens`'s caller keeps it"),
        "{text}"
    );
    assert!(
        lines[10].ends_with("src/main.dz:82:22: String::from  home: where `store.names` lives"),
        "{text}"
    );
    assert_eq!(
        lines.last().copied(),
        Some("113 allocations, 78 in a region, 4 in a lent container's home"),
        "{text}"
    );

    let out = Command::new(dz())
        .args(["placements", "--format=json", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let doc: serde_json::Value = serde_json::from_slice(&out.stdout).expect("JSON on stdout");
    let sites = doc["sites"].as_array().unwrap();
    assert_eq!(sites.len(), 113);
    assert_eq!(sites[2]["placement"], "region");
    assert_eq!(sites[2]["scope"], "`sum_squares`");
    assert_eq!(sites[2]["line"], 14);
    // Its region frees the list whole, so its drop is skipped (T-0118).
    assert_eq!(sites[2]["drop_skipped"], true);
    assert_eq!(sites[3]["placement"], "result");
    assert_eq!(sites[3]["function"], "`evens`");
    // Built in the home of a container the function was lent (D-0097).
    assert_eq!(sites[10]["placement"], "home");
    assert_eq!(sites[10]["container"], "store.names");
    assert_eq!(sites[10]["label"], "home: where `store.names` lives");
    assert_eq!(sites[10]["drop_skipped"], false);
    let why = "handed on by `names.append` from `other`";
    let heap = sites.iter().find(|s| s["why"] == why).expect("a heap site");
    assert_eq!(heap["placement"], "heap");
    assert_eq!(heap["label"], format!("heap: {why}"));
    assert!(heap["at"]["line"].is_u64(), "a heap decision says where: {heap}");
}

/// `dz placements --heap` lists only what costs more than a region, the heap and a shared
/// region, each with why, and the line of the use that decided it where that is another
/// line; then how many of all the allocations those are (T-0548).
#[test]
fn dz_placements_heap_lists_only_what_leaves_a_region() {
    let placements = |dir: &std::path::Path, json: bool| {
        let mut cmd = Command::new(dz());
        cmd.args(["placements", "--heap"]);
        if json {
            cmd.arg("--format=json");
        }
        let out = cmd.arg(dir).output().expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    let text = placements(&run_dir("regions"), false);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 5, "{text}");
    // A call through a function value is named in words, not quoted as if it were code.
    assert!(lines[0].ends_with("heap: passed to a function value"), "{text}");
    // Decided by `names.append`, three lines below the string it hands on.
    assert!(
        lines[1].ends_with(
            "src/main.dz:429:16: String::from  heap: handed on by `names.append` from `other` (line 432)"
        ),
        "{text}"
    );
    assert_eq!(lines[4], "113 allocations: 4 on the heap, 0 in a shared region", "{text}");

    let doc: serde_json::Value =
        serde_json::from_str(&placements(&run_dir("regions"), true)).expect("JSON on stdout");
    let sites = doc["sites"].as_array().unwrap();
    assert_eq!(sites.len(), 4);
    assert!(sites.iter().all(|s| s["placement"] == "heap"), "{doc}");

    let text = placements(&run_dir("branch_temporaries"), false);
    assert_eq!(text.trim_end(), "17 allocations, none on the heap or in a shared region");
}

/// A container lent `&mut` through a function value keeps what was stored into it in its
/// region, as through a call by name (T-0550): `ecs_frames`' command buffer, lent each pass to
/// systems stored in a list after `apply` handed what it held to the world, stayed off the
/// heap only when called by name. Only the lent form's world leaves a region.
#[test]
fn a_container_lent_through_a_function_value_keeps_its_region() {
    let dir = repo_root().join("tests/bench_programs/ecs_frames");
    let run = |heap: bool| {
        let mut cmd = Command::new(dz());
        cmd.arg("placements");
        if heap {
            cmd.arg("--heap");
        }
        let out = cmd.arg(&dir).output().expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    let heap = run(true);
    let lines: Vec<&str> = heap.lines().collect();
    assert_eq!(lines.len(), 2, "{heap}");
    assert!(
        lines[0].ends_with("World  shared region: `run_lent`, lent to another thread"),
        "{heap}"
    );
    let all = run(false);
    for site in ["World  region: `run_buffered`", "Commands{…}  region: `run_buffered`"] {
        assert!(all.lines().any(|l| l.ends_with(site)), "no `{site}`:\n{all}");
    }
    assert_eq!(all.matches("home: where `cmds` lives").count(), 2, "{all}");
}

/// A value built in a container's home finds it through every part that keeps an allocator,
/// not the first alone (T-0564): `apply` takes `cmds.seen` and `cmds.counts`, which leaves
/// them on the heap, and `snapshot_buffered`'s new lists, "home: where `cmds` lives", read the
/// heap from `cmds.seen` and went there every frame, 420 page faults a frame on Windows, with
/// `Commands` in `run_buffered`'s region. `cmds.gone`, never taken, still says the region.
/// It only generates C, so it needs no C compiler.
#[test]
fn a_home_is_read_through_every_part_of_its_container() {
    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == "build" || n == "rust") {
                continue;
            }
            if p.is_dir() {
                copy_dir(&p, &to.join(e.file_name()));
            } else {
                std::fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }
    let dir = std::env::temp_dir().join("dz_home_through_parts");
    let _ = std::fs::remove_dir_all(&dir);
    copy_dir(&repo_root().join("tests/bench_programs/ecs_frames"), &dir);
    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/frames.c")).unwrap();
    let head = "\nvoid frames__snapshot_buffered(";
    let start = c
        .match_indices(head)
        .map(|(i, _)| i + 1)
        .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
        .unwrap_or_else(|| panic!("no `{head}`\n{c}"));
    let body = &c[start..start + c[start..].find("\n}\n").unwrap()];
    for part in ["seen", "counts", "gone", "sides"] {
        assert!(body.contains(&format!("->{part}.m_allocator.data != NULL")), "{part}:\n{body}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A value in a generic body has its drop skipped per instance, by the instance's code
/// (T-0147): `gathered<i32>`'s list is in a region and never dropped, and
/// `gathered<String>`'s and `gathered<Noisy>`'s are, since their elements' drops do more
/// than free what is in the region. It only generates C, so it needs no C compiler.
#[test]
fn a_generic_body_skips_a_drop_per_instance() {
    let dir = copy_fixture("region_skipped_drops", "dz_skipped_per_instance");
    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/region_skipped_drops.inst.c")).unwrap();
    let body = |ty: &str| -> &str {
        // The definition, not the prototype.
        let head = format!("\nsize_t region_skipped_drops__gathered__{ty}(");
        let start = c
            .match_indices(&head)
            .map(|(i, _)| i + 1)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .unwrap_or_else(|| panic!("no `{head}`\n{c}"));
        let rest = &c[start..];
        &rest[..rest.find("\n}\n").unwrap()]
    };
    assert!(!body("i32").contains("dz_drop__std_List_1_i32(&tmp)"), "{c}");
    assert!(body("std_String").contains("dz_drop__std_List_1_std_String(&tmp)"), "{c}");
    let noisy = "dz_drop__std_List_1_region_skipped_drops_Noisy(&tmp)";
    assert!(body("region_skipped_drops_Noisy").contains(noisy), "{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[build] regions = false` puts every value on the heap: `dz placements` says so rather
/// than listing decisions the build ignores, and the C++ has no region in it (spec §14.6).
#[test]
fn a_manifest_turns_regions_off() {
    let dir = copy_fixture("regions", "dz_regions_off");
    let manifest = dir.join("dazzle.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        text.replacen(
            "[build]",
            "[build]
regions = false",
            1,
        ),
    )
    .unwrap();

    let out = Command::new(dz())
        .args(["placements", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let text = String::from_utf8_lossy(&out.stdout);
    assert!(text.contains("regions are off"), "{text}");

    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let cpp = std::fs::read_to_string(dir.join("build/c/regions.c")).unwrap();
    assert!(!cpp.contains("ScopeArena"), "regions are off, but the C++ places memory");
}

/// A tracked build overwrites what it frees with `0xDD` (221), so a read through a dangling
/// pointer sees garbage rather than the old value (T-0131): here a region's chunk once the
/// region ends, which goes back to the pool. It is still the program's memory, so reading it
/// is the same on every host; an untracked build reads the old bytes. What a region or the
/// heap frees one block at a time is `std`'s to free, and no program reaches it (T-0159).
#[test]
fn a_tracked_build_poisons_what_it_frees() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"poison\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let source = "\
on start() {
    let mut kept: usize = 0
    {
        let mut xs = List<i64>()
        xs.push(7)
        xs.push(8)
        let p: ^i64 = &xs[1]
        kept = p as usize
    }
    println!(\"region end {}\", unsafe { (kept as ^u8)[0] })
}
";
    for (tracked, expected) in [(true, "region end 221"), (false, "region end 8")] {
        let dir = scratch(&format!("dz_poison_{tracked}"), manifest, source);
        let mut args = vec!["run", dir.to_str().unwrap()];
        if tracked {
            args.push("--track-memory");
        }
        let out = Command::new(dz()).args(&args).output().expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected, "tracked {tracked}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// std's `kills` clauses over `unsafe` code are trusted by the checker, and checked when a
/// build sets `check_trusted` (spec §6.7, T-0116): every guarded function walks the blocks
/// its containers' elements own and traps if one it promised to keep was freed or handed
/// out again. The programs that exercise the containers run with it on and must print what
/// they print without it, which is the corpus holding std to its clauses.
#[test]
fn std_clauses_hold_under_check_trusted() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    for fixture in [
        "collections",
        "hashmap",
        "slot_map",
        "iterable",
        "ref_fields",
        "sorting",
        "text",
        "projection",
        "iterator",
        "containers",
        "optionals",
    ] {
        let dir = copy_fixture(fixture, &format!("dz_check_trusted_{fixture}"));
        let manifest = dir.join("dazzle.toml");
        let text = std::fs::read_to_string(&manifest).unwrap();
        let text = if text.contains("[build]") {
            text.replacen("[build]", "[build]\ncheck_trusted = true", 1)
        } else {
            format!("{text}\n[build]\ncheck_trusted = true\n")
        };
        std::fs::write(&manifest, text).unwrap();
        let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{fixture} under check_trusted:\n{stderr}");
        let expected =
            normalise(&std::fs::read_to_string(run_dir(fixture).join("expected.txt")).unwrap());
        assert_eq!(stdout, expected, "{fixture} under check_trusted");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A debug build names a leak of `Rc` values that keep each other alive as a cycle, with
/// each value's allocation and the way out, a `Weak` (spec §14.5, D-0122): Dazzle, as Rust,
/// lets a cycle leak, which is safe, and tells the developer where. The same list with a
/// `Weak` back link leaks nothing.
#[test]
fn a_leaked_rc_cycle_is_named_as_one() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest =
        "[module]\nname = \"cycle\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let program = |back: &str, link: &str| {
        format!(
            r#"struct Node {{
    pub value: i32 = 0
    pub next: Rc<Node> = null
    pub prev: {back} = null
}}

on start() {{
    let mut a = Rc<Node>(Node{{ value: 1 }})
    let mut b = Rc<Node>(Node{{ value: 2 }})
    if let &mut x = a {{
        x.next = b.clone()
    }}
    if let &mut y = b {{
        y.prev = {link}
    }}
    println!("linked")
}}
"#
        )
    };
    let run = |name: &str, source: &str| {
        let dir = scratch(name, manifest, source);
        let out = Command::new(dz())
            .args(["run", "--track-memory", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        out
    };

    let out = run("dz_rc_cycle", &program("Rc<Node>", "a.clone()"));
    let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("leak: an Rc cycle"), "{stderr}");
    // Both values, by the line that made each, and the way out.
    assert!(stderr.contains("main.dz:8") && stderr.contains("main.dz:9"), "{stderr}");
    assert!(stderr.contains("make one of the links a `Weak`"), "{stderr}");
    assert!(stderr.contains("2 allocations leaked"), "{stderr}");

    let out = run("dz_rc_weak", &program("Weak<Node>", "Weak<Node>(&a)"));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
}

/// A panic that memory ran out names the line of the program that asked, wherever the value
/// is: in a region, on the heap or behind a lock (T-1499). The first named a line of `std`.
#[test]
fn running_out_of_memory_names_the_line_that_asked() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_out_of_memory",
        "[module]\nname = \"asks\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn in_a_region(n: usize) -> usize {\n    let mut xs = List<i32>()\n    xs.reserve(n)\n    return xs.len()\n}\n\nfn grown(n: usize) -> usize {\n    let mut xs = List<i32>()\n    xs.push(1)\n    xs.reserve(n)\n    return xs.len()\n}\n\nfn made(n: usize) -> List<i32> {\n    return List<i32>(n)\n}\n\non start() {\n    let huge = (1 as usize) << 60\n    let args = Process::args()\n    let which = args[1].as_str()\n    let len = if which == \"region\" { in_a_region(huge) } else if which == \"grown\" { grown(huge) } else { made(huge).len() }\n    println!(\"{}\", len)\n}\n",
    );
    for mode in ["--debug", "--release"] {
        for (case, line) in [("region", 3), ("grown", 10), ("made", 15)] {
            let out = Command::new(dz())
                .args(["run", mode, dir.to_str().unwrap(), "--", case])
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr).replace("\\", "/");
            assert!(!out.status.success(), "{case}: {stderr}");
            let first = stderr.lines().find(|l| l.starts_with("panic")).unwrap_or_default();
            assert!(first.contains("out of memory allocating"), "{mode} {case}: {stderr}");
            assert!(first.ends_with(&format!("src/main.dz:{line}")), "{mode} {case}: {stderr}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}
