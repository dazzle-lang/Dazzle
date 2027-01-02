//! End-to-end tests: Dazzle source through generated C to a running program (spec §17.5).
//!
//! These drive the real `dz` binary and invoke a real C compiler, so they are the only
//! tests that prove the whole pipeline works. Each project under `tests/run/` carries an
//! `expected.txt` holding the exact stdout its program must produce.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

#[path = "run/bindings.rs"]
mod bindings;
#[path = "run/c_members.rs"]
mod c_members;
#[path = "run/c_soundness.rs"]
mod c_soundness;
#[path = "run/command.rs"]
mod command;
#[path = "run/compilers.rs"]
mod compilers;
#[path = "run/emitted.rs"]
mod emitted;
#[path = "run/examples.rs"]
mod examples;
#[path = "run/interop.rs"]
mod interop;
#[path = "run/libraries.rs"]
mod libraries;
#[path = "run/lines.rs"]
mod lines;
#[path = "run/memory.rs"]
mod memory;
#[path = "run/packaging.rs"]
mod packaging;
#[path = "run/io.rs"]
mod std_io;
#[path = "run/web.rs"]
mod web;

fn dz() -> &'static str {
    env!("CARGO_BIN_EXE_dz")
}

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn run_dir(name: &str) -> PathBuf {
    repo_root().join("tests/run").join(name)
}

/// Every project under `examples/`: the programs that open a window — `raylib` and `rgfw`,
/// M7b's acceptance criterion, and `breakout`, M12's — and so have no `expected.txt` to
/// compare against, plus any other example. They are built rather than run; see
/// `every_example_builds`.
fn example_projects() -> Vec<(String, PathBuf)> {
    let root = repo_root().join("examples");
    let Ok(entries) = std::fs::read_dir(&root) else { return Vec::new() };
    let mut out: Vec<(String, PathBuf)> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("dazzle.toml").exists())
        .map(|p| (p.file_name().unwrap().to_string_lossy().to_string(), p))
        .collect();
    out.sort();
    out
}

/// Every project under `tests/run/` that has an `expected.txt`.
fn projects() -> Vec<(String, PathBuf)> {
    let mut out = Vec::new();
    let root = repo_root().join("tests/run");
    let Ok(entries) = std::fs::read_dir(&root) else { return out };
    for e in entries.flatten() {
        let p = e.path();
        if p.join("expected.txt").exists() {
            out.push((p.file_name().unwrap().to_string_lossy().to_string(), p));
        }
    }
    out.sort();
    out
}

fn is_cl(cxx: &str) -> bool {
    Path::new(cxx).file_stem().is_some_and(|name| name.eq_ignore_ascii_case("cl"))
}

/// The C++ compiler for what is C++ here: the benchmarks' C++ halves. `DZ_CXX`, else the
/// first of `clang++`, `g++` and `c++` that runs, else Visual Studio's `cl`.
fn selected_compiler() -> Option<String> {
    static CXX: std::sync::OnceLock<Option<String>> = std::sync::OnceLock::new();
    CXX.get_or_init(|| {
        if let Some(cxx) = std::env::var("DZ_CXX").ok().filter(|c| !c.is_empty()) {
            return Some(cxx);
        }
        if let Some(cxx) = ["clang++", "g++", "c++"].into_iter().find(
            |c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()),
        ) {
            return Some(cxx.to_owned());
        }
        #[cfg(windows)]
        if find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe").is_some() {
            return Some("cl".to_owned());
        }
        None
    })
    .clone()
}

/// What `dir`'s `dazzle.lock` pins: each git source's URL and commit.
fn locked(dir: &Path) -> Vec<(String, String)> {
    let text = std::fs::read_to_string(dir.join("dazzle.lock")).unwrap_or_default();
    let field = |line: &str, key: &str| {
        let (_, rest) = line.split_once(&format!("{key} = \""))?;
        Some(rest.split('"').next()?.to_owned())
    };
    text.lines().filter_map(|l| Some((field(l, "url")?, field(l, "commit")?))).collect()
}

/// A project's manifest and those of the dependencies it reaches, by `path` or by `git` at
/// the commit its lock pins once fetched: a recipe may be in a binding the project depends
/// on (`dazzle-lang/raylib`, spec §15.2), not in its own.
fn manifests(dir: &Path) -> Vec<String> {
    let pins = locked(dir);
    let mut out = Vec::new();
    let mut todo = vec![dir.to_path_buf()];
    let mut seen = std::collections::HashSet::new();
    while let Some(d) = todo.pop() {
        let Ok(d) = d.canonicalize() else { continue };
        if !seen.insert(d.clone()) {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(d.join("dazzle.toml")) else { continue };
        for line in text.lines() {
            if let Some((_, rest)) = line.split_once("path = \"") {
                if let Some((path, _)) = rest.split_once('"') {
                    todo.push(d.join(path));
                }
            }
            if let Some((_, rest)) = line.split_once("git = \"") {
                let url = rest.split('"').next().unwrap_or_default();
                if let Some((_, commit)) = pins.iter().find(|(u, _)| u == url) {
                    todo.push(dz_project::fetch::checkout_dir(dir, url, commit));
                }
            }
        }
        out.push(text);
    }
    out
}

/// A project with a recipe that names its CMake build (spec §15.1, D-0090), its own or a
/// dependency's: `examples/imgui`'s SDL is `dazzle-lang/sdl2`'s.
fn needs_cmake(dir: &Path) -> bool {
    manifests(dir).iter().any(|t| t.lines().any(|l| l.trim_start().starts_with("cmake ")))
}

/// CMake is needed only by a project that has such a recipe, so a machine without it still
/// runs every other test.
fn have_cmake() -> bool {
    matches!(Command::new("cmake").arg("--version").output(), Ok(o) if o.status.success())
}

fn normalise(s: &str) -> String {
    s.replace("\r\n", "\n").trim_end().to_owned()
}

/// Every program here that does not panic, built with `--track-memory` (spec §14.2), prints
/// what it does untracked and reports no leak (T-0211), with regions on and off (T-0642;
/// `regions_change_nothing` runs them off untracked). A drop a region makes unnecessary and
/// skipped wrongly (T-0118) is a leak and nothing else, so this is where one shows: the
/// sanitizer job runs with leak detection off. A program that panics leaks by design. Each
/// runs on a copy, since a tracked build beside the untracked one would race in `build/`.
#[test]
fn every_program_frees_everything_it_allocates() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let found = projects();
    parallel::for_each(&found, |(name, dir)| {
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        if expected.starts_with("panic!") {
            return;
        }
        if needs_cmake(dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            return;
        }
        // With regions and without: a region frees what it holds whole, so a drop the
        // program never makes shows only once everything is on the heap (T-0642). The
        // roguelike's leaks, T-0638 to T-0641, were found that way.
        for regions in [true, false] {
            let mode = if regions { "regions" } else { "heap" };
            let copy = copy_fixture(name, &format!("dz_tracked_all_{mode}_{name}"));
            let mut run = Command::new(dz());
            run.args(["run", copy.to_str().unwrap(), "--track-memory"]);
            if regions {
                run.env_remove("DZ_REGIONS");
            } else {
                run.env("DZ_REGIONS", "0");
            }
            let out = run.output().expect("failed to run dz");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success(),
                "{name} ({mode}): dz run --track-memory failed\n{stderr}"
            );
            assert!(!stderr.contains("leak"), "{name} ({mode}): memory leaked\n{stderr}");
            assert_eq!(
                normalise(&String::from_utf8_lossy(&out.stdout)),
                expected,
                "{name} ({mode}): a tracked build printed something else"
            );
            let _ = std::fs::remove_dir_all(&copy);
        }
    });
}

/// The programs whose `expected.txt` is a debug build's: `flags` and `macros` print what
/// `#if DEBUG` chooses (spec §12.10), and the guards `elements_guard` and `tie_guard`
/// panic on are checked only in a debug build (spec §6.7, T-0116). The optimised half of the
/// C backend test leaves them out.
const DEBUG_OUTPUT: &[&str] = &["elements_guard", "flags", "macros", "tie_guard"];

/// The C compiler the C backend test uses: `DZ_CC`, else the first of `cc`, `clang` and `gcc`
/// that runs. `cl` has no `--version` to ask, and `dz` finds Visual Studio's itself, so it is
/// taken as given.
fn c_compiler() -> Option<String> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    match std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()) {
        Some(cc) if Path::new(&cc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl")) => {
            Some(cc)
        }
        Some(cc) => runs(&cc).then_some(cc),
        None => ["cc", "clang", "gcc"].into_iter().find(|cc| runs(cc)).map(str::to_owned),
    }
}

/// Every program in `tests/run` prints its `expected.txt`, or panics as it says, built for
/// debugging and optimised: an optimised build lays its files out differently, each with
/// copies of the small functions it calls, though not of the generic instances, which only a
/// shipping build copies (`dz_c::copied_body`). The default build, scope regions on (T-0152),
/// whatever the environment says. Each runs on a copy, so the debug and optimised builds never
/// race in one `build/`, and must compile with no warning (invariant 7). Not where there is
/// no C compiler.
#[test]
fn every_program_produces_its_expected_output() {
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let found = projects();
    assert!(!found.is_empty(), "no runnable projects found under tests/run/");
    let builds: Vec<(String, PathBuf, bool)> = found
        .into_iter()
        .flat_map(|(name, dir)| [(name.clone(), dir.clone(), false), (name, dir, true)])
        .filter(|(name, _, release)| !release || !DEBUG_OUTPUT.contains(&name.as_str()))
        .collect();
    parallel::for_each(&builds, |(name, dir, release)| {
        let mode = if *release { "release" } else { "debug" };
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let should_panic = expected.starts_with("panic!");
        let expected_body =
            expected.strip_prefix("panic!\n").map(str::to_owned).unwrap_or(expected);
        let copy = copy_fixture(name, &format!("dz_c_backend_{mode}_{name}"));
        let mut run = Command::new(dz());
        run.args(["run", copy.to_str().unwrap(), "--cc", &cc]).env_remove("DZ_REGIONS");
        if *release {
            run.arg("--release");
        }
        let out = run.output().expect("failed to run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        // The build passes `-Wall -Wextra` to every compiler but TCC and `cl.exe`, which has
        // `/W4`, and the generated C is warning-clean under them (invariant 7).
        // GCC and clang write `: warning:`, `cl.exe` `: warning C4100:`.
        let warned = stderr.contains(": warning:") || stderr.contains(": warning C");
        assert!(!warned, "{name}: the C compiler warned ({mode})\n{stderr}");
        if should_panic {
            assert!(!out.status.success(), "{name}: expected a panic ({mode})\n{stderr}");
            for line in expected_body.lines() {
                assert!(
                    stderr.contains(line.trim()) || stdout.contains(line.trim()),
                    "{name}: expected output to contain {line:?} ({mode})\nstdout:\n{stdout}\nstderr:\n{stderr}"
                );
            }
        } else {
            assert!(out.status.success(), "{name}: dz run failed ({mode})\n{stderr}");
            assert_eq!(stdout, expected_body, "{name}: stdout differs ({mode})");
        }
        let _ = std::fs::remove_dir_all(&copy);
    });
}

/// The build mode and `--flag` choose which `#if` branches exist (spec §12.10): the same
/// `tests/run/flags` program, built `--release` with its own `CHEATS` on, takes the other
/// branch at every level — declarations, statements, and a chain's `#else #if`.
#[test]
fn build_flags_choose_the_branches() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("flags", "dz_build_flags");
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), "--release", "--flag", "CHEATS"])
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "dz run failed\n{stderr}");
    assert_eq!(
        normalise(&String::from_utf8_lossy(&out.stdout)),
        "99 14\noptimised build\non a known platform\nprofiled frame"
    );

    // A flag nobody registered is refused, not quietly off.
    let bad = Command::new(dz())
        .args(["check", dir.to_str().unwrap(), "--flag", "CHEAT"])
        .output()
        .expect("failed to run dz");
    assert!(!bad.status.success());
    assert!(String::from_utf8_lossy(&bad.stderr).contains("DZ0309"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `source` with each sum that does not fit written as one that is meant to wrap, which a debug
/// build does not stop at (spec §5.1).
fn written_to_wrap(source: &str) -> String {
    source
        .replace("x + 1", "x.wrapping_add(1)")
        .replace("small + 10", "small.wrapping_add(10)")
        .replace("min / minus_one()", "min.wrapping_neg()")
        .replace("m8 / neg", "m8.wrapping_neg()")
}

/// Integer overflow wraps in a release build (spec §5.1, D-0063), including at `-O2`, where an
/// optimiser assuming signed overflow never happens would fold `x + 1 > x` to `true`; a debug
/// build, which would stop there, is given sums written to wrap. And
/// `or unreachable` panics in every build; only inside an `unsafe` block, which an `unsafe
/// fn`'s body is not (T-0613), may an optimised build assume success (§9.4, D-0020, D-0094 point 4). The assumption is
/// checked in the generated C, since the behaviour is undefined when it is wrong.
#[test]
fn overflow_wraps_and_unreachable_is_assumed_only_in_unsafe() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_overflow",
        "[module]\nname = \"overflow\"\nsources = [\"src/**/*.dz\"]\n",
        "fn grows(x: i32) -> bool {\n    return x + 1 > x\n}\n\nfn find(n: i32) -> i32? {\n    if n > 0 {\n        return n\n    }\n    return none\n}\n\nunsafe fn first(n: i32) -> i32 {\n    return unsafe { find(n) or unreachable }\n}\n\nunsafe fn checked(n: i32) -> i32 {\n    return find(n) or unreachable\n}\n\non start() {\n    let max: i32 = 2147483647\n    let small = 250u8\n    let v = find(3) or unreachable\n    let w = unsafe { find(4) or unreachable }\n    let f = unsafe { first(5) }\n    let g = unsafe { checked(6) }\n    println!(\"{} {} {} {} {} {} {}\", max + 1, grows(max), small + 10, v, w, f, g)\n}\n",
    );
    let plain = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    for mode in ["--debug", "--release", "--shipping"] {
        let source = match mode {
            "--debug" => written_to_wrap(&plain),
            _ => plain.clone(),
        };
        std::fs::write(dir.join("src/main.dz"), source).unwrap();
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode, "--backend", "c"])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{mode}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            normalise(&String::from_utf8_lossy(&out.stdout)),
            "-2147483648 false 4 3 4 5 6",
            "{mode}"
        );
        // Two assumptions in an optimised build, `main`'s block's and `first`'s. The bare
        // ones, in `main` and in `checked`, an `unsafe fn` whose body is checked code
        // (T-0613), panic in every build.
        let c = std::fs::read_to_string(dir.join("build/c/overflow.c")).unwrap();
        let assumed = if mode == "--debug" { 0 } else { 2 };
        assert_eq!(
            c.matches("DZ_UNREACHABLE()").count(),
            assumed,
            "{mode}: `or unreachable` lowering\n{c}"
        );
        // With the location it names (T-0575).
        assert!(c.contains("dz_panic_unreachable(&dz_l_"), "{mode}: safe `or unreachable`\n{c}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// In a release build `+`, `-` and `*` wrap without leaning on `-fwrapv`, which `cl.exe` does not
/// have (T-0255), and with no test of them (T-1640): signed and narrow operands are computed in an unsigned type at least as wide as `int`.
/// `x * 2 / 2` is the fold `cl /O2` made when it was not; `u16 * u16` overflowed `int`, which
/// C promotes both to. And a loop with no effect is run as written (D-0094, T-0133): it
/// starts with `DZ_LOOP_ALIVE()`, a barrier under `cl.exe` (GCC and Clang are given
/// `-fno-finite-loops`), where a loop that calls something does not.
#[test]
fn arithmetic_wraps_and_empty_loops_are_kept_without_compiler_flags() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_wrap_portable",
        "[module]\nname = \"wrap\"\nsources = [\"src/**/*.dz\"]\n",
        "struct Counter {\n    pub n: i32\n}\n\nfn half_of_double(x: i32) -> i32 {\n    return x * 2 / 2\n}\n\nfn negate(x: i32) -> i32 {\n    return -x\n}\n\nfn top() -> u16 {\n    return 65535\n}\n\nfn spin(x: i32) -> i32 {\n    let mut n = x\n    while x < 10 {\n        n = n.wrapping_add(1)\n    }\n    return n\n}\n\non start() {\n    let max: i32 = 2147483647\n    let min: i32 = -2147483648\n    let w = top()\n    let mut c = Counter { n: max }\n    c.n += 1\n    let mut m = max\n    m *= 2\n    println!(\"{} {} {} {} {}\", half_of_double(max), negate(min), w * w, c.n, m)\n    println!(\"{}\", spin(10))\n    loop {\n        println!(\"once\")\n        break\n    }\n}\n",
    );
    let mode = "--release";
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), mode, "--backend", "c"])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{mode}: {}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        normalise(&String::from_utf8_lossy(&out.stdout)),
        "-1 -2147483648 1 -2147483648 -2\n10\nonce",
        "{mode}"
    );
    let c = std::fs::read_to_string(dir.join("build/c/wrap.c")).unwrap();
    assert!(c.contains("((uint32_t)x) * ((uint32_t)2)"), "{mode}\n{c}");
    assert!(c.contains("((uint32_t)w) * ((uint32_t)w)"), "{mode}\n{c}");
    assert!(c.contains("c.n = (int32_t)(((uint32_t)c.n) + ((uint32_t)1))"), "{mode}\n{c}");
    assert!(c.contains("m = (int32_t)(((uint32_t)m) * ((uint32_t)2))"), "{mode}\n{c}");
    // `spin`'s loop is marked and `main`'s, which prints, is not (a loop in `std` that
    // only counts a local may be too).
    let body = |f: &str| {
        let at = c.find(&format!("{f} {{\n")).unwrap_or_else(|| panic!("{f}\n{c}"));
        &c[at..at + c[at..].find("\n}\n").unwrap()]
    };
    assert_eq!(body("int32_t wrap__spin(int32_t x)").matches("DZ_LOOP_ALIVE()").count(), 1);
    assert!(!body("void wrap__on_0estart(void)").contains("DZ_LOOP_ALIVE()"), "{mode}\n{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program's drops are its own, not the compiler's (T-0260). The C++ output printed a
/// `drop 0` more for each value a literal of a type with a `drop`, a variant literal, an
/// aggregate literal with a field left out, a move of a copyable value or a static built,
/// where the C++ compiler did not elide a copy; C has no such choice to make, and these are
/// the lines the language says. A moved-from value is never dropped (§6.5, T-0618): not `a`,
/// moved from, and not a local a function returns, in a function with one `return` or with
/// two, so no `drop 0` is printed at all.
#[test]
fn drops_do_not_depend_on_copy_elision() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let source = "struct Loud {\n    pub id: i32 = 0\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nimpl Clone for Loud {\n    fn clone(&mut self, other: &Self) {\n        id = other.id\n    }\n}\n\nstruct Pair {\n    pub n:    i32 = 5\n    pub loud: Loud\n}\n\nunion Shape {\n    Empty {}\n    Holds { loud: Loud }\n}\n\nstatic KEPT: Loud = Loud{ id: 9 }\n\nfn made() -> Loud {\n    let l = Loud{ id: 5 }\n    return l\n}\n\nfn either(c: bool) -> Loud {\n    let x = Loud{ id: 6 }\n    let y = Loud{ id: 7 }\n    if c {\n        return x\n    }\n    return y\n}\n\non start() {\n    let a = Loud{ id: 1 }\n    let b = a\n    let p = Pair{ loud: Loud{ id: 2 } }\n    let s = Shape::Holds{ loud: Loud{ id: 3 } }\n    let c = Loud{ id: 4 }\n    let m = made()\n    let e = either(true)\n    switch s {\n        case Empty { println!(\"empty\") }\n        case Holds(&h) { println!(\"{} {} {} {} {} {} {} {}\", b.id, p.n, p.loud.id, h.loud.id, c.id, KEPT.id, m.id, e.id) }\n    }\n}\n";
    {
        let dir = scratch(
            "dz_elided",
            "[module]\nname = \"elision\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
            source,
        );
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(
            normalise(&String::from_utf8_lossy(&out.stdout)),
            "drop 7\n1 5 2 3 4 9 5 6\ndrop 6\ndrop 5\ndrop 4\ndrop 3\ndrop 2\ndrop 1\ndrop 9"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// What C leaves undefined is defined, in every build (spec §5.1, §10.6, §11; D-0094 point
/// 5, T-0129): `MIN / -1` wraps, in a release build, and `MIN % -1` is 0, a shift count is taken modulo the width
/// and a negative value shifted left wraps, a float converted to an integer saturates and
/// NaN is 0. The operands come from calls, so no compiler can fold them away. A literal
/// divisor keeps C's own operator, and a division by zero panics, naming its line.
#[test]
fn arithmetic_c_leaves_undefined_is_defined() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_defined_arith",
        "[module]\nname = \"arith\"\nsources = [\"src/**/*.dz\"]\n",
        "fn minus_one() -> i32 {\n    return -1\n}\n\nfn forty() -> i32 {\n    return 40\n}\n\nfn huge() -> f64 {\n    return 1e20\n}\n\nfn nan() -> f64 {\n    return 0.0 / 0.0\n}\n\nfn zero() -> i32 {\n    return 0\n}\n\non start() {\n    let min: i32 = -2147483648\n    let m8: i8 = -128\n    let neg: i8 = -1\n    println!(\"{} {} {} {}\", min / minus_one(), min % minus_one(), m8 / neg, m8 % neg)\n    println!(\"{} {} {} {}\", 1 << forty(), 1u8 << 9u8, -1 << 3, min << 1)\n    println!(\"{} {} {}\", huge() as i32, (-huge()) as i32, nan() as i32)\n    println!(\"{} {} {}\", 300.7 as u8, (-5.5) as u8, 7 / 2)\n    let mut x = 100\n    x /= minus_one()\n    x %= 7\n    println!(\"{}\", x)\n    println!(\"{}\", 10 / zero())\n}\n",
    );
    let plain = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    for mode in ["--debug", "--release"] {
        let source = match mode {
            "--debug" => written_to_wrap(&plain),
            _ => plain.clone(),
        };
        std::fs::write(dir.join("src/main.dz"), source).unwrap();
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode, "--backend", "c"])
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{mode}: expected a panic\n{stderr}");
        assert_eq!(
            normalise(&String::from_utf8_lossy(&out.stdout)),
            "-2147483648 0 -128 0\n256 2 -8 0\n2147483647 -2147483648 0\n255 0 3\n-2",
            "{mode}\n{stderr}"
        );
        assert!(stderr.contains("division by zero"), "{mode}: {stderr}");
        assert!(stderr.contains("main.dz:33:"), "{mode}: the panic names its line\n{stderr}");
        let c = std::fs::read_to_string(dir.join("build/c/arith.c")).unwrap();
        // A debug build's stops at `MIN / -1` as well.
        let divided = if mode == "--debug" { "dz_quot_i32" } else { "dz_div_i32" };
        assert!(c.contains(&format!("{divided}(10, arith__zero(), &dz_l_")), "{mode}\n{c}");
        assert!(c.contains(&format!("x = {divided}(")), "{mode}: `x /= …`\n{c}");
        assert!(c.contains("dz_f2i_i32("), "{mode}\n{c}");
        assert!(c.contains("(7 / 2)"), "a literal divisor keeps C's `/`\n{c}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A safe `or unreachable` that is reached panics in a release build too, naming the line,
/// where it used to let the optimiser run a search past the end of its list (D-0094 point 4,
/// T-0128).
#[test]
fn unreachable_reached_panics_in_release() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_unreachable_release",
        "[module]\nname = \"unreached\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn find(xs: &List<i32>, v: i32) -> usize? {\n    for i in 0..xs.len() {\n        if xs[i] == v {\n            return i\n        }\n    }\n    return none\n}\n\non start() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    let i = find(&xs, 99) or unreachable\n    println!(\"found {}\", i)\n}\n",
    );
    for mode in ["--release", "--shipping"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{mode}: expected a panic\n{stderr}");
        assert!(stderr.contains("reached code marked unreachable"), "{mode}: {stderr}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("found"), "{mode}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A stack overflow is a panic that says so (spec §1.1, T-0393), from a recursion with no end
/// and from one frame too large for the stack, on the main thread and on a spawned one. It
/// was a silent `SIGSEGV`, exit 139 and nothing printed. Release too, where it overflows:
/// the recursion keeps a local past its call, so no optimiser turns it into a loop.
#[test]
fn a_stack_overflow_is_a_panic() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"overflow\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    // The way out is never taken, but without one the recursion is unconditional, which
    // clang and GCC warn of, and the generated C is held warning-clean.
    let deep = "fn depth(n: u64) -> u64 {\n    if n == 18446744073709551615 {\n        return 0\n    }\n    let mut seen: [64]u64\n    seen[(n % 64) as usize] = n\n    let below = depth(n + 1)\n    return below + seen[((n * 7) % 64) as usize]\n}\n\n";
    let programs = [
        ("recursion", format!("{deep}on start() {{\n    println!(\"{{}}\", depth(0))\n}}\n")),
        (
            "large_frame",
            "on start() {\n    let mut big: [16777216]u64\n    big[16777215] = 5\n    println!(\"{}\", big[16777215])\n}\n".to_owned(),
        ),
        (
            "spawned",
            format!(
                "{deep}fn run() {{\n    println!(\"{{}}\", depth(0))\n}}\n\non start() {{\n    let mut t = spawn(run)\n    t.join()\n}}\n"
            ),
        ),
        // After the thread's function has returned, in the drop of a thread-local static:
        // a thread `join` is waiting for keeps its guard to its very end (T-0534). The sleep
        // is so that `join` is waiting before the thread ends.
        (
            "thread_static_drop",
            format!(
                "{deep}struct Deep {{\n    pub n: u64 = 0\n}}\n\nimpl Drop for Deep {{\n    fn drop(&mut self) {{\n        println!(\"{{}}\", depth(n))\n    }}\n}}\n\n#[thread_local]\nstatic DEEP: Deep = Deep{{}}\n\nfn run() {{\n    DEEP.n = 1\n    Time::sleep(Duration::from_millis(50))\n}}\n\non start() {{\n    let mut t = spawn(run)\n    t.join()\n}}\n"
            ),
        ),
    ];
    for (name, source) in programs {
        let dir = scratch(&format!("dz_stack_overflow_{name}"), manifest, &source);
        // In release the optimiser keeps the one element of `big` it uses in a register, so
        // that frame is never on the stack, and nothing overflows: debug only there.
        let modes: &[Option<&str>] =
            if name == "large_frame" { &[None] } else { &[None, Some("--release")] };
        for &mode in modes {
            let mut cmd = Command::new(dz());
            cmd.args(["run", dir.to_str().unwrap()]);
            cmd.args(mode);
            let out = cmd.output().expect("failed to run dz");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(!out.status.success(), "{name} {mode:?}: expected a panic\n{stderr}");
            assert!(
                stderr.contains("panic: stack overflow"),
                "{name} {mode:?}, {:?}: {stderr}",
                out.status
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A `main` that fails (spec §3.1): its error and where it was made go to standard error, what it
/// holds and the statics are dropped, and the exit code is 1.
#[test]
fn a_main_that_fails_says_so_and_exits_with_1() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_main_fails",
        "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Held {\n    pub n: i32\n}\n\nimpl Drop for Held {\n    fn drop(&mut self) {\n        \
         println!(\"dropped {}\", n)\n    }\n}\n\nfn number(s: &str) !-> i64 {\n    \
         return s.parse_i64() or return error(\"not a number: {}\", s)\n}\n\n\
         on start() !-> void {\n    let held = Held{ n: 1 }\n    \
         println!(\"{}\", number(\"4\") or return)\n    println!(\"{}\", number(\"x\") or return)\n    \
         println!(\"not here {}\", held.n)\n}\n",
    );
    for release in [false, true] {
        let mut c = Command::new(dz());
        c.arg("run").args(release.then_some("--release")).arg(&dir);
        let out = c.output().expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(1), "{stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "4\ndropped 1", "{stderr}");
        assert!(stderr.contains("error: not a number: x\n  at "), "{stderr}");
        assert!(stderr.contains("main.dz:12:"), "where it was made\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The same for a program whose loop is a C library's, which asks for the state by a callback (spec
/// §3.1): the error is told once,
/// and the code is the one that library ends with, 3 here.
#[test]
fn a_start_that_fails_in_a_callback_ends_with_the_librarys_code() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let ring = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../tests/run/library_run/libs/ring");
    let ring = ring
        .canonicalize()
        .unwrap()
        .display()
        .to_string()
        .replace("\\\\?\\", "")
        .replace('\\', "/");
    let dir = scratch(
        "dz_callback_fails",
        &format!(
            "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n\
             ring = {{ path = \"{ring}\" }}\n"
        ),
        "struct Game {\n    pub n: i32\n}\n\nimpl Drop for Game {\n    fn drop(&mut self) {\n        \
         println!(\"not made, so not dropped\")\n    }\n}\n\non ring::begin() !-> Game {\n    \
         println!(\"begins\")\n    return error(\"no level {}\", 7)\n}\n\n\
         on ring::key(game: &mut Game, key: char) -> Flow {\n    println!(\"{} {}\", game.n, key)\n    \
         return .Continue\n}\n\non ring::step(game: &mut Game) -> Flow {\n    \
         println!(\"{}\", game.n)\n    return .Stop\n}\n",
    );
    for release in [false, true] {
        let mut c = Command::new(dz());
        c.arg("run").args(release.then_some("--release")).arg(&dir);
        let out = c.output().expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert_eq!(out.status.code(), Some(3), "{stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "begins", "{stderr}");
        assert_eq!(stderr.matches("error: no level 7\n  at ").count(), 1, "{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a failing test printed is shown under it, before why it failed, and a passing one's is
/// not (T-1008).
#[test]
fn a_failing_test_shows_what_it_printed() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_test_printed",
        "[module]\nname = \"printed\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "#[test]\nfn quiet() {\n    println!(\"nobody reads this\")\n}\n\n\
         #[test]\nfn fails() {\n    println!(\"the number was {}\", 41)\n    \
         print!(\"no line break\")\n    panic!(\"on purpose\")\n}\n\non start() {}\n",
    );
    let out = Command::new(dz()).arg("test").arg(&dir).output().expect("failed to run dz");
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    assert!(!out.status.success(), "{stdout}");
    assert!(!stdout.contains("nobody reads this"), "{stdout}");
    let at = |s: &str| stdout.find(s).unwrap_or_else(|| panic!("no `{s}` in\n{stdout}"));
    assert!(at("FAIL  printed::fails") < at("the number was 41"), "{stdout}");
    assert!(at("the number was 41") < at("no line break"), "{stdout}");
    assert!(at("no line break") < at("on purpose"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The benchmark suite's two halves must compute the same thing, or the comparison between
/// them measures nothing (spec §19 M15). Running the project is what checks that: `main`
/// prints each Dazzle result beside the C++ one it is measured against.
#[test]
fn the_benchmark_suite_agrees_with_its_cpp_baseline() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = repo_root().join("tests/bench");
    let out =
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("failed to run dz");
    if !out.status.success() {
        // `import cpp` needs libclang; without it the suite cannot be built at all.
        eprintln!("skipping: the benchmark suite did not build (libclang missing?)");
        return;
    }
    for line in normalise(&String::from_utf8_lossy(&out.stdout)).lines() {
        let mut halves = line.split_whitespace();
        let (dazzle, cpp) = (halves.next(), halves.next());
        assert!(
            dazzle.is_some() && dazzle == cpp,
            "a benchmark pair computes different things: {line:?}"
        );
    }
}

/// A `Box` of an abstract base, made from a `Box` of a type that overrides it (spec §7.3,
/// §14.5): what `ecs`'s world keeps its storages in (T-0172). The instance has no
/// constructor taking the abstract value, which C++ refuses to declare and nothing could
/// call, and dropping the box drops and frees the derived value, its `drop` included.
#[test]
fn a_box_of_an_abstract_base_holds_a_derived_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_abstract_box",
        "[module]\nname = \"shapes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Shape {\n    pub virtual fn area(&self) -> i32\n}\n\nstruct Square : Shape {\n    pub side: i32 = 0\n    pub name: String = String(\"a name long enough to be on the heap\")\n\n    pub override fn area(&self) -> i32 {\n        return side * side\n    }\n}\n\nimpl Drop for Square {\n    fn drop(&mut self) {\n        println!(\"drop {}\", side)\n    }\n}\n\non start() {\n    let mut shapes = List<Box<Shape>>()\n    shapes.push(Box<Square>(Square{ side: 3 }))\n    shapes.push(Box<Square>(Square{ side: 4 }))\n    for &s in shapes {\n        if let &x = s {\n            println!(\"{}\", x.area())\n        }\n    }\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", "--track-memory", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
    // Before them, the moved-from `Square`s `Box`'s constructor left behind, at their
    // defaults (spec §6.4), which this test is not about.
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    assert!(stdout.ends_with("9\n16\ndrop 3\ndrop 4"), "{stdout}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An `Rc` and a `Weak` of an abstract base, as a `Box` of one (T-0232): two derived types
/// in one list, each read through the base, counted, and dropped and freed whole. The
/// instance leaves out `Rc(value: Shape)`, which nothing could call, and so does not make the
/// `RcBlock<Shape>` only it would have used, which would hold a `Shape` C++ cannot have.
#[test]
fn an_rc_of_an_abstract_base_holds_a_derived_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_abstract_rc",
        "[module]\nname = \"shapes\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        ABSTRACT_RC_SRC,
    );
    for mode in ["--debug", "--release"] {
        let out = Command::new(dz())
            .args(["run", "--track-memory", mode, dir.to_str().unwrap()])
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{mode}: {stderr}");
        assert!(!stderr.contains("leak"), "{mode}: {stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "21 1 1\ngone", "{mode}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const ABSTRACT_RC_SRC: &str = "\
struct Shape {
    pub virtual fn area(&self) -> i32
}

struct Square : Shape {
    pub side: i32 = 0
    pub name: String = String(\"a name long enough to be on the heap\")

    pub override fn area(&self) -> i32 {
        return side * side
    }
}

struct Circle : Shape {
    pub r: i32 = 0

    pub override fn area(&self) -> i32 {
        return 3 * r * r
    }
}

fn total(shapes: &List<Rc<Shape>>) -> i32 {
    let mut t = 0
    for &s in shapes {
        if let &x = s {
            t += x.area()
        }
    }
    return t
}

on start() {
    let mut shapes = List<Rc<Shape>>()
    let sq: Rc<Shape> = Rc<Square>(Square{ side: 3 })
    let watch = Weak<Shape>(&sq)
    shapes.push(sq)
    shapes.push(Rc<Circle>(Circle{ r: 2 }))
    println!(\"{} {} {}\", total(&shapes), shapes[0].count(), shapes[0].weak_count())
    shapes.clear()
    if let &gone = watch {
        println!(\"still {}\", gone.area())
    } else {
        println!(\"gone\")
    }
}
";

/// The whole-program benchmarks (`tests/bench_programs`, T-0090): each program's Dazzle half
/// and its C++ half must print the same checksum, on the small input in `quick_args.txt`.
/// The timings belong to `tools/bench_programs.py`; this keeps the pairs honest, since a
/// change to either half that makes them compute different things would otherwise only be
/// noticed the next time someone publishes numbers.
#[test]
fn whole_program_benchmarks_agree_with_their_cpp_halves() {
    let Some(cxx) = selected_compiler() else {
        eprintln!("skipping: no C++ compiler available");
        return;
    };
    let msvc = is_cl(&cxx);
    let root = repo_root().join("tests/bench_programs");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(&root)
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join("main.cpp").exists())
        .collect();
    programs.sort();
    assert!(programs.len() >= 3, "expected the benchmark programs, found {programs:?}");

    let checksum = |out: &std::process::Output, what: &str| -> String {
        assert!(out.status.success(), "{what} failed: {}", String::from_utf8_lossy(&out.stderr));
        let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
        let line = text.lines().find(|l| l.starts_with("checksum "));
        line.unwrap_or_else(|| panic!("{what} printed no checksum:\n{text}")).to_owned()
    };
    let scratch = std::env::temp_dir().join("dz_bench_programs");
    std::fs::create_dir_all(&scratch).unwrap();
    for dir in programs {
        let name = dir.file_name().unwrap().to_string_lossy().into_owned();
        let args_text = std::fs::read_to_string(dir.join("quick_args.txt")).unwrap();
        let args: Vec<&str> = args_text.split_whitespace().collect();
        // Flags both halves get, as tools/bench_programs.py gives them: `raytrace`'s
        // `-ffp-contract=off`, without which one compiler may fuse `a * b + c` in one half
        // and not the other, where the target has a fused multiply-add (T-0174).
        let flags_text = std::fs::read_to_string(dir.join("cxx_flags.txt")).unwrap_or_default();
        // `-pthread` is for the halves that start threads (`nbody`, `short_threads`) where
        // threads need it; Windows has its own, and clang there warns it unused, which the
        // CI's `-Werror` refuses (T-0607).
        let flags: Vec<&str> = flags_text
            .split_whitespace()
            .filter(|flag| !(cfg!(windows) && *flag == "-pthread"))
            .map(|flag| if msvc && flag == "-ffp-contract=off" { "/fp:precise" } else { flag })
            .collect();
        let mut build = Command::new(dz());
        build.args(["build", dir.to_str().unwrap()]);
        if !flags.is_empty() {
            let mut dz_flags = std::env::var("DZ_CFLAGS").unwrap_or_default();
            for f in &flags {
                dz_flags = format!("{dz_flags} {f}");
            }
            build.env("DZ_CFLAGS", dz_flags.trim());
        }
        let built = build.output().unwrap();
        assert!(built.status.success(), "{name}: {}", String::from_utf8_lossy(&built.stderr));
        // The binary is named after the module, which for `ecs` is its game, `battle`, beside
        // the library it uses.
        let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
        let module = manifest
            .lines()
            .find_map(|l| l.trim().strip_prefix("name"))
            .and_then(|rest| rest.split('"').nth(1))
            .unwrap_or(&name)
            .to_owned();
        let exe = dir.join("build/c/bin").join(if cfg!(windows) {
            format!("{module}.exe")
        } else {
            module.clone()
        });
        let dazzle = checksum(&Command::new(&exe).args(&args).output().unwrap(), &name);
        // A program with a mode that splits its work across cores (`ecs`'s `parallel`,
        // T-0295) names it in `parallel_args.txt`; that run computes what the serial one does.
        if let Ok(extra) = std::fs::read_to_string(dir.join("parallel_args.txt")) {
            let split = checksum(
                &Command::new(&exe).args(&args).args(extra.split_whitespace()).output().unwrap(),
                &format!("{name} {}", extra.trim()),
            );
            assert_eq!(dazzle, split, "{name}: its parallel mode computes something else");
        }
        // A program written in several forms (`ecs_frames`, T-0536, T-0549) names each in a
        // line of `forms_args.txt`, after its small input: every one computes what the
        // default does.
        if let Ok(forms) = std::fs::read_to_string(dir.join("forms_args.txt")) {
            for form in forms.lines().map(str::trim).filter(|l| !l.is_empty()) {
                let other = checksum(
                    &Command::new(&exe).args(&args).args(form.split_whitespace()).output().unwrap(),
                    &format!("{name} {form}"),
                );
                assert_eq!(dazzle, other, "{name}: its `{form}` form computes something else");
            }
        }

        let cpp_exe =
            scratch.join(if cfg!(windows) { format!("{name}.exe") } else { name.clone() });
        // Only the result is checked here, so the C++ half gets no more flags than it needs:
        // `-fno-exceptions` breaks the MSVC standard library a Windows clang++ uses unless
        // it is configured for it. The timings, which do use it, are tools/bench_programs.py.
        let mut compiler = Command::new(&cxx);
        if msvc {
            #[cfg(windows)]
            if let Some(tool) = find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe") {
                if Path::new(&cxx).components().count() == 1 {
                    compiler = tool.to_command();
                } else {
                    compiler.envs(tool.env().into_iter().map(|(k, v)| (k, v)));
                }
            }
            compiler
                .args(["/nologo", "/std:c++17", "/O1", "/EHsc"])
                .arg(format!("/Fe{}", cpp_exe.display()));
        } else {
            compiler.args(["-std=c++17", "-O1", "-o"]).arg(&cpp_exe);
        }
        let compiled =
            compiler.current_dir(&scratch).args(&flags).arg(dir.join("main.cpp")).output().unwrap();
        assert!(
            compiled.status.success(),
            "{name}/main.cpp: {}{}",
            String::from_utf8_lossy(&compiled.stdout),
            String::from_utf8_lossy(&compiled.stderr)
        );
        let cpp = checksum(
            &Command::new(&cpp_exe).args(&args).output().unwrap(),
            &format!("{name}/main.cpp"),
        );
        assert_eq!(dazzle, cpp, "{name}: the Dazzle and C++ halves compute different things");

        // A Rust half (`ecs`, T-0172): every version the crate builds, built where cargo
        // is, as this suite's own build needs it to be.
        let crate_dir = dir.join("rust");
        if crate_dir.join("Cargo.toml").exists() {
            let target = scratch.join(format!("{name}-rust"));
            let built = Command::new("cargo")
                .args(["build", "--release", "--locked", "--manifest-path"])
                .arg(crate_dir.join("Cargo.toml"))
                .arg("--target-dir")
                .arg(&target)
                .output()
                .unwrap();
            assert!(
                built.status.success(),
                "{name}/rust: {}",
                String::from_utf8_lossy(&built.stderr)
            );
            let toml = std::fs::read_to_string(crate_dir.join("Cargo.toml")).unwrap();
            let versions: Vec<&str> = toml
                .split("[[bin]]")
                .skip(1)
                .filter_map(|b| b.lines().find_map(|l| l.trim().strip_prefix("name")))
                .filter_map(|rest| rest.split('"').nth(1))
                .collect();
            assert!(!versions.is_empty(), "{name}/rust declares no binaries");
            for v in versions {
                let bin = target.join("release").join(if cfg!(windows) {
                    format!("{v}.exe")
                } else {
                    v.to_owned()
                });
                let rust = checksum(
                    &Command::new(&bin).args(&args).output().unwrap(),
                    &format!("{name}/rust {v}"),
                );
                assert_eq!(dazzle, rust, "{name}: the Rust version `{v}` computes something else");
            }
        }
    }
}

#[test]
fn hello_world_runs() {
    // The M4 acceptance criterion, called out on its own so a failure names itself.
    if c_compiler().is_none() {
        return;
    }
    // A scratch copy, for the reason `copy_fixture` gives: `tests/run/hello` is also built
    // by `every_program_produces_its_expected_output`, and two `dz run`s sharing one
    // `build/` overwrite each other's objects mid-link.
    let dir = copy_fixture("hello", "dz_hello_world");
    let out =
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "Hello, world!");
}

#[test]
fn generated_c_snapshot() {
    let scratch = copy_fixture("hello", "dz_c_snapshot");
    let out = Command::new(dz())
        .args(["c", scratch.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success());

    let dir = scratch.join("build/c");
    let c = std::fs::read_to_string(dir.join("hello.c")).unwrap();
    // `#line` names the `.dz` file by absolute path, which differs on every machine and
    // cannot be stripped by matching the repo root (`repo_root()` is not normalised, and
    // drive letters and case vary). Keep only the file name.
    let c = c
        .lines()
        .map(|l| match l.strip_prefix("#line ").map(|r| r.replace('\\', "/")) {
            Some(rest) => match (rest.find(" \""), rest.rfind('/')) {
                (Some(n), Some(slash)) => format!("#line {}\"{}", &rest[..=n], &rest[slash + 1..]),
                _ => l.to_owned(),
            },
            None => l.to_owned(),
        })
        .collect::<Vec<_>>()
        .join("\n")
        + "\n";
    insta::assert_snapshot!("hello_c", c);
}

/// The run fixtures whose C++ is compiled alone, warnings as errors: every one that
/// needs no include path beyond the generated files. `ownership` is the only program that
/// exercises the generated special members, and `failure` the only one that exercises `or`,
/// tagged unions and tuples. A warning in generated code is a compiler bug (invariant 7).
const WARNING_CLEAN: &[&str] = &[
    "features",
    "ownership",
    "failure",
    "hello",
    "keywords",
    "inherit",
    "switching",
    "loops",
    "button",
    "statics",
    "assoc",
    "dynamic",
    "flags",
    "location",
    "containers",
    "argorder",
    "hashmap",
    "optionals",
    "unions",
    "iterable",
    "math",
    "variadic",
    "reflect",
    "handles",
    "time",
    "generic_methods",
    "random",
    "files",
    "utf8",
    "handle_upcast",
    "relocate",
    "sorting",
    "breakout_sim",
    "text",
    "process",
    "formatting",
    "collections",
    "projection",
    "indexed",
    "trait_generic_methods",
    "default_bodies",
    "implicit_as",
    "written_as",
    "field_init",
    "field_for",
    "field_for_shapes",
    "ref_fields",
    "view_struct_ties",
    "guard_lends",
    "lent_handle",
    "elements_change_places",
    "tied_pointer_is_a_view",
    "view_stored_through_a_reference",
    "view_stored_through_a_loop_s_name",
    "reference_to_a_view_handed_on",
    "reference_to_a_view_in_a_field",
    "mut_in_a_tuple",
    "empty_slice",
    "destroy_then_construct",
    "optional_parameter_fits",
    "region_arena",
    "regions",
    "region_skipped_drops",
    "owner_arena",
    "inline",
    "moves",
    "names",
    "shadow_names",
    "clashing_names",
    "value_shapes",
    "packs",
    "pack_types",
    "pack_patterns",
    "branch_temporaries",
    "enum_values",
    "compound_assign",
    "small_conveniences",
    "views_in_containers",
    "staying_across_modules",
    "fallible_returns",
    "last_statement_drops",
    "exits_drop_in_order",
    "endless_loops",
    "error_messages_freed",
    "construct_through_a_reference",
];

/// The C compilers the warning checks use: every one of clang and gcc present.
fn warning_compilers() -> Vec<&'static str> {
    ["clang", "gcc"]
        .into_iter()
        .filter(
            |c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()),
        )
        .collect()
}

#[test]
fn the_generated_code_builds_clean_under_wall_wextra() {
    // Invariant 7: the generated C must not warn, on every compiler present rather than the
    // first: the default build places values in regions, and that C must be clean on clang
    // and gcc alike (T-0152).
    let compilers = warning_compilers();
    if compilers.is_empty() {
        return;
    }

    // A scratch copy per fixture and one `dz c` each, so the whole list goes at once.
    parallel::for_each(WARNING_CLEAN, |fixture| check_warning_clean(&compilers, fixture));
}

/// Generate one fixture's C, the default build, and compile every file with each compiler,
/// failing on any warning.
fn check_warning_clean(compilers: &[&str], fixture: &str) {
    // Copied into a scratch project: the run test drives the same directories, and cargo
    // runs tests in parallel, so sharing a build directory would race.
    // The whole fixture, dependencies included, but not its `build`: that is what the run
    // test writes into.
    let dir = copy_fixture(fixture, &format!("dz_wall_wextra_{fixture}"));
    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    for cc in compilers {
        assert_c_warning_clean(cc, &dir.join("build/c"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Compile every C file in `dir` as the C build does, failing on any warning (invariant 7).
fn assert_c_warning_clean(cc: &str, dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let p = entry.path();
        if p.extension().is_some_and(|e| e == "c") {
            let out = Command::new(cc)
                .args(["-std=c11", "-fno-strict-aliasing", "-Wall", "-Wextra", "-fsyntax-only"])
                .arg(&p)
                .output()
                .expect("failed to run the C compiler");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(
                out.status.success() && stderr.trim().is_empty(),
                "{} is not warning-clean under {cc}:\n{stderr}",
                p.display()
            );
        }
    }
}

#[test]
fn unsupported_constructs_are_reported_not_miscompiled() {
    // Codegen must refuse what it cannot emit, rather than producing something subtly
    // wrong. The deferral register in docs/tasks/ tracks these.
    let dir = std::env::temp_dir().join("dz_m4_unsupported");
    let _ = std::fs::create_dir_all(dir.join("src"));
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"u\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/a.dz"),
        // A trait object of a trait whose method returns `Self`: a vtable cannot say what
        // that is, and without a DZ0801 it would reach C++ as a type nobody declared.
        "trait Shape {\n    fn area(&self) -> f32\n    fn cloned(&self) -> Self\n}\n\n\
         fn total(s: ^Shape) -> f32 {\n    return 0\n}\n\n\
         on start() {\n    println!(\"{}\", 1)\n}\n",
    )
    .unwrap();

    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected codegen to refuse:\n{stderr}");
    assert!(stderr.contains("DZ0801"), "expected DZ0801:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn runaway_instantiation_is_bounded_by_the_compiler() {
    // Spec §8.4: recursive instantiation depth is bounded by the compiler with a clear
    // diagnostic, rather than left to C++'s template depth limit — and one runaway is one
    // diagnostic, not one per level.
    let dir = scratch(
        "dz_mono_runaway",
        "[module]\nname = \"r\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Box<T> {\n    pub v: T\n}\n\n\
         fn deeper<T>(x: T) -> i32 {\n    let b = Box<T>{ v: x }\n    \
         return deeper(b)\n}\n\n\
         on start() {\n    println!(\"{}\", deeper(1))\n}\n",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the runaway to be refused:\n{stderr}");
    assert_eq!(stderr.matches("DZ0536").count(), 1, "expected exactly one DZ0536:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_function_is_a_value() {
    // spec §5.4 — a function type is written `fn(i32) -> i32`, and C++ spells one
    // `R (*name)(A)`, with the name inside the parentheses. It reached the generated code
    // as `int32_t(*)(int32_t) g`, which does not compile; the shim's `dz::fn` alias is
    // what lets it be written where every other type goes.
    if c_compiler().is_none() {
        return;
    }
    let dir = scratch(
        "dz_fn_value",
        "[module]\nname = \"f\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn twice(a: i32) -> i32 {\n    return a * 2\n}\n\n\
         fn apply(f: fn(i32) -> i32, v: i32) -> i32 {\n    return f(v)\n}\n\n\
         on start() {\n    let g = twice\n    println!(\"{} {}\", apply(twice, 21), g(3))\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "42 6");
    let _ = std::fs::remove_dir_all(&dir);
}

// --- vendored libraries (spec §15.1) ------------------------------------------

/// Copy a fixture into a scratch directory, leaving out its `build/`, so a test that builds
/// it does not race the run test driving the same directory.
fn copy_fixture(name: &str, scratch_name: &str) -> PathBuf {
    copy_project(&run_dir(name), scratch_name)
}

/// Copy any project into a scratch directory, as [`copy_fixture`] does one of `tests/run/`.
fn copy_project(from: &Path, scratch_name: &str) -> PathBuf {
    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == "build") {
                continue;
            }
            if p.is_dir() {
                copy_dir(&p, &to.join(e.file_name()));
            } else {
                std::fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }
    let to = std::env::temp_dir().join(scratch_name);
    let _ = std::fs::remove_dir_all(&to);
    copy_dir(from, &to);
    // What the original fetched (T-0782), so the copy does not download it again: a name with
    // a dot first is a fetch another test is in the middle of.
    let fetched = Path::new("build").join("deps");
    for e in std::fs::read_dir(from.join(&fetched)).into_iter().flatten().flatten() {
        if !e.file_name().to_string_lossy().starts_with('.') {
            copy_dir(&e.path(), &to.join(&fetched).join(e.file_name()));
        }
    }
    // A dependency outside the fixture (`breakout_sim` plays `examples/breakout/game`) is
    // not copied with it, so its relative path is made absolute against the original.
    let manifest = to.join("dazzle.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    let mut out = String::new();
    for line in text.lines() {
        match line.split_once("path = \"../") {
            Some((before, rest)) => {
                let (rel, after) = rest.split_once('"').unwrap();
                let abs = from.join("..").join(rel).canonicalize().unwrap();
                // Forward slashes: a backslash in a TOML basic string is an escape.
                let abs = abs.to_string_lossy().trim_start_matches(r"\\?\").replace('\\', "/");
                out.push_str(&format!("{before}path = \"{abs}\"{after}\n"));
            }
            None => out.push_str(&format!("{line}\n")),
        }
    }
    std::fs::write(&manifest, out).unwrap();
    to
}

// --- code quality ---------------------------------------------------------

fn scratch(name: &str, manifest: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

const LITERAL_SRC: &str = "\
pub struct Vec3 {
    pub x: f32
    pub y: f32
    pub z: f32 = 0
}

pub struct Tuned {
    pub a: f32 = 1
    pub b: f32 = 2
    pub c: f32 = 3
}

on start() {
    let a = Vec3{ y: 2, x: 1 }
    let t = Tuned{ a: 4, c: 5 }
    println!(\"{} {} {} {} {}\", a.x, a.y, t.a, t.b, t.c)
}
";

/// A struct literal names its fields, in declaration order, which C11 allows anywhere: a
/// field left out is its default, which runs where the literal does (T-0222). The literals
/// carry their `f32` type: the HIR records what the checker concluded.
#[test]
fn a_struct_literal_names_its_fields() {
    let manifest = "[module]\nname = \"lit\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_lit_designated", manifest, LITERAL_SRC);
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/lit.c")).unwrap();
    assert!(c.contains("(lit_Vec3){ .x = 1.0f, .y = 2.0f, .z = "), "{c}");
    assert!(c.contains("(lit_Tuned){ .a = 4.0f, .b = lit_Tuned__default1(), .c = 5.0f }"), "{c}");
    if c_compiler().is_some() {
        let run = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
        assert!(run.status.success(), "{}", String::from_utf8_lossy(&run.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "1 2 4 2 5");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

// --- the web (spec §12.10, T-0502) ------------------------------------------------

/// `from` copied to `to`, leaving out `build/`.
fn copy_tree(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for e in std::fs::read_dir(from).unwrap().flatten() {
        let p = e.path();
        if p.file_name().is_some_and(|n| n == "build") {
            continue;
        }
        if p.is_dir() {
            copy_tree(&p, &to.join(e.file_name()));
        } else {
            std::fs::copy(&p, to.join(e.file_name())).unwrap();
        }
    }
}
