//! End-to-end tests: Dazzle source through generated C to a running program (spec §17.5).
//!
//! These drive the real `dz` binary and invoke a real C compiler, so they are the only
//! tests that prove the whole pipeline works. Each project under `tests/run/` carries an
//! `expected.txt` holding the exact stdout its program must produce.

use std::path::{Path, PathBuf};
use std::process::Command;

#[path = "../../dz_driver/tests/parallel/mod.rs"]
mod parallel;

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

/// A library the TCC shipped with `dz` cannot build: one with CMake, or with C++ sources,
/// which `dz` builds with the system's compilers instead and says so (`beyond_tcc`). It may
/// be a dependency's, as `examples/imgui`'s are, which this held to TCC until the `windows`
/// row's TCC step failed on it (T-0755).
fn beyond_tcc(dir: &Path) -> bool {
    let cpp = |l: &str| {
        let l = l.trim_start();
        let any = |exts: &[&str]| exts.iter().any(|ext| l.contains(&format!("{ext}\"")));
        l.starts_with("sources") && any(&[".cpp", ".cc", ".cxx"])
            || l.starts_with("import") && any(&[".hpp"])
    };
    needs_cmake(dir) || manifests(dir).iter().any(|t| t.lines().any(cpp))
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

/// A command running `cl`, `DZ_CC`'s spelling of it: CI's msvc row sets `DZ_CC=cl` with no
/// Developer Prompt, so `cl.exe` is not on `PATH`, and `dz` finds it and the environment it
/// needs (`INCLUDE`, `LIB`) with `find-msvc-tools`; this does the same.
fn msvc_command(cl: &str) -> Command {
    #[cfg(windows)]
    if let Some(tool) = find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe") {
        return tool.to_command();
    }
    Command::new(cl)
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

/// `std`'s C and the runtime are compiled once per user, not once per project (T-0350): a
/// second project built from clean compiles none of them, linking the objects the first left
/// in the cache, and an optimised build, whose flags differ, compiles its own. The cache is
/// the test's own folder.
#[test]
fn the_c_build_compiles_std_once_per_user() {
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let cache = std::env::temp_dir().join(format!("dz_c_shared_std_cache_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&cache);
    let first_dir = copy_fixture("hello", "dz_c_shared_std_hello");
    let second_dir = copy_fixture("formatting", "dz_c_shared_std_formatting");
    let build = |name: &str, release: bool| {
        let dir = if name == "hello" { first_dir.clone() } else { second_dir.clone() };
        let mut cmd = Command::new(dz());
        cmd.args(["build", dir.to_str().unwrap(), "--cc", &cc]);
        if release {
            cmd.arg("--release");
        }
        let out = cmd.env("DZ_CACHE_DIR", &cache).output().expect("failed to run dz");
        assert!(out.status.success(), "{name}: {}", String::from_utf8_lossy(&out.stderr));
        dir
    };
    // Each shared object and when it was written.
    let objects = || -> Vec<(PathBuf, std::time::SystemTime)> {
        let mut found: Vec<_> = std::fs::read_dir(cache.join("c"))
            .into_iter()
            .flatten()
            .flatten()
            .flat_map(|folder| std::fs::read_dir(folder.path()).into_iter().flatten().flatten())
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "o" || e == "obj"))
            .map(|p| {
                let written = std::fs::metadata(&p).unwrap().modified().unwrap();
                (p, written)
            })
            .collect();
        found.sort();
        found
    };

    build("hello", false);
    let first = objects();
    let names: Vec<String> =
        first.iter().map(|(p, _)| p.file_stem().unwrap().to_string_lossy().into_owned()).collect();
    for shared in ["std", "std.inst", "dz_rt"] {
        assert!(names.iter().any(|n| n == shared), "{shared} is not in the cache: {names:?}");
    }
    let second = build("formatting", false);
    assert_eq!(objects(), first, "a second project compiled std or the runtime again");
    let own = std::fs::read_dir(second.join("build/c/obj")).unwrap().flatten();
    for entry in own {
        let name = entry.file_name().to_string_lossy().into_owned();
        assert!(
            !name.starts_with("std.") && !name.starts_with("dz_rt."),
            "compiled in the project: {name}"
        );
    }
    build("formatting", true);
    assert!(objects().len() > first.len(), "an optimised build linked the debug build's std");
    for dir in [&cache, &first_dir, &second_dir] {
        let _ = std::fs::remove_dir_all(dir);
    }
}

/// The TCC shipped with `dz` (T-0347), where `toolchain::bundled_tcc` looks for it: a
/// `lib/tcc/` beside the executable or beside its folder. `cargo build` bundles none; CI's
/// bundled-TCC step builds one with `tools/release.py tcc` and puts it in `target/lib/tcc/`.
fn bundled_tcc() -> Option<PathBuf> {
    let dir = Path::new(dz()).parent()?;
    let name = if cfg!(windows) { "tcc.exe" } else { "tcc" };
    [Some(dir.join("lib")), dir.parent().map(|p| p.join("lib"))]
        .into_iter()
        .flatten()
        .map(|lib| lib.join("tcc").join(name))
        .find(|tcc| tcc.is_file())
}

/// With a TCC shipped beside `dz` and no compiler named, a debug build through C is built by
/// it (T-0347), and every program of the C backend's list prints its `expected.txt`. The
/// build's stamp names the compiler it used (`fresh.rs`), which is how the test knows it was
/// TCC and not one found on the `PATH`. A library TCC cannot build, one with CMake or C++
/// sources, is a DLL of the system's compiler on Windows, and TCC builds the program (T-0779);
/// elsewhere the system's compiler builds all of it and `dz` says why. Not where no TCC is
/// bundled.
#[test]
fn the_bundled_tcc_builds_every_c_program() {
    let Some(tcc) = bundled_tcc() else {
        eprintln!("skipping: no TCC beside dz (tools/release.py tcc builds one)");
        return;
    };
    let found = projects();
    parallel::for_each(&found, |(name, dir)| {
        if needs_cmake(dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            return;
        }
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let copy = copy_fixture(name, &format!("dz_bundled_tcc_{name}"));
        // Both, so `dz` pairs the compilers itself: where TCC cannot build a library, the
        // system's C compiler and its own C++ driver build it. CI's Windows row names
        // `clang++`, which targets MSVC's runtime, and a MinGW `cc` beside it does not link.
        let out = Command::new(dz())
            .args(["run", copy.to_str().unwrap()])
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            .output()
            .expect("failed to run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        match expected.strip_prefix("panic!\n") {
            Some(lines) => {
                assert!(!out.status.success(), "{name}: expected a panic through TCC\n{stderr}");
                for line in lines.lines() {
                    assert!(
                        stderr.contains(line.trim()) || stdout.contains(line.trim()),
                        "{name}: expected output to contain {line:?} through TCC\n{stderr}"
                    );
                }
            }
            None => {
                assert!(out.status.success(), "{name}: dz run failed\n{stderr}");
                assert_eq!(stdout, expected, "{name}: stdout differs through TCC");
            }
        }
        let (by_tcc, used) = built_by(&copy, &tcc);
        // Invariant 7 holds for TCC too: a warning on the generated C, which `#line` points
        // at the program's `.dz`, is a compiler bug. A library's own C may warn as it likes.
        // A noreturn the system's headers had hidden from TCC drew one (T-0451).
        let ours: Vec<&str> =
            stderr.lines().filter(|l| l.contains(".dz:") && l.contains("warning:")).collect();
        assert!(ours.is_empty(), "{name}: TCC warns on the generated C:\n{}", ours.join("\n"));
        // Its types are aligned past what TCC keeps the stack to (T-0967). Where a C++ library
        // already rules TCC out, that is what the note says.
        if name.ends_with("_over_aligned") && (cfg!(windows) || !beyond_tcc(dir)) {
            assert!(!by_tcc, "{name}: TCC cannot align what is on the stack to 32");
            assert!(stderr.contains("is aligned to "), "{name}: no note says why\n{stderr}");
            // Asked for by name, TCC builds it all the same, and on the heap all is aligned
            // (T-0982).
            if name == "parallel_over_aligned" {
                let out = Command::new(dz())
                    .args(["run", copy.to_str().unwrap(), "--cc", tcc.to_str().unwrap()])
                    .output()
                    .expect("failed to run dz");
                assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected, "{name}");
            }
        } else if beyond_tcc(dir) && !cfg!(windows) {
            assert!(!by_tcc, "{name}: a CMake or C++ library built by the bundled TCC");
            assert!(stderr.contains("cannot build"), "{name}: no note says why not TCC\n{stderr}");
        } else {
            assert!(
                by_tcc,
                "{name}: not built by the bundled TCC {}: {used:?}\n{stderr}",
                tcc.display()
            );
        }
        let _ = std::fs::remove_dir_all(&copy);
    });
}

/// On Windows, a library TCC cannot build is a DLL of its own beside the program (T-0779). It
/// is linked again only when it changes or the program needs more of it, comes back when it was
/// deleted, and is gone from beside a program that does not use it.
#[test]
fn the_bundled_tcc_links_a_library_s_dll_only_when_it_has_to() {
    if !cfg!(windows) || bundled_tcc().is_none() {
        eprintln!("skipping: libraries are DLLs only on Windows, with a TCC beside dz");
        return;
    }
    let dir = copy_fixture("c_behind_cpp", "dz_library_dlls");
    let build = |args: &[&str]| {
        let out = Command::new(dz())
            .args(["build", dir.to_str().unwrap()])
            .args(args)
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {stderr}");
        stderr
    };
    let edit = |file: &str, from: &str, to: &str| {
        let text = std::fs::read_to_string(dir.join(file)).unwrap();
        assert!(text.contains(from), "{file} has no {from:?}");
        std::fs::write(dir.join(file), text.replace(from, to)).unwrap();
    };
    let bin = dir.join("build/c/bin");
    let (parts, other) = (bin.join("parts.dll"), bin.join("other.dll"));

    let first = build(&[]);
    assert!(first.contains("linking parts.dll") && first.contains("linking other.dll"), "{first}");
    assert!(parts.is_file() && other.is_file(), "each library is a DLL beside the program");

    // Dazzle's own code, a call to a library taken out of it included.
    edit("src/main.dz", "step {}\", parts::parts_step(21)", "stepped\"");
    let edited = build(&[]);
    assert!(!edited.contains("linking"), "an edit links no library: {edited}");

    std::fs::remove_file(&parts).unwrap();
    let again = build(&[]);
    assert!(parts.is_file() && !again.contains("linking"), "a deleted DLL is put back: {again}");

    edit("vendor/parts/other.cpp", "{1.0, 2, 3.0f}", "{1.0, 4, 3.0f}");
    let changed = build(&[]);
    assert!(
        changed.contains("linking other.dll") && !changed.contains("linking parts.dll"),
        "a changed library alone is linked: {changed}"
    );

    build(&["--release"]);
    assert!(!parts.exists() && !other.exists(), "a release build has its libraries inside it");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Whether the build in `project` compiled its program with `compiler`, as its stamps say
/// (`fresh.rs`), and the compilers they name.
fn built_by(project: &Path, compiler: &Path) -> (bool, Vec<String>) {
    let used: Vec<String> = std::fs::read_dir(project.join("build/c/obj/dz"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().ends_with(".stamp"))
        .filter_map(|e| std::fs::read_to_string(e.path()).ok())
        .flat_map(|s| {
            s.lines().filter(|l| l.starts_with("cxx ")).map(str::to_owned).collect::<Vec<_>>()
        })
        .collect();
    // As paths, which compare equal whichever separator Windows spelled them with.
    let by = used.iter().any(|l| l.rsplit('\t').next().is_some_and(|p| Path::new(p) == compiler));
    (by, used)
}

/// With no compiler named, the bundled TCC builds every example whose libraries it can, the
/// ones with a window included, and a library it cannot build is one `dz` says so of: a
/// self-contained install builds the examples on Windows with no compiler of its own
/// (T-0720). TCC's own Windows headers were Windows Server 2003's, and it built three of
/// them. Windows only for now: on Linux the bundled TCC reads the system's headers, and
/// whether it builds the windowed examples there has not been checked.
#[test]
fn the_bundled_tcc_builds_every_c_example() {
    let Some(tcc) = bundled_tcc() else {
        eprintln!("skipping: no TCC beside dz (tools/release.py tcc builds one)");
        return;
    };
    if !cfg!(windows) {
        return;
    }
    let mut by_tcc = Vec::new();
    for (name, dir) in example_projects() {
        // A CMake or C++ library goes to the system's compilers, which `every_example_builds`
        // builds it with, and the run corpus holds what `dz` says of it.
        if beyond_tcc(&dir) {
            continue;
        }
        let copy = copy_project(&dir, &format!("dz_bundled_tcc_example_{name}"));
        let expected = std::fs::read_to_string(dir.join("expected.txt")).ok();
        let verb = if expected.is_some() { "run" } else { "build" };
        let out = Command::new(dz())
            .args([verb, copy.to_str().unwrap()])
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{name}: dz {verb} failed with no compiler named\n{stderr}");
        if let Some(expected) = expected {
            assert_eq!(
                normalise(&String::from_utf8_lossy(&out.stdout)),
                normalise(&expected),
                "{name}: its output through TCC is not its expected.txt"
            );
        }
        let (by, used) = built_by(&copy, &tcc);
        if stderr.contains("which the TCC shipped with dz cannot build") {
            assert!(!by, "{name}: dz said TCC cannot build it, and TCC built it: {used:?}");
        } else {
            assert!(by, "{name}: not built by the bundled TCC {}: {used:?}", tcc.display());
            by_tcc.push(name);
        }
        let _ = std::fs::remove_dir_all(&copy);
    }
    // The ones the bug was about, so a recipe that turns them away from TCC is noticed.
    for name in ["breakout", "raylib", "rgfw", "sokol"] {
        assert!(by_tcc.iter().any(|n| n == name), "{name} was not built by TCC: {by_tcc:?}");
    }
}

/// On Linux the bundled TCC links with the system's C library, from a package a desktop
/// install may leave out (`libc6-dev`, `glibc-devel`), and a build without it says so and
/// what to install, rather than that a library the program asked for is missing (T-0347).
/// `-Wl,-nostdlib` keeps TCC out of the system's library folders, so `libm.so` is not
/// found, as on such a machine: the headers are still there, which `std` needs first.
#[test]
fn the_bundled_tcc_says_what_to_install_without_the_c_librarys_files() {
    if !cfg!(target_os = "linux") {
        return;
    }
    let Some(_) = bundled_tcc() else {
        eprintln!("skipping: no TCC beside dz (tools/release.py tcc builds one)");
        return;
    };
    let copy = copy_fixture("argorder", "dz_bundled_tcc_no_libc");
    let out = Command::new(dz())
        .args(["run", copy.to_str().unwrap()])
        .env_remove("DZ_CC")
        .env_remove("DZ_CXX")
        .env_remove("DZ_CFLAGS")
        .env("DZ_LDFLAGS", "-Wl,-nostdlib")
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    assert!(!out.status.success(), "linked without the C library\n{stderr}");
    for said in [
        "the C library's files a program is linked with are not installed",
        "sudo apt install libc6-dev",
        "sudo dnf install glibc-devel",
        "sudo pacman -S glibc",
    ] {
        assert!(stderr.contains(said), "expected {said:?}\n{stderr}");
    }
    assert!(
        !stderr.contains("recipe's `lib_dirs`"),
        "taken for a library of the program\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&copy);
}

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
fn main() {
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
fn main() {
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
fn main() {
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

fn main() {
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
        .args(["--cases", "120", "--batch", "120", "--seed", "1", "--cc", &cc, "--dz", dz()])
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

/// The examples, guarded. Most open a window or an audio device, so none can carry an
/// `expected.txt`; without this, M7b's own criterion would go
/// untested — a break in `import cpp`, in a `[cpp.libs]` recipe, in the single-header
/// `header =` form, in callbacks or in `[cpp.instantiate]` would pass green — and an
/// example could rot unnoticed, as the pre-spec sketches once did. `dz build` exercises
/// all of it — libclang reading the headers, the library's own sources compiling, the link
/// — and stops short of the window.
#[test]
fn every_example_builds() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let found = example_projects();
    assert!(found.len() >= 3, "expected the examples under examples/, found {found:?}");
    // The libraries are fetched with git by `dz build` itself, at the commits each example's
    // `dazzle.lock` pins (spec §15.1), so the first run needs the network.
    for (name, dir) in found {
        if needs_cmake(&dir) && !have_cmake() {
            eprintln!("skipping {name}: it builds a library with CMake, which is not installed");
            continue;
        }
        // One that runs without a window, such as `jolt`, says what it prints in an
        // `expected.txt`, and is run too (T-0010).
        let expected = std::fs::read_to_string(dir.join("expected.txt")).ok();
        let verb = if expected.is_some() { "run" } else { "build" };
        let out = Command::new(dz())
            .args([verb, dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: dz {verb} failed\n{said}{}", packages(&said));
        if let Some(expected) = expected {
            assert_eq!(
                normalise(&String::from_utf8_lossy(&out.stdout)),
                normalise(&expected),
                "{name}: its output is not its expected.txt"
            );
        }
    }
}

/// raylib's binding, `dazzle-lang/raylib` at the commit `examples/raylib` pins, checks with
/// nothing but what awaits review, and passes its own tests: its vector methods, which need
/// no window (T-0685, spec §15.2). It is held here as well as in its own repository because
/// it is a change to `dz` that would break it.
#[test]
fn the_raylib_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/raylib", "https://github.com/dazzle-lang/raylib");
}

/// SDL 2's binding, `dazzle-lang/sdl2` at the commit `examples/imgui` pins, as raylib's
/// (T-0740): its tests run on SDL's `dummy` video driver, which needs no display.
#[test]
fn the_sdl2_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/imgui", "https://github.com/dazzle-lang/sdl2");
}

/// Dear ImGui's binding, `dazzle-lang/imgui` at the commit `examples/imgui` pins, as raylib's
/// (T-0741): its tests run frames headless, with no backend.
#[test]
fn the_imgui_binding_checks_and_passes_its_tests() {
    binding_checks_and_passes_its_tests("examples/imgui", "https://github.com/dazzle-lang/imgui");
}

/// The binding at `url`, at the commit the example at `example` pins, checks with nothing but
/// what awaits review, and `dz test` passes on it, in a copy so its build is not written into
/// the checkout.
/// What to install, where a build stopped at a header of the system's own: a window needs
/// OpenGL's and X11's, which a Linux machine need not have (T-0869).
fn packages(said: &str) -> &'static str {
    let missing = |what: &str| {
        said.lines().any(|l| {
            l.contains(what) && l.contains("o such file") || {
                l.contains(what) && (l.contains("file not found") || l.contains("Could NOT find"))
            }
        })
    };
    if cfg!(target_os = "linux") && ["GL/", "X11"].iter().any(|w| missing(w)) {
        "\nOpenGL's or X11's headers are not installed. On Debian and Ubuntu: sudo apt-get install \
         libgl1-mesa-dev libx11-dev libxrandr-dev libxinerama-dev libxcursor-dev libxi-dev \
         libxext-dev libxfixes-dev libxss-dev libxtst-dev"
    } else {
        ""
    }
}

fn binding_checks_and_passes_its_tests(example: &str, url: &str) {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let example = repo_root().join(example);
    let out = Command::new(dz()).args(["fetch", example.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "dz fetch failed\n{}", String::from_utf8_lossy(&out.stderr));
    let pins = locked(&example);
    let (_, commit) = pins.iter().find(|(u, _)| u == url).expect("the example pins the binding");
    let checkout = dz_project::fetch::checkout_dir(&example, url, commit);
    let name = url.rsplit('/').next().unwrap();
    let dir = std::env::temp_dir().join(format!("dz_{name}_binding_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&checkout, &dir);
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success() && !said.contains("error["), "{said}");
    let other = said.matches("warning[").count() - said.matches("warning[DZ0328]").count();
    assert_eq!(other, 0, "a warning other than one awaiting review\n{said}");
    let out = Command::new(dz()).args(["test", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        out.status.success(),
        "dz test failed\n{}{said}{}",
        String::from_utf8_lossy(&out.stdout),
        packages(&said)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every example whose library has a recipe for the web builds for the web (T-0504, T-0506):
/// breakout and the roguelike, raylib through Emscripten, the roguelike with threads. Ignored
/// without Emscripten, and run by CI's `web` job; what each does in a page was checked by
/// hand, in Firefox.
#[test]
#[ignore]
fn every_web_example_builds_for_the_web() {
    // An example's raylib recipe is its binding's, fetched with git, and read from a
    // checkout a fresh machine has only once something fetched it: fetching for the web is
    // the work the build below starts with.
    for (name, dir) in example_projects() {
        let text = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap_or_default();
        if text.contains("{ git = \"") {
            let out = Command::new(dz())
                .args(["fetch", "--target", "web", dir.to_str().unwrap()])
                .output()
                .unwrap();
            assert!(
                out.status.success(),
                "{name}: dz fetch --target web failed\n{}",
                String::from_utf8_lossy(&out.stderr)
            );
        }
    }
    let web: Vec<(String, PathBuf)> = example_projects()
        .into_iter()
        .filter(|(_, dir)| manifests(dir).iter().any(|m| m.contains(".target.web]")))
        .collect();
    let names: Vec<&str> = web.iter().map(|(name, _)| name.as_str()).collect();
    assert!(names.contains(&"breakout") && names.contains(&"roguelike"), "{names:?}");
    for (name, dir) in web {
        let out = Command::new(dz())
            .args(["build", "--target", "web", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(
            out.status.success(),
            "{name}: dz build --target web failed\n{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let page = dir.join("build/web/index.html");
        assert!(page.is_file(), "{name}: no {}", page.display());
    }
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

/// T-0898: a C++ library with no source of its own still has wrappers, which are C++. On Windows
/// they were linked beside the objects of the TCC shipped with `dz`, which no linker there reads.
#[test]
fn a_cpp_library_that_is_only_a_header_builds() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_cpp_header_only",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         lib = { cpp = \"lib\" }\nstd = { open = true }\n\n[cpp.libs.lib]\n\
         root = \"vendor\"\ninclude_dirs = [\".\"]\nimport = [\"lib.hpp\"]\nkeeps = []\n",
        "fn main() {\n    let mut c = lib::Counter(5)\n    println!(\"{}\", c.next())\n}\n",
    );
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(
        dir.join("vendor/lib.hpp"),
        "class Counter {\npublic:\n    int n;\n    Counter(int from) : n(from) {}\n    \
         int next() { return ++n; }\n};\n",
    )
    .unwrap();
    // With no compiler named, which is what went wrong, and with the row's own.
    for named in [false, true] {
        for mode in ["--debug", "--release"] {
            let mut cmd = Command::new(dz());
            cmd.args(["run", dir.to_str().unwrap(), mode]);
            if !named {
                // Its flags too: they are for the compiler the row names, `/WX` on msvc's.
                cmd.env_remove("DZ_CC").env_remove("DZ_CXX").env_remove("DZ_CFLAGS");
            }
            let out = cmd.output().expect("failed to run dz");
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{mode}, a compiler named: {named}\n{stderr}");
            assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "6", "{mode}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0757: a project's C++ wrappers are compiled once, however its path is spelt. `dz build`
/// in the project and `dz build <its absolute path>`, which the editor's F5 runs, spelt the
/// recipe's include folder two ways, and every wrapper was compiled again, minutes of them.
#[test]
fn a_project_s_wrappers_are_compiled_once_by_any_spelling_of_its_path() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("cppthrow", "dz_wrap_spelling");
    let parent = dir.parent().unwrap();
    let build_in = |cwd: &std::path::Path, arg: &str| {
        let out = Command::new(dz())
            .current_dir(cwd)
            .args(["build", arg])
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        stderr
    };
    let build = |arg: &str| build_in(parent, arg);
    let first = build("dz_wrap_spelling");
    assert!(first.contains("wrapping"), "the first build compiled no wrapper\n{first}");
    let second = build(dir.to_str().unwrap());
    assert!(!second.contains("wrapping"), "the absolute path compiled them again\n{second}");
    // Through a symbolic link, named from inside it, where the working folder comes back
    // resolved, and by the link's own path: two spellings again, which macOS's temporary
    // folder, a link to `/private/var`, gave every test until the flags resolved links.
    #[cfg(unix)]
    {
        let link = dir.with_file_name("dz_wrap_spelling_link");
        let _ = std::fs::remove_file(&link);
        std::os::unix::fs::symlink(&dir, &link).unwrap();
        let inside = build_in(&link, ".");
        assert!(!inside.contains("wrapping"), "the link compiled them again\n{inside}");
        let named = build(link.to_str().unwrap());
        assert!(!named.contains("wrapping"), "the link's path compiled them again\n{named}");
        let _ = std::fs::remove_file(&link);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A C++ exception that reaches Dazzle is a panic at the call (D-0149): `tests/run/cppthrow`
/// panics on a `std::exception` by itself, and here, built with `ODD`, on one that is not,
/// which has no `what()` to show.
#[test]
fn a_cpp_exception_that_is_not_a_std_exception_is_a_panic() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("cppthrow", "dz_cpp_odd_throw");
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), "--flag", "ODD"])
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected a panic\n{stderr}");
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "");
    assert!(
        stderr.contains("panic: C++ exception from `thrower::odd_throw`, not a std::exception"),
        "{stderr}"
    );
    assert!(stderr.contains("src/main.dz:6"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0369: `tests/run/cpphazards` ends at an exception from `operator+`; each of its flags
/// ends it at another panic at the C++ boundary instead, every one a Dazzle panic at the
/// Dazzle call (D-0149): a callback that panics while C++ calls it, an exception thrown once
/// a callback returned, one from `operator==`, one from a default constructor called, one
/// from a destructor (T-0385), one from a default constructor run for a declaration with
/// no value (T-0368), and an enum value none of its variants has, reaching a `switch`
/// (T-0379).
#[test]
fn cpp_hazards_panic_where_each_flag_says() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    // A destructor or a default constructor the C runs where no call is written has no
    // location to give (T-0385, T-0368).
    let cases = [
        ("CALLBACK_PANICS", "panic: callback refused 2", Some("src/main.dz:53")),
        (
            "THROWS_AFTER_CALLBACK",
            "panic: C++ exception from `hz::call_throwing_after`: after the callback returned 2",
            Some("src/main.dz:297"),
        ),
        (
            "THROWS_IN_EQ",
            "panic: C++ exception from `hz::ThrowsOps::operator==`: a negative compared",
            Some("src/main.dz:301"),
        ),
        (
            "THROWS_IN_DEFAULT",
            "panic: C++ exception from `hz::ThrowsDefault`: no default today",
            Some("src/main.dz:304"),
        ),
        (
            "THROWS_IN_DTOR",
            "panic: C++ exception from `hz::ThrowsInDtor::~ThrowsInDtor`: from a destructor",
            None,
        ),
        (
            "THROWS_IN_DEFAULT_LET",
            "panic: C++ exception from `hz::ThrowsDefault`: no default today",
            None,
        ),
        // T-0379: a value none of the enum's variants has panics at the `switch`, where it
        // would fall through every case and leave the result unset.
        ("BAD_ENUM", "panic: `9` is none of `Color`'s variants", Some("src/main.dz:316")),
    ];
    let dir = copy_fixture("cpphazards", "dz_cpp_hazard_flags");
    for (flag, message, at) in cases {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), "--flag", flag])
            .output()
            .expect("failed to run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{flag}: expected a panic\n{stderr}");
        assert!(stdout.ends_with("destroyed 1"), "{flag}: the rest ran first\n{stdout}");
        assert!(stderr.contains(message), "{flag}: {stderr}");
        if let Some(at) = at {
            assert!(stderr.contains(at), "{flag}: {stderr}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Integer overflow wraps in every build (spec §5.1, 18.63), including at `-O2`, where an
/// optimiser assuming signed overflow never happens would fold `x + 1 > x` to `true`. And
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
        "fn grows(x: i32) -> bool {\n    return x + 1 > x\n}\n\nfn find(n: i32) -> i32? {\n    if n > 0 {\n        return n\n    }\n    return none\n}\n\nunsafe fn first(n: i32) -> i32 {\n    return unsafe { find(n) or unreachable }\n}\n\nunsafe fn checked(n: i32) -> i32 {\n    return find(n) or unreachable\n}\n\nfn main() {\n    let max: i32 = 2147483647\n    let small = 250u8\n    let v = find(3) or unreachable\n    let w = unsafe { find(4) or unreachable }\n    let f = unsafe { first(5) }\n    let g = unsafe { checked(6) }\n    println!(\"{} {} {} {} {} {} {}\", max + 1, grows(max), small + 10, v, w, f, g)\n}\n",
    );
    for mode in ["--debug", "--release", "--shipping"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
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

/// `+`, `-` and `*` wrap without leaning on `-fwrapv`, which `cl.exe` does not have (T-0255):
/// signed and narrow operands are computed in an unsigned type at least as wide as `int`.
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
        "struct Counter {\n    pub n: i32\n}\n\nfn half_of_double(x: i32) -> i32 {\n    return x * 2 / 2\n}\n\nfn negate(x: i32) -> i32 {\n    return -x\n}\n\nfn top() -> u16 {\n    return 65535\n}\n\nfn spin(x: i32) -> i32 {\n    while x < 10 {}\n    return x\n}\n\nfn main() {\n    let max: i32 = 2147483647\n    let min: i32 = -2147483648\n    let w = top()\n    let mut c = Counter { n: max }\n    c.n += 1\n    let mut m = max\n    m *= 2\n    println!(\"{} {} {} {} {}\", half_of_double(max), negate(min), w * w, c.n, m)\n    println!(\"{}\", spin(10))\n    loop {\n        println!(\"once\")\n        break\n    }\n}\n",
    );
    for mode in ["--debug", "--release"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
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
        assert!(!body("void wrap__main_(void)").contains("DZ_LOOP_ALIVE()"), "{mode}\n{c}");
    }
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
    let source = "struct Loud {\n    pub id: i32 = 0\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nimpl Clone for Loud {\n    fn clone(&mut self, other: &Self) {\n        id = other.id\n    }\n}\n\nstruct Pair {\n    pub n:    i32 = 5\n    pub loud: Loud\n}\n\nunion Shape {\n    Empty {}\n    Holds { loud: Loud }\n}\n\nstatic KEPT: Loud = Loud{ id: 9 }\n\nfn made() -> Loud {\n    let l = Loud{ id: 5 }\n    return l\n}\n\nfn either(c: bool) -> Loud {\n    let x = Loud{ id: 6 }\n    let y = Loud{ id: 7 }\n    if c {\n        return x\n    }\n    return y\n}\n\nfn main() {\n    let a = Loud{ id: 1 }\n    let b = a\n    let p = Pair{ loud: Loud{ id: 2 } }\n    let s = Shape::Holds{ loud: Loud{ id: 3 } }\n    let c = Loud{ id: 4 }\n    let m = made()\n    let e = either(true)\n    switch s {\n        case Empty { println!(\"empty\") }\n        case Holds(&h) { println!(\"{} {} {} {} {} {} {} {}\", b.id, p.n, p.loud.id, h.loud.id, c.id, KEPT.id, m.id, e.id) }\n    }\n}\n";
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
/// 5, T-0129): `MIN / -1` wraps and `MIN % -1` is 0, a shift count is taken modulo the width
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
        "fn minus_one() -> i32 {\n    return -1\n}\n\nfn forty() -> i32 {\n    return 40\n}\n\nfn huge() -> f64 {\n    return 1e20\n}\n\nfn nan() -> f64 {\n    return 0.0 / 0.0\n}\n\nfn zero() -> i32 {\n    return 0\n}\n\nfn main() {\n    let min: i32 = -2147483648\n    let m8: i8 = -128\n    let neg: i8 = -1\n    println!(\"{} {} {} {}\", min / minus_one(), min % minus_one(), m8 / neg, m8 % neg)\n    println!(\"{} {} {} {}\", 1 << forty(), 1u8 << 9u8, -1 << 3, min << 1)\n    println!(\"{} {} {}\", huge() as i32, (-huge()) as i32, nan() as i32)\n    println!(\"{} {} {}\", 300.7 as u8, (-5.5) as u8, 7 / 2)\n    let mut x = 100\n    x /= minus_one()\n    x %= 7\n    println!(\"{}\", x)\n    println!(\"{}\", 10 / zero())\n}\n",
    );
    for mode in ["--debug", "--release"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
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
        assert!(c.contains("dz_div_i32(10, arith__zero(), &dz_l_"), "{mode}\n{c}");
        assert!(c.contains("x = dz_div_i32("), "{mode}: `x /= …`\n{c}");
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
        "fn find(xs: &List<i32>, v: i32) -> usize? {\n    for i in 0..xs.len() {\n        if xs[i] == v {\n            return i\n        }\n    }\n    return none\n}\n\nfn main() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    let i = find(&xs, 99) or unreachable\n    println!(\"found {}\", i)\n}\n",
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
        ("recursion", format!("{deep}fn main() {{\n    println!(\"{{}}\", depth(0))\n}}\n")),
        (
            "large_frame",
            "fn main() {\n    let mut big: [16777216]u64\n    big[16777215] = 5\n    println!(\"{}\", big[16777215])\n}\n".to_owned(),
        ),
        (
            "spawned",
            format!(
                "{deep}fn run() {{\n    println!(\"{{}}\", depth(0))\n}}\n\nfn main() {{\n    let mut t = spawn(run)\n    t.join()\n}}\n"
            ),
        ),
        // After the thread's function has returned, in the drop of a thread-local static:
        // a thread `join` is waiting for keeps its guard to its very end (T-0534). The sleep
        // is so that `join` is waiting before the thread ends.
        (
            "thread_static_drop",
            format!(
                "{deep}struct Deep {{\n    pub n: u64 = 0\n}}\n\nimpl Drop for Deep {{\n    fn drop(&mut self) {{\n        println!(\"{{}}\", depth(n))\n    }}\n}}\n\n#[thread_local]\nstatic DEEP: Deep = Deep{{}}\n\nfn run() {{\n    DEEP.n = 1\n    Time::sleep(Duration::from_millis(50))\n}}\n\nfn main() {{\n    let mut t = spawn(run)\n    t.join()\n}}\n"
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

/// `for i in a..` counts up to its type's largest value and panics at the step past it,
/// where there is no next number: it does not wrap to `MIN` or `0` (spec §10.4, T-0051).
/// Signed and unsigned, debug and release.
#[test]
fn an_open_range_panics_past_its_largest_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"past_max\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    for ty in ["i8", "u8"] {
        let source = format!(
            "fn main() {{\n    for b in 125 as {ty}.. {{\n        println!(\"{{}}\", b)\n    }}\n}}\n"
        );
        let dir = scratch(&format!("dz_open_range_{ty}"), manifest, &source);
        for mode in [None, Some("--release")] {
            let mut cmd = Command::new(dz());
            cmd.args(["run", dir.to_str().unwrap()]);
            cmd.args(mode);
            let out = cmd.output().expect("failed to run dz");
            let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
            let stderr = String::from_utf8_lossy(&out.stderr);
            let max = if ty == "i8" { 127 } else { 255 };
            let counted: Vec<String> = (125..=max).map(|n: i32| n.to_string()).collect();
            assert!(!out.status.success(), "{ty} {mode:?}: expected a panic\n{stdout}{stderr}");
            assert_eq!(stdout.lines().collect::<Vec<_>>(), counted, "{ty} {mode:?}");
            assert!(
                stderr.contains("a range with no end counted past its type's largest value")
                    && stderr.contains("main.dz:2"),
                "{ty} {mode:?}: {stderr}"
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A formatting macro writes each argument with a direct `Format::format` call, through no
/// vtable — a pointer's through what it points at — and an argument that looks into a
/// temporary is written before the temporary is dropped (spec §12.9, D-0080). The first
/// is checked in the generated C++, where only the program's own file is looked at: `std`
/// still declares the trait object type.
#[test]
fn formatting_dispatches_statically_and_keeps_temporaries() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_static_format",
        "[module]\nname = \"statics\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Loud {\n    pub label: String\n\n    pub fn text(&self) -> &str in self.label@text {\n        return self.label.as_str()\n    }\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", self.label)\n    }\n}\n\nfn make(s: &str) -> Loud {\n    return Loud{ label: String(s) }\n}\n\nfn main() {\n    let n = 7\n    let p: ^i32 = &n\n    println!(\"{} {} {}\", make(\"a\").text(), make(\"b\").text(), p)\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    // Which temporary C++ drops first is its business; that both outlive the line is not.
    // `make`'s moved-from `Loud`s are dropped too, reset to an empty label (§6.4).
    let mut lines: Vec<&str> = stdout.lines().filter(|l| l.trim_end() != "drop").collect();
    assert_eq!(lines.first(), Some(&"a b 7"), "{stdout}");
    lines.sort_unstable();
    assert_eq!(lines, ["a b 7", "drop a", "drop b"], "{stdout}");
    let cpp = std::fs::read_to_string(dir.join("build/c/statics.c")).unwrap();
    assert!(!cpp.contains("Format__dyn"), "a formatting call went through a vtable:\n{cpp}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `if let` and `or` on an `Rc` take a guard, a strong `Rc` of their own, only where something
/// in the guard's block could replace the handle; elsewhere the handle's own count keeps the
/// value alive and no count changes (spec §14.5, T-0002). `tests/run/rc_guards` pins what the
/// program does either way; this pins which of its functions keep a guard, on the C, so the
/// guard cannot silently come back where nothing needs it, or go where something does.
#[test]
fn a_guard_is_left_out_only_where_nothing_replaces_the_handle() {
    let dir = copy_fixture("rc_guards", "dz_rc_guards_cpp");
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/rc_guards.c")).unwrap();
    // A function's definition, from its signature's line to the brace that closes it.
    let body = |name: &str| -> &str {
        let open = c
            .lines()
            .find(|l| l.contains(&format!("rc_guards__{name}(")) && l.trim_end().ends_with('{'))
            .unwrap_or_else(|| panic!("no definition of `{name}` in\n{c}"));
        let start = c.find(open).unwrap();
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        &c[start..end]
    };
    // A guard is a strong `Rc` of its own; without one, `_guard` points at the handle.
    let guarded = |name: &str| body(name).contains("__Nullable__guard(");
    for name in ["total", "widen", "width_of"] {
        assert!(!guarded(name), "`{name}` replaces no handle, yet takes a guard:\n{}", body(name));
        assert!(body(name).contains("* _guard = "), "`{name}`:\n{}", body(name));
    }
    for name in ["replaced", "sprite_replaced", "reset_by_a_call", "moved_out", "local_replaced"] {
        assert!(
            guarded(name),
            "`{name}` may replace its handle, yet takes no guard:\n{}",
            body(name)
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#[inline]` puts a copy of a body in each file that calls it, `static`, where the call
/// can be inlined (spec §12.8, T-0153); a body without it is defined once. Pinned on the C,
/// since the program prints the same either way. (An associated constant, which the C++
/// output put in its header, is defined once: link-time optimisation inlines it.)
#[test]
fn an_inline_body_is_copied_into_each_file_that_calls_it() {
    let dir = scratch(
        "dz_inline_header",
        "[module]\nname = \"inl\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "#[inline]\nfn twice(x: i32) -> i32 {\n    return x * 2\n}\n\nfn thrice(x: i32) -> i32 {\n    return x * 3\n}\n\nstruct Box2 {\n    pub const SIDE: i32 = 2\n\n    #[inline]\n    pub fn area(&self) -> i32 {\n        return 4\n    }\n}\n\nfn main() {\n    println!(\"{} {} {}\", twice(1), thrice(1), Box2{}.area())\n}\n",
    );
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let source = std::fs::read_to_string(dir.join("build/c/inl.c")).unwrap();
    assert!(source.contains("\nstatic DZ_INLINE int32_t inl__twice(int32_t x) {"), "{source}");
    assert!(source.contains("\nstatic DZ_INLINE int32_t inl_Box2__area("), "{source}");
    // Without the attribute, the body is defined once, for every file.
    assert!(source.contains("\nint32_t inl__thrice(int32_t x) {"), "{source}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An instance of another module's generic keeps that module's `#[inline]`: `List<i32>` is
/// emitted by the program, `List::index` is written `#[inline]` in `std`, and its body is
/// copied into the program's file with the loop that calls it. Apart from the loop, clang
/// left a sum over a `List` unvectorized, eight times slower than the same sum over a slice
/// (T-0214). In an optimised build a constructor that only stores its parameters is copied
/// too, which `SliceIter`'s, started by every `for &x in list`, needs; and so is any small
/// function or method but `std`'s non-generic ones (T-0523), while a larger one stays out of
/// line.
#[test]
fn another_modules_inline_reaches_its_instances() {
    let dir = scratch(
        "dz_inline_instances",
        "[module]\nname = \"inst\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Stored {\n    m_a: i32 = 0\n\n    pub Stored(a: i32) {\n        m_a = a\n    }\n\n    pub fn a(&self) -> i32 {\n        return m_a\n    }\n}\n\nstruct Doubled {\n    m_a: i32 = 0\n\n    pub Doubled(a: i32) {\n        m_a = a * 2\n    }\n\n    pub fn a(&self) -> i32 {\n        return m_a\n    }\n}\n\nfn sum(xs: &List<i32>) -> i32 {\n    let mut t = 0\n    for i in 0..xs.len() {\n        t += xs[i]\n    }\n    for &x in xs {\n        t += x\n    }\n    return t\n}\n\nfn main() {\n    let mut xs = List<i32>()\n    xs.push(3)\n    println!(\"{} {} {}\", sum(&xs), Stored(1).a(), Doubled(1).a())\n}\n",
    );
    let emit = |mode: &str| {
        let out = Command::new(dz())
            .args(["c", mode, dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
        (read("inst.c"), read("inst.inst.c"))
    };

    let (source, instances) = emit("--debug");
    assert!(source.contains("\nstatic DZ_INLINE size_t std_List_1_i32__len("), "{source}");
    // A constructor that only stores its parameters is copied in an optimised build only.
    assert!(instances.contains("\nstd_SliceIter_1_i32 std_SliceIter_1_i32__new0("), "{instances}");
    assert!(source.contains("\ninst_Stored inst_Stored__new0(int32_t a) {"), "{source}");

    let (source, instances) = emit("--release");
    // Written `#[inline]`, so every call is inlined (D-0107): `DZ_INLINE`, always-inline.
    // A constructor that only stores its parameters is copied without the attribute, and
    // left to the C compiler.
    for body in [
        "\nstatic DZ_INLINE int32_t* std_List_1_i32__Index_usize__index(",
        "\nstatic DZ_INLINE size_t std_List_1_i32__len(",
        "\nstatic inline std_SliceIter_1_i32 std_SliceIter_1_i32__new0(",
        "\nstatic DZ_INLINE bool std_SliceIter_1_i32__Iterate__valid(",
        "\nstatic inline inst_Stored inst_Stored__new0(int32_t a) {",
    ] {
        assert!(source.contains(body), "not copied: {body}\n{source}");
    }
    assert!(!instances.contains("std_List_1_i32__Index_usize__index("), "{instances}");
    assert!(!instances.contains("std_SliceIter_1_i32__new0(sl_i32 slice) {"), "{instances}");
    // A small function or method, fewer than 40 expressions as written, is copied in an
    // optimised build and left to the C compiler (T-0523): a constructor that does more than
    // store, an instance's method, a function of the program's.
    for body in [
        "\nstatic inline inst_Doubled inst_Doubled__new0(int32_t a) {",
        "\nstatic inline void std_List_1_i32__grow_to(",
        "\nstatic inline int32_t inst__sum(",
    ] {
        assert!(source.contains(body), "not copied: {body}\n{source}");
    }
    // A method of the instance that is not small is still defined once, out of line; and so
    // is `std`'s own function that is not generic, small or not (`std::sub`).
    assert!(instances.contains("\nvoid std_List_1_i32__move_to("), "{instances}");
    assert!(source.contains("\ndz_str std__sub(dz_str s, size_t from, size_t to);"), "{source}");
    assert!(!source.contains("std__sub(dz_str s, size_t from, size_t to) {"), "{source}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Every index of a `List` in a loop is checked, whether or not the loop grows it: `dst` is
/// shorter than `src`, and the write past its end panics in every build, naming its line. (The C++ output
/// indexed such a loop's lists through slices taken before it, T-0215; the C output reaches
/// its speed without, and the check is `List`'s own.)
#[test]
fn a_viewed_list_is_still_bounds_checked() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_viewed_bounds",
        "[module]\nname = \"viewed\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn scale(dst: &mut List<i32>, src: &List<i32>) {\n    for i in 0..src.len() {\n        dst[i] = src[i] * 3\n    }\n}\n\nfn grow(xs: &mut List<i32>) kills xs@items {\n    let n = xs.len()\n    for i in 0..n {\n        xs.push(xs[i])\n    }\n}\n\nfn main() {\n    let mut src = List<i32>()\n    let mut dst = List<i32>()\n    for i in 0..3 {\n        src.push(i)\n        dst.push(0)\n    }\n    grow(&mut src)\n    scale(&mut dst, &src)\n    println!(\"unreached {}\", dst[0])\n}\n",
    );
    for mode in ["--debug", "--release"] {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), mode])
            .output()
            .expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{mode}: expected a panic\n{stderr}");
        assert!(
            stderr.contains("index 3 is out of bounds for a List of length 3"),
            "{mode}: {stderr}"
        );
        // At the caller's line, `dst[i] = …`, not at `List`'s check in `std` (invariant 5,
        // T-0576): the index operator takes the caller's `#location`.
        assert!(stderr.contains("at src/main.dz:3:9"), "{mode}: {stderr}");
        assert!(!String::from_utf8_lossy(&out.stdout).contains("unreached"), "{mode}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `std` method given a position that does not exist panics naming the line that called
/// it, as `b[i]` does (spec §14.4, T-0648): each call is on line 4 of its program.
#[test]
fn a_bad_position_panics_at_the_callers_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let list = "let mut xs = List<i32>()\n    xs.push(1)";
    let cases = [
        (
            "remove_at",
            list,
            "let v = xs.remove_at(5)\n    println!(\"{}\", v)",
            "List::remove_at 5",
        ),
        (
            "swap_remove_at",
            list,
            "let v = xs.swap_remove_at(5)\n    println!(\"{}\", v)",
            "List::swap_remove_at 5",
        ),
        ("insert_at", list, "xs.insert_at(5, 2)", "List::insert_at 5"),
        ("remove_range", list, "xs.remove_range(0, 5)", "List::remove_range of 0..5"),
        ("swap", list, "xs.swap(0, 5)", "List::swap of 0 and 5"),
        ("insert_slice_at", list, "xs.insert_slice_at(5, &[2, 3])", "List::insert_slice_at 5"),
        (
            "map_key_at",
            "let mut m = HashMap<i32, i32>()\n    m.insert(1, 2)",
            "println!(\"{}\", m.key_at(999) == none)",
            "slot 999 is out of bounds",
        ),
        (
            "slot_key_at",
            "let mut m = SlotMap<i32>()\n    m.insert(1)",
            "let k = m.key_at(5)\n    println!(\"{}\", k.index())",
            "SlotMap::key_at 5",
        ),
        (
            "mat4_row",
            "let m = Mat4::identity()\n    let r = 7",
            "println!(\"{}\", m.row(r).x)",
            "row 7 of a Mat4",
        ),
    ];
    for (name, setup, call, message) in cases {
        let dir = scratch(
            &format!("dz_bad_position_{name}"),
            "[module]\nname = \"position\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
            &format!("fn main() {{\n    {setup}\n    {call}\n}}\n"),
        );
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), "--debug"])
            .output()
            .expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{name}: expected a panic\n{stderr}");
        assert!(stderr.contains(message), "{name}: {stderr}");
        assert!(stderr.contains("at src/main.dz:4:"), "{name}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A field of a temporary is not a place (spec §12.9). When an earlier argument makes a
/// formatting call hoist its arguments into variables, `v.lerp(w, t).x` has to be hoisted
/// as its value: hoisted as an address it pointed into a `Vec3` that died with the
/// statement, which `tests/run/math` printed as garbage under g++ with optimisation on
/// Linux only. The emitted C is checked, since undefined behaviour need not show.
#[test]
fn a_field_of_a_temporary_is_hoisted_as_a_value() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_field_of_temporary",
        "[module]\nname = \"hoisted\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn main() {\n    let x = Vec3{ x: 1, y: 0, z: 0 }\n    let y = Vec3{ x: 0, y: 1, z: 0 }\n    println!(\"{} {} {}\", x.distance(y) * x.distance(y), x.lerp(y, 0.5).x, x == y)\n}\n",
    );
    let out = Command::new(dz())
        .args(["run", "--release", dir.to_str().unwrap()])
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // `sqrt(2)` squared in `f32` is 1.9999999, which `{}` writes in full (D-0101).
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "1.9999999 0.5 false");
    let c = std::fs::read_to_string(dir.join("build/c/hoisted.c")).unwrap();
    let hoisted = c.lines().find(|l| l.contains("= std_Vec3__lerp(")).expect("the lerp call");
    // Hoisted it is — the arguments before `x == y` are — into a local of the function,
    // which lives to the end of its block: the field's address is taken of that.
    assert!(hoisted.trim_start().starts_with("std_Vec3 t_"), "not held:\n{hoisted}");
    let _ = std::fs::remove_dir_all(&dir);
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
         fn main() !-> void {\n    let held = Held{ n: 1 }\n    \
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

/// A module may be named after anything the runtime declares in `namespace dz` — `panic`,
/// `str`, `index` — since C++ refuses a namespace and a function of one name in one scope.
/// A module called `overflow` once failed to compile against the shim's `dz::overflow`.
#[test]
fn a_module_may_share_a_name_with_the_runtime() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_runtime_names",
        "[module]\nname = \"panic\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstr = { path = \"str\" }\n",
        "fn main() {\n    println!(\"{}\", str::index(4))\n}\n",
    );
    std::fs::create_dir_all(dir.join("str/src")).unwrap();
    std::fs::write(
        dir.join("str/dazzle.toml"),
        "[module]\nname = \"str\"\nsources = [\"src/**/*.dz\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("str/src/lib.dz"),
        "pub fn index(n: i32) -> i32 {\n    return n * 2\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "8");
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
        "fn main() {\n    println!(\"out {}\", 1)\n    eprintln!(\"err {:x}\", 255)\n    print!(\"a\")\n    eprint!(\"b{{}}\")\n    println!(\"\")\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "out 1\na");
    let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
    assert!(stderr.ends_with("err ff\nb{}"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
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
fn main() {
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
        "fn main() {\n    println!(\"Hello, world!\")\n}\n",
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
    let main = "fn main() {\n    let args = Process::args()\n    for i in 1..args.len() {\n        println!(\"[{}]\", args[i])\n    }\n}\n";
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

/// Debug information names real files (spec §16.3): the standard library, which is compiled
/// into `dz`, is written into the shared cache, and every `#line` naming it points there —
/// indented ones inside generated lambdas included — so a debugger can open what it steps
/// into. A panic's location still reads `<std>/collections/list.dz`.
#[test]
fn line_directives_name_files_a_debugger_can_open() {
    let dir = scratch(
        "dz_debug_lines",
        "[module]\nname = \"lines\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn main() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    println!(\"{}\", xs.len())\n}\n",
    );
    // The copies are in the cache every project shares (T-0182), which this test puts in
    // its own folder.
    let cache = dir.join("cache");
    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env("DZ_CACHE_DIR", &cache)
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut named = Vec::new();
    for entry in std::fs::read_dir(dir.join("build/c")).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        for line in text.lines().filter(|l| l.trim_start().starts_with("#line ")) {
            assert!(!line.contains("<std>"), "{}: {line}", entry.path().display());
            if line.ends_with("/std/collections/list.dz\"") {
                named.push(line.rsplit('"').nth(1).unwrap().to_owned());
            }
        }
    }
    assert!(!named.is_empty(), "the standard library's own code carries `#line`s naming the copy");
    let copy = PathBuf::from(&named[0]);
    assert!(copy.starts_with(&cache), "{} is not in the cache", copy.display());
    assert!(named.iter().all(|n| *n == named[0]), "one copy: {named:?}");
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the standard library is written out"),
        dz_project::std_source(Path::new("<std>/collections/list.dz")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `#line` names its source by its full path, however the project was named: by a
/// relative path or by its full one. So a debugger started from another directory finds it,
/// and the directives do not change with how the project was spelled (T-0012 found it).
/// A panic's location still says the path as it was given, which is the program's output.
#[test]
fn line_directives_name_sources_by_their_full_path() {
    let dir = scratch(
        "dz_named_paths",
        "[module]\nname = \"named\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn main() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    println!(\"{}\", xs.len())\n}\n",
    );
    // As the current directory reports it: macOS reaches its temporary directory through a
    // link. (Not on Windows, where this adds a `\\?\` prefix no current directory has.)
    let dir = if cfg!(windows) { dir } else { std::fs::canonicalize(&dir).unwrap() };
    let cache = dir.join("cache");
    let generate = |cwd: &Path, path: &str| {
        let out = Command::new(dz())
            .current_dir(cwd)
            .args(["c", path])
            .env("DZ_CACHE_DIR", &cache)
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(dir.join("build/c/named.c")).unwrap();
        text.lines().filter(|l| l.starts_with("#line ")).collect::<Vec<_>>().join("\n")
    };
    let relative = generate(dir.parent().unwrap(), "dz_named_paths");
    let absolute = generate(Path::new("/"), dir.to_str().unwrap());
    let full = dir.display().to_string().replace('\\', "/");
    assert!(relative.contains(&format!("\"{full}")), "{relative}");
    assert_eq!(relative, absolute);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Where a release build cannot link with LTO, it is built again without, and that
/// is remembered: the next build, even of a project built from clean, does not try (T-0183).
/// A link that fails for want of a definition fails without it too, and is not remembered.
/// The compiler is a script around the real one that fails a link with LTO, as clang does
/// where the system's linker has no LLVM plugin.
#[cfg(unix)]
#[test]
fn a_toolchain_that_cannot_link_with_lto_is_remembered() {
    use std::os::unix::fs::PermissionsExt;
    let Some(real) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let dir = scratch(
        "dz_no_lto",
        "[module]\nname = \"nolto\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noptimize = \"release\"\n",
        "fn main() {\n    println!(\"linked\")\n}\n",
    );
    let script = dir.join("cc.sh");
    std::fs::write(
        &script,
        format!(
            "#!/bin/sh\nlto=0; link=1\n\
             for a in \"$@\"; do case \"$a\" in -flto=*) lto=1;; -c|-x|--version) link=0;; esac; done\n\
             [ $lto = 1 ] && echo lto >> \"{log}\"\n\
             if [ $link = 1 ] && [ -n \"$MISSING\" ]; then echo 'undefined reference to `f'\"'\" >&2; exit 1; fi\n\
             if [ $link = 1 ] && [ $lto = 1 ]; then echo 'error: LTO requires -fuse-ld=lld' >&2; exit 1; fi\n\
             exec {real} \"$@\"\n",
            log = dir.join("lto.log").display()
        ),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cache = dir.join("cache");
    let build = |missing: bool| {
        let _ = std::fs::remove_dir_all(dir.join("build"));
        let _ = std::fs::remove_file(dir.join("lto.log"));
        let mut cmd = Command::new(dz());
        cmd.args(["run", "--cc", script.to_str().unwrap(), dir.to_str().unwrap()]);
        cmd.env("DZ_CACHE_DIR", &cache);
        if missing {
            cmd.env("MISSING", "1");
        }
        let out = cmd.output().expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        let tried = std::fs::read_to_string(dir.join("lto.log")).unwrap_or_default();
        (out.status.success(), stderr, tried.lines().count())
    };

    // A missing definition: a failure, and LTO is tried again next time.
    let (ok, stderr, _) = build(true);
    assert!(!ok && stderr.contains("could not find"), "{stderr}");
    let (ok, stderr, tried) = build(false);
    assert!(ok, "{stderr}");
    assert!(tried > 0, "LTO was not tried again after a missing definition");
    assert!(stderr.contains("could not link with `-flto="), "{stderr}");
    // Remembered: a build from clean compiles nothing with it.
    let (ok, stderr, tried) = build(false);
    assert!(ok, "{stderr}");
    assert_eq!(tried, 0, "LTO was tried again: {stderr}");
    assert!(stderr.contains("to try again"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A release build with clang links with ThinLTO, and a shipping one with full LTO
/// (T-0292). g++ has no ThinLTO, and its `-flto=auto` runs in parallel already.
#[cfg(unix)]
#[test]
fn release_takes_thin_lto_with_clang_and_shipping_full() {
    use std::os::unix::fs::PermissionsExt;
    let Some(real) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let version =
        Command::new(&real).arg("--version").output().expect("failed to ask the compiler");
    let clang = String::from_utf8_lossy(&version.stdout).contains("clang");
    let dir = scratch(
        "dz_thin_lto",
        "[module]\nname = \"thin\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn main() {\n    println!(\"linked\")\n}\n",
    );
    // The compiler, which writes down each command it runs.
    let log = dir.join("commands.log");
    let script = dir.join("cc.sh");
    std::fs::write(
        &script,
        format!("#!/bin/sh\necho \"$*\" >> \"{}\"\nexec {real} \"$@\"\n", log.display()),
    )
    .unwrap();
    std::fs::set_permissions(&script, std::fs::Permissions::from_mode(0o755)).unwrap();
    for (mode, thin) in [("--release", clang), ("--shipping", false)] {
        let _ = std::fs::remove_file(&log);
        let out = Command::new(dz())
            .args(["run", mode, "--cc", script.to_str().unwrap(), dir.to_str().unwrap()])
            .env_remove("DZ_CFLAGS")
            .env_remove("DZ_LDFLAGS")
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        // The link it ran, flag by flag.
        let commands = std::fs::read_to_string(&log).unwrap();
        let link = commands.lines().find(|l| l.contains("bin/thin")).expect("the link");
        assert_eq!(link.contains("-flto=thin"), thin, "{mode} with {real}:\n{link}");
        assert_eq!(link.contains("-flto=auto"), !thin, "{mode} with {real}:\n{link}");
    }
    let _ = std::fs::remove_dir_all(&dir);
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
                  #[test]\nfn also_passes() {}\n\nfn main() {}\n";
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
         print!(\"no line break\")\n    panic!(\"on purpose\")\n}\n\nfn main() {}\n",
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
                  fn main() {\n    println!(\"{}\", work(4))\n}\n";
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
        .args(["run", "--timings", dir.to_str().unwrap()])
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

/// A `switch` on a union with no `default` makes its last arm C's `default` (T-0222): the
/// checker proved the arms exhaustive, and testing the tag again gave the compiler a branch
/// that cannot be taken, 3% of `raytrace`'s time. An enum's switch keeps its last test,
/// since an enum from C can hold a value no variant names: that value reaches the default,
/// which panics (T-0379).
#[test]
fn a_union_switch_ends_in_else() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_switch_else",
        "[module]\nname = \"switching\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "union Shape {\n    Circle { r: f32 }\n    Square { side: f32 }\n    Tri { b: f32, h: f32 }\n}\n\nenum Dir {\n    Left\n    Right\n}\n\nfn area(s: &Shape) -> f32 {\n    switch s {\n        case Circle(&c) {\n            return c.r * c.r * 3\n        }\n        case Square(&q) {\n            return q.side * q.side\n        }\n        case Tri(&t) {\n            return t.b * t.h / 2\n        }\n    }\n}\n\nfn sign(d: Dir) -> i32 {\n    switch d {\n        case Left {\n            return -1\n        }\n        case Right {\n            return 1\n        }\n    }\n}\n\nfn main() {\n    println!(\"{} {} {}\", area(&Shape::Tri{ b: 2, h: 3 }), area(&Shape::Square{ side: 2 }), sign(Dir::Right))\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(stdout.trim(), "3 4 1");
    let c = std::fs::read_to_string(dir.join("build/c/switching.c")).unwrap();
    let body = |name: &str| {
        let start = c
            .match_indices(&format!(" switching__{name}("))
            .map(|(i, _)| i)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .expect(name);
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        c[start..end].lines().filter(|l| !l.starts_with("#line")).collect::<Vec<_>>().join("\n")
    };
    let area = body("area");
    assert!(area.contains("    default:\n    case 2:"), "the last arm is the default:\n{area}");
    let sign = body("sign");
    let after = sign.split("default:").nth(1).unwrap_or("");
    let panics =
        after.trim_start().trim_start_matches('{').trim_start().starts_with("dz_panic_enum(");
    assert!(sign.contains("case 1:") && panics, "an enum's last arm is tested:\n{sign}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A location a function passes is a constant it declares once, at its top, and the
/// runtime's checks take it by reference, so a check stores nothing until it fails (T-0220).
/// The panic still names the line the check is on.
#[test]
fn a_checks_location_is_a_constant_of_its_function() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_location_constant",
        "[module]\nname = \"located\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn pick(xs: &[]i32, i: usize, d: i32) -> i32 {\n    return xs[i] / d + xs[i + 1] / d\n}\n\nfn main() {\n    let xs: [3]i32 = [10, 20, 30]\n    println!(\"{}\", pick(&xs, 0, 5))\n    println!(\"{}\", pick(&xs, 2, 5))\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "the second pick reads past the end");
    assert_eq!(stdout.trim(), "6");
    assert!(stderr.contains("main.dz:2:"), "the panic names the line of the index:\n{stderr}");
    let c = std::fs::read_to_string(dir.join("build/c/located.c")).unwrap();
    let start = c.find("located__pick(sl_i32 xs, size_t i, int32_t d) {").unwrap();
    let pick = &c[start..start + c[start..].find("\n}\n").unwrap()];
    // Two indexes and two divisions, each division starting where its index does: two
    // places, so two constants, each passed twice by its address.
    let mut names: Vec<&str> = pick
        .match_indices("&dz_l_")
        .map(|(i, _)| &pick[i + 1..i + 1 + "dz_l_".len() + 16])
        .collect();
    assert_eq!(names.len(), 4, "{pick}");
    names.sort();
    names.dedup();
    assert_eq!(names.len(), 2, "{pick}");
    for n in names {
        assert!(c.contains(&format!("static const dz_SourceLocation {n} = ")), "{n}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A union whose payload owns memory is built in place, its tag and then each field, and a
/// moved-from one is left at its default, the first variant, so dropping it drops nothing
/// (T-0231, spec §6.4): `Held`'s default runs no code.
#[test]
fn a_moved_union_is_left_plain_and_a_variant_is_built_in_place() {
    let dir = scratch(
        "dz_union_moves",
        "[module]\nname = \"moves\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "union Tree {\n    Leaf { value: i32 }\n    Node { left: Box<Tree>, right: Box<Tree> }\n}\n\nstruct Noisy {\n    pub id: i32 = 0\n}\n\nimpl Drop for Noisy {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nunion Held {\n    Empty {}\n    Full { n: Noisy }\n}\n\nfn main() {\n    let mut t = Tree::Leaf{ value: 1 }\n    t = Tree::Node{ left: Box<Tree>(t), right: Box<Tree>(Tree::Leaf{ value: 2 }) }\n    let h = Held::Full{ n: Noisy{ id: 3 } }\n    let g = h\n}\n",
    );
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/moves.c")).unwrap();
    // Without the `#line` each statement of a line has (T-0739).
    let c: String =
        c.lines().filter(|l| !l.starts_with("#line ")).map(|l| format!("{l}\n")).collect();
    assert!(c.contains("    t_4.tag = 1;\n    t_4.u.v1.left = "), "built in place:\n{c}");
    assert!(c.contains("dz_reset__moves_Held(&h);"), "the moved-from union is reset:\n{c}");
    let reset = "void dz_reset__moves_Held(moves_Held* v) {\n    *v = dz_default__moves_Held();";
    assert!(c.contains(reset), "to its default:\n{c}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#[inline]` inlines every call in an optimised build (spec §12.8, D-0107, r137): the body
/// is written `DZ_INLINE`, always-inline. Not in a debug build, which inlines nothing; and
/// not a function that can reach itself through calls to `#[inline]` ones, directly or
/// through another, which C cannot inline into itself and GCC refuses to force. Each
/// builds with both compilers, and runs.
#[test]
fn inline_forces_every_call_in_an_optimised_build() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_inline_always",
        "[module]\nname = \"inlined\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "#[inline]\npub fn twice(x: i64) -> i64 {\n    return x * 2\n}\n\n#[inline]\npub fn fact(n: i64) -> i64 {\n    if n <= 1 {\n        return 1\n    }\n    return n * fact(n - 1)\n}\n\n#[inline]\npub fn even(n: i64) -> bool {\n    if n == 0 {\n        return true\n    }\n    return odd(n - 1)\n}\n\n#[inline]\npub fn odd(n: i64) -> bool {\n    if n == 0 {\n        return false\n    }\n    return even(n - 1)\n}\n\nfn main() {\n    println!(\"{} {} {}\", twice(21), fact(5), even(10))\n}\n",
    );
    let compilers: Vec<&str> = ["clang", "gcc"]
        .into_iter()
        .filter(
            |c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()),
        )
        .collect();
    for cc in compilers {
        for mode in ["--release", "--debug"] {
            let out = Command::new(dz())
                .args(["run", mode, "--cc", cc, dir.to_str().unwrap()])
                .env_remove("DZ_CFLAGS")
                .output()
                .unwrap();
            let stderr = String::from_utf8_lossy(&out.stderr);
            assert!(out.status.success(), "{cc} {mode}: {stderr}");
            assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "42 120 true");
            // `DZ_INLINE` is always-inline where the compiler optimises (`__OPTIMIZE__`), and
            // plain `inline` in a debug build, so the C is the same in both.
            let c = std::fs::read_to_string(dir.join("build/c/inlined.c")).unwrap();
            let forced = |f: &str| {
                c.contains(&format!("static DZ_INLINE int64_t inlined__{f}("))
                    || c.contains(&format!("static DZ_INLINE bool inlined__{f}("))
            };
            assert!(forced("twice"), "{cc} {mode}:\n{c}");
            for f in ["fact", "even", "odd"] {
                assert!(!forced(f), "{f} reaches itself ({cc} {mode}):\n{c}");
            }
        }
    }
    // `cl.exe` defines no `__OPTIMIZE__`, so an optimised build passes `/DDZ_OPTIMIZE`, which
    // makes `DZ_INLINE` `__forceinline` (T-0353). Where `DZ_CC` is `cl` (CI's msvc row): the
    // release build runs, warning-clean under `/WX`, and the C compiled as that build
    // compiles it leaves no call to `twice` in the listing, while `fact`, never forced, may.
    if let Some(cl) = c_compiler()
        .filter(|c| Path::new(c).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl")))
    {
        let out = Command::new(dz())
            .args(["run", "--release", dir.to_str().unwrap()])
            .env("DZ_CFLAGS", "/WX")
            .output()
            .unwrap();
        assert!(out.status.success(), "cl --release: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "42 120 true");
        let listing = dir.join("listing");
        std::fs::create_dir_all(&listing).unwrap();
        let out = msvc_command(&cl)
            .args(["/nologo", "/c", "/std:c11", "/experimental:c11atomics", "/utf-8", "/O2"])
            .args(["/DDZ_OPTIMIZE", "/FAs"])
            .arg(format!("/Fa{}\\", listing.display()))
            .arg(format!("/Fo{}\\", listing.display()))
            .arg(dir.join("build/c/inlined.c"))
            .output()
            .unwrap();
        assert!(out.status.success(), "cl /FAs: {}", String::from_utf8_lossy(&out.stdout));
        let asm = std::fs::read_to_string(listing.join("inlined.asm")).unwrap();
        let calls: Vec<&str> =
            asm.lines().filter(|l| l.contains("call") && l.contains("inlined__twice")).collect();
        assert!(calls.is_empty(), "`twice` is forced, yet called:\n{}", calls.join("\n"));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A function whose body can never return is `DZ_NORETURN` in C (T-0240): `List`'s failing
/// bounds check calls one, and without the attribute g++ assumed the call returned, having
/// changed any memory, after every check, 18% of `ecs`'s time. Not a function with a
/// `return` anywhere in it, or whose last statement can complete, where C would make the
/// attribute undefined behaviour. One with a result is too, but for msvc (T-0713).
#[test]
fn a_function_that_never_returns_is_noreturn() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_noreturn",
        "[module]\nname = \"failing\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn fail(i: usize) {\n    panic!(\"bad {}\", i)\n}\n\nfn spin() {\n    loop {\n        fail(1)\n    }\n}\n\nfn maybe(i: usize) {\n    if i > 5 {\n        return\n    }\n    panic!(\"small {}\", i)\n}\n\nfn checks(i: usize) -> usize {\n    if i > 3 {\n        fail(i)\n    }\n    return i\n}\n\nfn none_yet() -> i32 {\n    panic!(\"not yet\")\n}\n\nfn main() {\n    maybe(9)\n    println!(\"{}\", checks(2))\n    if checks(2) == 5 {\n        println!(\"{}\", none_yet())\n    }\n    if checks(3) == 4 {\n        spin()\n    }\n    fail(7)\n}\n",
    );
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "`fail(7)` panics");
    assert_eq!(stdout, "2");
    assert!(stderr.contains("bad 7"), "{stderr}");
    // A formatted panic is a function C does not know never returns, so each such body
    // ends saying it cannot be reached: without it, clang's `-Winvalid-noreturn`.
    for cc in warning_compilers() {
        assert_c_warning_clean(cc, &dir.join("build/c"));
    }
    let c = std::fs::read_to_string(dir.join("build/c/failing.c")).unwrap();
    for f in ["fail(size_t i)", "spin(void)"] {
        assert!(c.contains(&format!("DZ_NORETURN void failing__{f};")), "{f}:\n{c}");
        assert!(c.contains(&format!("DZ_NORETURN void failing__{f} {{")), "{f}:\n{c}");
    }
    for f in ["maybe(", "checks("] {
        assert!(!c.contains(&format!("DZ_NORETURN void failing__{f}")), "{f}:\n{c}");
        assert!(!c.contains(&format!("DZ_NORETURN size_t failing__{f}")), "{f}:\n{c}");
        assert!(!c.contains(&format!("DZ_NORETURN_VALUE size_t failing__{f}")), "{f}:\n{c}");
    }
    // One with a result says so in a spelling msvc leaves out, since it warns that a
    // `noreturn` function has a non-void type (C4646, T-0713).
    assert!(c.contains("DZ_NORETURN_VALUE int32_t failing__none_yet(void) {"), "{c}");
    let _ = std::fs::remove_dir_all(&dir);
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
        "struct Shape {\n    pub virtual fn area(&self) -> i32\n}\n\nstruct Square : Shape {\n    pub side: i32 = 0\n    pub name: String = String(\"a name long enough to be on the heap\")\n\n    pub override fn area(&self) -> i32 {\n        return side * side\n    }\n}\n\nimpl Drop for Square {\n    fn drop(&mut self) {\n        println!(\"drop {}\", side)\n    }\n}\n\nfn main() {\n    let mut shapes = List<Box<Shape>>()\n    shapes.push(Box<Square>(Square{ side: 3 }))\n    shapes.push(Box<Square>(Square{ side: 4 }))\n    for &s in shapes {\n        if let &x = s {\n            println!(\"{}\", x.area())\n        }\n    }\n}\n",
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

fn main() {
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

/// What a move leaves behind is never dropped (spec §6.4, §6.5; T-0231, T-0618): of `Noisy`,
/// whose `drop` prints, neither the local `n` moved into `push` nor `push`'s parameter moved
/// into the list; nor a `!->` result a value was taken out of, which no program names. A
/// failing call's result holds a default value, which the failing branch destroys: `Pre`'s
/// allocates, and nothing leaks; nor does a `continue` that leaves before the move.
#[test]
fn a_moved_out_value_leaves_no_husk_to_destroy() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_husks",
        "[module]\nname = \"husks\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        HUSKS_SRC,
    );
    let out =
        Command::new(dz()).args(["run", "--track-memory", dir.to_str().unwrap()]).output().unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
    assert_eq!(stdout, "3 2 a tag long enough to be on the heap\n1 0\nshelved 1\ndrop 5");
    let _ = std::fs::remove_dir_all(&dir);
}

const HUSKS_SRC: &str = "\
struct Rec {
    pub name: String
    pub tags: List<String>
}

struct Pre {
    pub text: String = String(\"a default long enough to be on the heap\")
}

struct Noisy {
    pub id: i32 = 0
}

impl Drop for Noisy {
    fn drop(&mut self) {
        println!(\"drop {}\", id)
    }
}

fn make(n: i32) !-> Rec {
    if n < 0 {
        return error(\"no record {}\", n)
    }
    let name = String(\"a name long enough to be on the heap\")
    let mut tags = List<String>()
    tags.push(String(\"a tag long enough to be on the heap\"))
    return Rec{ name: name, tags: tags }
}

fn make_pre(n: i32) !-> Pre {
    if n < 0 {
        return error(\"no pre {}\", n)
    }
    let s = String(\"a text long enough to be on the heap\")
    return Pre{ text: s }
}

fn make_noisy(id: i32) !-> Noisy {
    return Noisy{ id: id }
}

fn gather(n: i32) !-> List<Rec> {
    let mut out = List<Rec>()
    for i in 0..n {
        let r = make(i) or return
        out.push(r)
    }
    return out
}

fn collect_some(n: i32) !-> List<Rec> {
    let mut out = List<Rec>()
    for i in 0..n {
        let r = make(i) or return
        if i == 1 {
            continue
        }
        out.push(r)
    }
    return out
}

fn first_pre(n: i32) !-> usize {
    let p = make_pre(n) or return
    let mut kept = List<Pre>()
    kept.push(p)
    return kept.len()
}

fn shelve_noisy(shelf: &mut List<Noisy>) !-> void kills shelf@items {
    let n = make_noisy(5) or return
    shelf.push(n)
}

fn main() {
    let all = gather(3) or unreachable
    let some = collect_some(3) or unreachable
    println!(\"{} {} {}\", all.len(), some.len(), all[2].tags[0])
    let a = first_pre(1) or 0
    let b = first_pre(-1) or 0
    println!(\"{} {}\", a, b)
    let mut shelf = List<Noisy>()
    shelve_noisy(&mut shelf) or unreachable
    println!(\"shelved {}\", shelf.len())
}
";

const SHARED_COUNTS_SRC: &str = r#"struct Texture {
    pub width: i32
}

struct Mesh {
    pub points: i32
}

/// Reached only through an `Rc<Scene>`'s value, whose handles a pass may clone.
struct Scene {
    pub mesh: Rc<Mesh>
}

/// Used on one thread only.
struct Icon {
    pub size: i32
}

struct Sprite {
    pub texture: Rc<Texture>
    pub x: i32
}

fn main() {
    let tex = Rc<Texture>(Texture{ width: 4 })
    let mut sprites = List<Sprite>()
    for i in 0..4 {
        sprites.push(Sprite{ texture: tex.clone(), x: i })
    }
    let scene = Rc<Scene>(Scene{ mesh: Rc<Mesh>(Mesh{ points: 3 }) })
    let mut sums = List<i64>()
    for _ in 0..4 {
        sums.push(0)
    }
    parallel for k, &mut s in sums.indexed() {
        if let &t = sprites[k].texture {
            s = (t.width + sprites[k].x) as i64
        }
        if let &sc = scene {
            if let &m = sc.mesh {
                s += m.points as i64
            }
        }
    }
    let icon = Rc<Icon>(Icon{ size: 2 })
    let again = icon.clone()
    let size = if let &i = again { i.size } else { 0 }
    println!("{} {} {} {}", sums[0], sums[3], size, icon.count())
}
"#;

const SHARED_COUNTS_GENERIC_SRC: &str = r#"struct Icon {
    pub size: i32
}

/// What each pass is lent is a `T`, which may hold any `Rc`.
fn touch<T: Send>(xs: &mut List<T>) lends xs {
    parallel for &mut x in xs {
        blackbox(&mut x)
    }
}

fn main() {
    let icon = Rc<Icon>(Icon{ size: 2 })
    let mut xs = List<i32>()
    xs.push(1)
    touch(&mut xs)
    let size = if let &i = icon { i.size } else { 0 }
    println!("{} {}", size, icon.count())
}
"#;

/// A debug build's panic prints the stack (spec §9.8, T-0577): each Dazzle function running,
/// innermost first, at the line it had reached, `std`'s too. An optimised build prints none.
/// A loop's statement writes its line each time round, so `main`'s line is the call's.
#[test]
fn a_debug_panic_prints_each_function_and_its_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"traced\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let source = "fn deepest(xs: &List<i32>, i: usize) -> i32 {
    let n = xs.len()
    return xs[i + n]
}

fn middle(xs: &List<i32>) -> i32 {
    let a = 1
    let b = deepest(xs, 2)
    return a + b
}

fn main() {
    let mut xs = List<i32>()
    xs.push(1)
    for i in 0..2 {
        if i == 1 {
            println!(\"{}\", middle(&xs))
        }
        xs.push(2)
    }
}
";
    let dir = scratch("dz_traced", manifest, source);
    let run = |release: bool| {
        let mut args = vec!["run"];
        if release {
            args.push("--release");
        }
        args.push(dir.to_str().unwrap());
        let out = Command::new(dz()).args(&args).output().unwrap();
        assert!(!out.status.success(), "it panics");
        String::from_utf8_lossy(&out.stderr).replace('\r', "")
    };
    let debug = run(false);
    let stack =
        &debug[debug.find("stack, innermost first:\n").unwrap_or_else(|| panic!("{debug}"))..];
    let ours: Vec<&str> = stack.lines().filter(|l| l.contains("traced::")).collect();
    assert_eq!(
        ours,
        [
            "  traced::deepest at src/main.dz:3",
            "  traced::middle at src/main.dz:8",
            "  traced::main at src/main.dz:17",
        ],
        "{debug}"
    );
    assert!(stack.contains("  std::List::index at <std>/collections/list.dz:"), "{debug}");
    let release = run(true);
    assert!(release.contains("panic: index 4 is out of bounds"), "{release}");
    assert!(!release.contains("stack"), "{release}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A condition made only of compile-time queries is decided per instance, and only the
/// branch it takes is in the C (spec §8.3, T-0630): `tests/run/folded_branches`' dead text is
/// nowhere in its build, and a comparison of `size`, the C compiler's to know, stays.
#[test]
fn a_branch_a_compile_time_query_rules_out_is_not_emitted() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let copy = copy_fixture("folded_branches", "dz_folded_branches");
    let out = Command::new(dz()).args(["build", copy.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c: String = std::fs::read_dir(copy.join("build/c"))
        .unwrap()
        .flatten()
        .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
        .map(|e| std::fs::read_to_string(e.path()).unwrap())
        .collect();
    assert!(!c.contains("never written"), "a dead branch was emitted");
    assert!(c.contains("written for a copyable type"));
    assert!(c.contains("sizeof(std_String) >"), "the size comparison is the C compiler's");
    let _ = std::fs::remove_dir_all(&copy);
}

/// An `Rc`'s counts are atomic only for a type whose values parallel code reaches (spec
/// §22.4, T-0278): through a pass's own reads, and through another `Rc`'s value, but not a
/// type used on one thread only. A generic body's pass reaching a type parameter makes every
/// count atomic, since what each instance holds is not worked out. Read from the C, where
/// each instance has only the branch its `counted_across_threads(T)` takes; ThreadSanitizer's run of
/// `tests/run/parallel_rc` is what shows the atomic ones are enough.
#[test]
fn rc_counts_are_atomic_only_for_what_parallel_code_reaches() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = |name: &str| {
        format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n"
        )
    };
    let atomic = |dir: &Path, module: &str, ty: &str| -> bool {
        let head = format!("bool std__rc_release__{module}_{ty}(size_t* count) {{");
        let c: String = std::fs::read_dir(dir.join("build/c"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
            .map(|e| std::fs::read_to_string(e.path()).unwrap())
            .collect();
        let at = c.find(&head).unwrap_or_else(|| panic!("no {head}"));
        // Only the branch the instance takes is emitted (spec §8.3, T-0630): the atomic
        // release, or the plain one.
        let body = &c[at..at + c[at..].find("\n}\n").unwrap_or_else(|| panic!("{ty}: no end"))];
        body.contains("rc_count_release")
    };
    let run = |name: &str, source: &str, expected: &str| -> PathBuf {
        let dir = scratch(&format!("dz_{name}"), &manifest(name), source);
        let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected, "{name}");
        dir
    };

    let dir = run("shared_counts", SHARED_COUNTS_SRC, "7 10 2 2");
    for (ty, want) in [("Texture", true), ("Scene", true), ("Mesh", true), ("Icon", false)] {
        assert_eq!(atomic(&dir, "shared_counts", ty), want, "{ty}");
    }
    let _ = std::fs::remove_dir_all(&dir);

    let dir = run("shared_counts_generic", SHARED_COUNTS_GENERIC_SRC, "2 1");
    assert!(atomic(&dir, "shared_counts_generic", "Icon"), "a generic pass leaves Icon plain");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A by-value parameter the body moves on, on every path, is used where it is (T-0234):
/// the body's own binding, which fixes when a parameter drops under every ABI, cost a
/// second move of every element pushed to a `List`. Not one the body only reads or moves on
/// one path, which still drops at the body's end, nor one holding a `drop` of the program's
/// own, which would run on the emptied parameter at a time the ABI chooses
/// (`tests/run/discarded_move` holds that order).
#[test]
fn a_parameter_moved_on_is_used_in_place() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = scratch(
        "dz_param_in_place",
        "[module]\nname = \"shelving\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "struct Loud {\n    pub id:  i32\n    m_owned: own ^mut i32 = null\n\n    pub Loud(id: i32) {\n        self.id = id\n    }\n}\n\nimpl Drop for Loud {\n    fn drop(&mut self) {\n        println!(\"drop {}\", id)\n    }\n}\n\nfn shelve(name: String, shelf: &mut List<String>) kills shelf@items sends name to shelf {\n    shelf.push(name)\n}\n\nfn shelve_loud(l: Loud, shelf: &mut List<Loud>) kills shelf@items sends l to shelf {\n    shelf.push(l)\n}\n\nfn measure(name: String) -> usize {\n    return name.byte_len()\n}\n\nfn shelve_some(name: String, shelf: &mut List<String>, keep: bool) kills shelf@items sends name to shelf {\n    if keep {\n        shelf.push(name)\n    }\n}\n\nfn main() {\n    let mut shelf = List<String>()\n    shelve(String(\"a name long enough to be on the heap\"), &mut shelf)\n    shelve_some(String(\"another that is on the heap as well\"), &mut shelf, true)\n    shelve_some(String(\"and one dropped where it was passed\"), &mut shelf, false)\n    println!(\"{} {} {}\", shelf.len(), shelf[1], measure(String(\"four\")))\n    let mut loud = List<Loud>()\n    shelve_loud(Loud(7), &mut loud)\n    println!(\"shelved\")\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", "--track-memory", dir.to_str().unwrap()]).output().unwrap();
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("leak"), "{stderr}");
    let lines: Vec<&str> = stdout.lines().collect();
    assert_eq!(lines.first(), Some(&"2 another that is on the heap as well 4"), "{stdout}");
    assert_eq!(lines.last(), Some(&"drop 7"), "{stdout}");
    let c = std::fs::read_to_string(dir.join("build/c/shelving.c")).unwrap();
    let body = |name: &str| {
        let start = c
            .match_indices(&format!(" shelving__{name}("))
            .map(|(i, _)| i)
            .find(|&i| c[i..].lines().next().is_some_and(|l| l.ends_with('{')))
            .expect(name);
        let end = c[start..].find("\n}\n").map_or(c.len(), |e| start + e);
        c[start..end].to_owned()
    };
    // Moved on in place: not reset, and not dropped at the end. Under `--track-memory` the
    // reset left out fills it with `0xDD` instead (T-0371), which is no use of it.
    let shelve = body("shelve");
    let used: Vec<&str> = shelve.lines().filter(|l| !l.contains("DZ_SCRUB")).collect();
    assert!(!used.iter().any(|l| l.contains("(&name")), "reset or dropped:\n{shelve}");
    for kept in ["measure", "shelve_some"] {
        let b = body(kept);
        assert!(b.contains("dz_drop__std_String(&name);"), "{kept} does not drop it:\n{b}");
    }
    let loud = body("shelve_loud");
    assert!(loud.contains("dz_drop__shelving_Loud(&l);"), "a drop that prints:\n{loud}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The program `tools/release.py smoke` builds with every packaged `dz` before a release is
/// published, held to the language as it is now. The smoke test runs only when a release
/// is cut, so a language change that breaks its program would otherwise be found by the
/// release itself, as v0.2.0's first run was: the program bound each `String` by value, a
/// copy since r135 (DZ0403).
#[test]
fn the_release_smoke_program_compiles() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let script = std::fs::read_to_string(repo_root().join("tools/release.py")).unwrap();
    // A Python triple-quoted string assigned to `name`, as the script writes it.
    let constant = |name: &str| -> String {
        let start = script.find(&format!("{name} = \"\"\"")).unwrap_or_else(|| panic!("no {name}"));
        let body = &script[start + name.len() + 6..];
        body[..body.find("\"\"\"").unwrap()].to_owned()
    };
    let dir = std::env::temp_dir().join(format!("dz_release_smoke_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), constant("HELLO_TOML")).unwrap();
    std::fs::write(dir.join("src/main.dz"), constant("HELLO_DZ")).unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        out.status.success() && stdout.contains("hello from Dazzle"),
        "the release smoke program failed:\n{stdout}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}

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

/// Which C compiler builds the generated code, and who gets the last word (spec §16.5).
///
/// Four places may say. The test pins the *order* rather than any one of them, by naming a
/// compiler that does not exist at the level being tested and checking that the build fails
/// with that name — the only way to prove which one was actually consulted.
#[test]
fn the_c_compiler_can_be_chosen_at_four_levels() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let src = "fn main() {\n    println!(\"ok\")\n}\n";
    let plain = "[module]\nname = \"cx\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let with_cc = format!("{plain}\n[build]\ncc = \"dz-not-a-compiler\"\n");

    let ran = |dir: &std::path::Path, args: &[&str]| -> (bool, String) {
        let mut c = Command::new(dz());
        c.args(["build"]).arg(dir).args(args);
        // `DZ_CC` sits *above* the manifest in the precedence this test is checking, and
        // CI sets it for the whole job to pin the matrix entry — so leaving it in the
        // environment made the manifest levels unobservable and the test passed only on a
        // machine that happened not to set it.
        c.env_remove("DZ_CC").env_remove("DZ_CFLAGS");
        let out = c.output().expect("failed to run dz");
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (out.status.success(), text)
    };

    // 3. The manifest names it, and is used when nothing nearer does.
    let dir = scratch("dz_cc_manifest", &with_cc, src);
    let (ok, text) = ran(&dir, &[]);
    assert!(!ok && text.contains("dz-not-a-compiler"), "the manifest should decide:\n{text}");

    // 1. `--cc` beats the manifest.
    let cc = c_compiler().unwrap();
    let (ok, text) = ran(&dir, &["--cc", &cc]);
    assert!(
        ok && !text.contains("dz-not-a-compiler"),
        "`--cc` should override the manifest:\n{text}"
    );

    // 2. `[build.target.<os>]` beats the plain `[build]`.
    let host = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "macos"
    } else {
        "linux"
    };
    let targeted = format!("{with_cc}\n[build.target.{host}]\ncc = \"dz-also-not-one\"\n");
    let dir = scratch("dz_cc_target", &targeted, src);
    let (ok, text) = ran(&dir, &[]);
    assert!(
        !ok && text.contains("dz-also-not-one"),
        "the platform section should beat the base table:\n{text}"
    );
}

/// A vendored library's recipe can pass raw flags to the compiler for its own sources
/// (spec §15.1).
///
/// The case that forced this key: raylib's `rglfw.c` includes GLFW's Cocoa backend, so on
/// macOS it must be compiled as Objective-C despite its `.c` name, which no amount of
/// `defines` or `include_dirs` can say. That path cannot be exercised here, so this checks
/// the mechanism instead — a define moved out of `defines` and into `flags` must still
/// reach the compiler, and the library must still behave the same.
#[test]
fn a_recipe_can_pass_flags_to_the_compiler() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("cinterop", "dz_lib_flags");
    let manifest = dir.join("dazzle.toml");
    let original = std::fs::read_to_string(&manifest).unwrap();
    assert!(
        original.contains("defines      = [\"MINI_SCALE=3\"]"),
        "the fixture should still define MINI_SCALE the ordinary way:\n{original}"
    );
    // `mini.c` refuses to compile without it, so if the build succeeds the flag arrived.
    let moved = original
        .replace("defines      = [\"MINI_SCALE=3\"]", "flags        = [\"-DMINI_SCALE=3\"]");
    std::fs::write(&manifest, moved).unwrap();

    let out =
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(
        out.status.success(),
        "a flag from the recipe should reach the compiler\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected);
}

/// A module whose name is one of `dz`'s own build directories still builds and benches
/// (spec §16.1).
///
/// The executable used to sit directly in `build/`, beside the `cpp/`, `obj/`, `test/` and
/// `bench/` directories — so a module named `bench` produced `build/bench`, a *file*, which
/// is exactly the directory `dz bench` then wanted. It failed with "Not a directory".
/// Windows never showed it, because there the file is `bench.exe`; every other platform did.
/// The executable now lives in `build/bin/`, leaving `build/` to directories alone.
#[test]
fn a_module_named_after_a_build_directory_does_not_collide() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let src = "#[bench]\nfn measured() {\n    blackbox(1)\n}\n\n\
               #[test]\nfn checked() {}\n\n\
               fn main() {\n    println!(\"ok\")\n}\n";
    // And modules named after what the runtime shim declares, which once collided with it
    // in `namespace dz` (T-0034); the shim is in `dz::rt` now, and a module `rt` is renamed.
    for name in ["bench", "test", "cpp", "bin", "obj", "index", "len", "str", "panic", "rt"] {
        let dir = scratch(
            &format!("dz_collide_{name}"),
            &format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n"),
            src,
        );
        // Build first, so the executable exists where a harness directory would go.
        for args in [
            vec!["build", dir.to_str().unwrap()],
            vec!["bench", dir.to_str().unwrap()],
            vec!["test", dir.to_str().unwrap()],
        ] {
            let out = Command::new(dz()).args(&args).output().expect("failed to run dz");
            assert!(
                out.status.success(),
                "module named `{name}`: `dz {}` failed\n{}{}",
                args[0],
                String::from_utf8_lossy(&out.stdout),
                String::from_utf8_lossy(&out.stderr)
            );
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
fn generated_c_carries_line_directives_back_to_dazzle() {
    // spec §16.3 — this is what makes breakpoints, stack traces and any C error that
    // slips through point at `.dz` source.
    let dir = copy_fixture("hello", "dz_line_directives");
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let c = std::fs::read_to_string(dir.join("build/c/hello.c")).expect("generated hello.c");
    assert!(c.contains("#line "), "no #line directives:\n{c}");
    assert!(c.contains("main.dz"), "#line does not name the .dz file:\n{c}");
    // A function's signature has a `#line` of its own, naming its declaration: without one
    // it took the previous function's last, `std`'s as often as not, and a C compiler's
    // word on the function as a whole pointed there (T-0458).
    let lines: Vec<&str> = c.lines().collect();
    let main = lines.iter().position(|l| l.contains("hello__main_(void) {")).expect("main in C");
    assert!(
        lines[main - 1].starts_with("#line ") && lines[main - 1].contains("main.dz"),
        "main's signature has no #line of its own:\n{}",
        lines[main.saturating_sub(3)..=main].join("\n")
    );
    // So does every function written for a declaration outside its body, once any `#line`
    // has been written in its file: a helper lifted out of a body, an out form's wrapper,
    // a static's getters, and the glue's own functions, which go back to the glue's lines
    // (T-0410). `std.c` has all but the last; `std`'s getters are copied into the glue.
    for file in ["hello.c", "std.c", "std.inst.c", "dz_glue.c"] {
        let c = std::fs::read_to_string(dir.join("build/c").join(file)).expect(file);
        let lines: Vec<&str> = c.lines().collect();
        let mut seen = false;
        for (i, l) in lines.iter().enumerate() {
            if l.starts_with("#line ") {
                // A `#line` back to the generated file itself places what follows rightly.
                seen = !l.ends_with(&format!(" \"{file}\""));
                continue;
            }
            let head = !l.starts_with([' ', '\t', '#', '/', '}'])
                && l.ends_with('{')
                && l.contains('(')
                && !l.contains('=');
            assert!(
                !(seen && head) || lines[i - 1].starts_with("#line "),
                "{file}:{}: a function with no #line of its own:\n{}",
                i + 1,
                lines[i.saturating_sub(3)..=i].join("\n")
            );
        }
    }
    // The glue's own `#line` names the line after it in the glue itself.
    let glue = std::fs::read_to_string(dir.join("build/c/dz_glue.c")).unwrap();
    for (i, l) in glue.lines().enumerate() {
        if let Some(n) = l.strip_prefix("#line ").and_then(|r| r.strip_suffix(" \"dz_glue.c\"")) {
            assert_eq!(n.parse::<usize>().unwrap(), i + 2, "dz_glue.c:{}: {l}", i + 1);
        }
    }
}

/// A float literal beside an `f32`, in an array with no annotation or an `if` arm, is an
/// `f32` in the C, a call beside it putting it in a local or not (spec §5.3, T-0739): it was a
/// `double`, `double t_2 = -1.0;`, which MSVC's `/WX` refuses to narrow into the array. And
/// every C statement a line becomes is on that line to a C compiler: the array, the third
/// statement under one `#line`, was reported two lines down, on the `print!`.
#[test]
fn a_float_literal_beside_an_f32_is_an_f32_on_its_own_line() {
    let source = "fn main() {\n    let x: f32 = 0.5\n    let a = [x.cos(), -1.0]\n    let b = [-1.0, x.cos()]\n    let c = [x.cos(), 1.0, 2.0 * 3.0]\n    let d = [x, -1.0, x]\n    let e = if x > 0.0 { x.cos() } else { -1.0 }\n    print!(\"{} {} {} {} {}\\n\", a[1], b[0], c[2], d[1], e)\n}\n";
    let dir = scratch(
        "dz_f32_literals",
        "[module]\nname = \"literals\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
        source,
    );
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/literals.c")).expect("generated C");
    let lines: Vec<&str> = c.lines().collect();
    let start = lines.iter().position(|l| l.contains("literals__main_(void) {")).expect("main");
    let end = start + lines[start..].iter().position(|l| *l == "}").expect("main's end");
    let main = &lines[start..=end];
    let text = main.join("\n");
    assert!(!text.contains("double") && !text.contains("1.0,") && !text.contains("1.0;"), "{text}");
    for want in ["float t_2 = -1.0f;", "-1.0f, x }", "= 2.0f * 3.0f;", "e = -1.0f;"] {
        assert!(text.contains(want), "no `{want}` in:\n{text}");
    }
    // Each statement is where a C compiler places it: the last `#line`'s line, but for
    // what sets the trace frame's line for the next statement, before that one's `#line`.
    let mut at: Option<(usize, usize)> = None;
    for (i, l) in main.iter().enumerate() {
        if let Some(rest) = l.strip_prefix("#line ") {
            let n = rest.split(' ').next().unwrap().parse().unwrap();
            at = Some((n, i));
            continue;
        }
        let t = l.trim();
        let statement = t.ends_with(';') && !t.starts_with("dz_tf.line = ");
        if let (true, Some((n, from))) = (statement, at) {
            let placed = n + (i - from - 1);
            let line = source.lines().nth(n - 1).unwrap();
            assert_eq!(
                placed,
                n,
                "`{t}`, from `{}`, is placed on line {placed}:\n{text}",
                line.trim()
            );
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_release_build_in_a_folder_with_a_comma_and_a_space_keeps_link_time_optimisation() {
    // T-0498 — the ThinLTO cache's path went to the linker through `-Wl,`, which cuts at
    // commas: in a folder named `parse, 32 B` the link failed, was tried again without LTO,
    // and wrote the marker that turned LTO off for every later project with that compiler.
    if c_compiler().is_none() {
        return;
    }
    let dir = copy_fixture("hello", "dz lto, 32 B");
    let cache = std::env::temp_dir().join("dz_lto_comma_cache");
    let _ = std::fs::remove_dir_all(&cache);
    let out = Command::new(dz())
        .args(["build", "--release", dir.to_str().unwrap()])
        .env("DZ_CACHE_DIR", &cache)
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("without link-time optimisation"), "LTO was dropped:\n{stderr}");
    let markers: Vec<_> = std::fs::read_dir(cache.join("obj"))
        .into_iter()
        .flatten()
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("no-lto-"))
        .map(|e| e.file_name())
        .collect();
    assert!(markers.is_empty(), "a no-LTO marker was written: {markers:?}");
}

#[test]
fn a_build_takes_away_c_left_behind_by_a_module_that_is_gone() {
    // T-0087 — `build/c/` keeps the `.c` of a module that has since been renamed or
    // removed. Compiling it fails against a runtime it was not generated for, so a build
    // compiles only what it emitted, and takes the rest of the C away with its object, so
    // the folder holds this program's C; a file that is not C is left where it is.
    if c_compiler().is_none() {
        return;
    }
    let dir = copy_fixture("hello", "dz_stale_c");
    let c = dir.join("build/c");
    std::fs::create_dir_all(&c).unwrap();
    let stale = c.join("removed_module.c");
    std::fs::write(&stale, "#error this module no longer exists\n").unwrap();
    let notes = c.join("notes.txt");
    std::fs::write(&notes, "mine\n").unwrap();
    let out =
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "Hello, world!");
    assert!(!stale.exists(), "the C of a module that is gone was left");
    assert!(notes.exists(), "a file that is not C was deleted");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_instance_has_only_the_methods_the_program_calls() {
    // T-0199 — an instance's file defines only the methods something calls: called
    // directly, or from a method that is. (A `virtual` method is defined where a table of
    // them is built, and nothing here builds `Cell<i32>`'s.)
    const CELL: &str = "\
pub struct Cell<T: Clone> {
    pub value: T

    pub fn get(&self) -> T {
        return self.inner()
    }

    fn inner(&self) -> T {
        return self.value.clone()
    }

    pub fn unused(&self) -> T {
        return self.value.clone()
    }

    pub virtual fn describe(&self) -> i32 {
        return 7
    }
}
";
    const MAIN: &str = "\
fn main() {
    let c = Cell<i32>{ value: 5 }
    println!(\"{}\", c.get())
}
";
    let manifest = "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_called_methods", manifest, MAIN);
    std::fs::write(dir.join("src/cell.dz"), CELL).unwrap();
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
    let (own, instances) = (read("t.c"), read("t.inst.c"));
    for called in ["get", "inner"] {
        let def = format!("\nint32_t t_Cell_1_i32__{called}(t_Cell_1_i32* self) {{");
        assert!(instances.contains(&def), "`{called}` is defined\n{instances}");
    }
    assert!(!own.contains("unused("), "a method nothing calls is not declared\n{own}");
    assert!(!instances.contains("unused("), "nor defined\n{instances}");

    if c_compiler().is_some() {
        let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "5");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_body_edit_leaves_the_instance_file_unchanged() {
    // T-0191 — the bodies of the generic instances a module is the first to need are a file
    // of their own, `<module>.inst.c`, so an edit to one of the module's own bodies leaves
    // it byte for byte as it was and its object is not compiled again. The edit below adds a
    // temporary to `main`, emitted before the instances: numbered on from the module's own
    // code, the instance's temporary would be renamed by it.
    const PAIR: &str = "\
struct Pair<A: Clone> {
    pub first: A

    pub fn repeat(&self, n: i32) -> i32 {
        let mut count = 0
        for _ in 0..n {
            count += 1
        }
        return count
    }
}
";
    const BEFORE: &str = "\
fn main() {
    let p = Pair<i32>{ first: 1 }
    println!(\"{}\", p.repeat(3))
}
";
    const AFTER: &str = "\
fn main() {
    for _ in 0..2 {
        println!(\"again\")
    }
    let p = Pair<i32>{ first: 1 }
    println!(\"{}\", p.repeat(3))
}
";
    let manifest = "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_instance_file", manifest, BEFORE);
    std::fs::write(dir.join("src/pair.dz"), PAIR).unwrap();
    let generate = || {
        let out = Command::new(dz())
            .args(["c", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let read = |name: &str| std::fs::read_to_string(dir.join("build/c").join(name)).unwrap();
        (read("t.c"), read("t.inst.c"))
    };
    let (own, instances) = generate();
    let definition = "t_Pair_1_i32__repeat(DZ_UNUSED t_Pair_1_i32* self, int32_t n) {";
    assert!(instances.contains(definition), "the instance's body is in its file\n{instances}");
    assert!(!own.contains(definition), "the module's own file has no instance body\n{own}");

    std::fs::write(dir.join("src/main.dz"), AFTER).unwrap();
    let (edited, after) = generate();
    assert_ne!(own, edited, "the edit changes the module's own file");
    assert_eq!(instances, after, "a body edit must leave the instance file as it was");

    // Two objects, one program.
    if c_compiler().is_some() {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap()])
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "again\nagain\n3");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0196 — a debug build links with `mold` or `lld` when one is installed and the compiler
/// links with it, and with the default linker otherwise. Neither is assumed to be on the
/// machine: the test puts its own on the `PATH`, a `ld.mold` that always fails, which must be
/// passed over, and a `ld.lld` that records each use and hands the work to the system `ld`.
#[cfg(target_os = "linux")]
#[test]
fn a_debug_build_links_with_a_faster_linker_when_one_works() {
    use std::os::unix::fs::PermissionsExt;
    // The system's compiler: the TCC a debug build would take links by itself.
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let manifest = "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let dir = scratch(
        &format!("dz_fast_linker_{}", std::process::id()),
        manifest,
        "fn main() {\n    println!(\"linked\")\n}\n",
    );
    let bin = dir.join("linkers");
    std::fs::create_dir_all(&bin).unwrap();
    let used = dir.join("lld-used");
    let script = |name: &str, body: String| {
        let path = bin.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{body}\n")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
    };
    script("ld.mold", "exit 1".to_owned());
    script("ld.lld", format!("echo used >> '{}'\nexec ld \"$@\"", used.display()));
    let path = std::env::join_paths(
        std::iter::once(bin.clone())
            .chain(std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())),
    )
    .unwrap();

    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap()])
        .env("PATH", &path)
        .env("DZ_CACHE_DIR", dir.join("cache"))
        .env("DZ_CC", &cc)
        .env_remove("DZ_CFLAGS")
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "linked");
    // Once to try it, once to link the program.
    let uses = std::fs::read_to_string(&used).unwrap_or_default().lines().count();
    assert_eq!(uses, 2, "ld.lld was tried, then linked the program");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn no_line_directives_leaves_out_the_directives_and_nothing_else() {
    // spec §16.3 — for reading or debugging the generated C itself. Every file, the
    // standard library's included, is the default output with its `#line`s taken out.
    // Generated twice in one folder: a source location's constant is named by its path.
    let dir = copy_fixture("collections", "dz_line_directives_or_not");
    let generate = |extra: Option<&str>| {
        let mut args = vec!["c", dir.to_str().unwrap()];
        args.extend(extra);
        let out = Command::new(dz()).args(&args).output().expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut files = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(dir.join("build/c")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "c" || e == "h") {
                files.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
            }
        }
        files
    };
    let with = generate(None);
    let without = generate(Some("--no-line-directives"));
    assert_eq!(with.keys().collect::<Vec<_>>(), without.keys().collect::<Vec<_>>());
    for (path, plain) in &without {
        assert!(!plain.contains("#line "), "{} has a #line:\n{plain}", path.display());
        let directed = with[path]
            .lines()
            .filter(|l| !l.trim_start().starts_with("#line "))
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        assert_eq!(*plain, directed, "{} differs by more than its #lines", path.display());
    }
    assert!(without.len() > 2, "nothing generated to compare");
    let _ = std::fs::remove_dir_all(&dir);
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
         fn main() {\n    println!(\"{}\", 1)\n}\n",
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
         fn main() {\n    println!(\"{}\", deeper(1))\n}\n",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the runaway to be refused:\n{stderr}");
    assert_eq!(stderr.matches("DZ0536").count(), 1, "expected exactly one DZ0536:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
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
         fn main() {\n    let g = twice\n    println!(\"{} {}\", apply(twice, 21), g(3))\n}\n",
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

#[test]
fn a_vendored_library_is_compiled_once_and_again_when_a_header_changes() {
    // spec §15.1, §16.6 — an object is rebuilt only when something that went into it
    // changed, and a header it includes is one of those things.
    if c_compiler().is_none() {
        return;
    }
    let dir = copy_fixture("cinterop", "dz_vendored_cache");
    let build = || {
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let objects = || {
        let mut found: Vec<(PathBuf, std::time::SystemTime)> =
            std::fs::read_dir(dir.join("build/c/obj/mini"))
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|x| x == "o" || x == "obj"))
                .map(|p| {
                    let t = std::fs::metadata(&p).unwrap().modified().unwrap();
                    (p, t)
                })
                .collect();
        found.sort();
        found
    };

    build();
    let first = objects();
    assert_eq!(first.len(), 1, "one source, one object: {first:?}");
    build();
    assert_eq!(objects(), first, "an unchanged library was recompiled");

    let header = dir.join("vendor/mini/include/mini.h");
    let mut text = std::fs::read_to_string(&header).unwrap();
    text.push_str("\n/* changed */\n");
    std::fs::write(&header, text).unwrap();
    build();
    assert_ne!(objects(), first, "a changed header did not recompile the library");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cmake_library_is_built_once_and_again_when_its_source_changes() {
    // spec §15.1, D-0090 — CMake runs again only when something that went into the build
    // changed, judged by content, as a source recipe's objects are.
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_cache");
    let build = |args: &[&str]| {
        let out = Command::new(dz())
            .args(["build"])
            .args(args)
            .arg(dir.to_str().unwrap())
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        stderr.contains("building tally with CMake")
    };
    assert!(build(&[]), "the first build did not run CMake");
    assert!(!build(&[]), "an unchanged library was built again");
    let source = dir.join("vendor/tally/tally.c");
    let text = std::fs::read_to_string(&source).unwrap();
    std::fs::write(&source, &text).unwrap();
    assert!(!build(&[]), "a file rewritten with the same content rebuilt the library");
    std::fs::write(&source, format!("{text}\n/* changed */\n")).unwrap();
    assert!(build(&[]), "a changed source did not rebuild the library");
    // Another configuration is a build tree of its own, and the first one is kept.
    assert!(build(&["--release"]), "a release build reused the debug library");
    assert!(!build(&[]), "switching to release and back rebuilt the debug library");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn dz_fetch_builds_the_libraries_a_check_and_a_build_then_reuse() {
    // T-0418: `dz fetch` does a first build's slow part and nothing else, so neither a check
    // nor a build that follows runs CMake or compiles a library again. Run in the project's
    // folder and named `.`, as a person types it: a first `dz check .` once wrote a stamp
    // that no later command matched, and built the library on every run.
    if !c_compiler().is_some() {
        return;
    }
    let run = |dir: &Path, command: &str| {
        let out = Command::new(dz()).args([command, "."]).current_dir(dir).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "`dz {command}` failed:\n{stderr}");
        (String::from_utf8_lossy(&out.stdout).into_owned(), stderr)
    };
    // A library built from its recipe's sources: compiled by `fetch` alone.
    let dir = copy_fixture("cinterop", "dz_fetch_sources");
    let (stdout, stderr) = run(&dir, "fetch");
    assert!(stderr.contains("compiling mini"), "`dz fetch` compiled no library:\n{stderr}");
    assert!(stdout.contains("fetched: 1 library built for a debug build"), "{stdout}");
    let (_, stderr) = run(&dir, "build");
    assert!(!stderr.contains("compiling mini"), "the build compiled the library again:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);

    if !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_fetch_cmake");
    let (_, stderr) = run(&dir, "fetch");
    assert!(stderr.contains("building tally with CMake"), "`dz fetch` ran no CMake:\n{stderr}");
    assert!(!stderr.contains("dz fetch` does this"), "`dz fetch` pointed at itself:\n{stderr}");
    for command in ["check", "build", "check"] {
        let (_, stderr) = run(&dir, command);
        // Not "with CMake" alone: with a TCC beside `dz`, a build notes that `tally` "is
        // built with CMake, which the TCC shipped with dz cannot build".
        let again = stderr.contains("building tally with CMake");
        assert!(!again, "`dz {command}` ran CMake again:\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cmake_library_is_built_again_when_its_project_moves() {
    // spec §15.1, D-0090 — CMake writes absolute paths into its cache and into the
    // install's pkg-config file, so a build made in another folder, by a checkout moved or
    // copied, is built again rather than used: its headers would be looked for where the
    // project was.
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    fn copy_all(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.is_dir() {
                copy_all(&p, &to.join(e.file_name()));
            } else {
                std::fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }
    let build = |dir: &Path| {
        let out = Command::new(dz()).args(["build"]).arg(dir).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        stderr.contains("building tally with CMake")
    };
    let from = copy_fixture("cmake", "dz_cmake_moved_from");
    assert!(build(&from), "the first build did not run CMake");
    // Moved: copied with its build folder, then the original removed.
    let to = std::env::temp_dir().join("dz_cmake_moved_to");
    let _ = std::fs::remove_dir_all(&to);
    copy_all(&from, &to);
    let _ = std::fs::remove_dir_all(&from);
    assert!(build(&to), "the moved project used the build made where it was");
    assert!(!build(&to), "an unchanged library was built again");
    // The same folder named another way is the same build.
    assert!(!build(&to.join("src").join("..")), "another spelling of the folder rebuilt it");

    // The library's source moved, as a recipe moved off a vendored folder onto a git
    // checkout of the same commit is: the same files, so the same content, but CMake
    // refuses a tree configured from another source folder, so it is a new one.
    copy_all(&to.join("vendor/tally"), &to.join("elsewhere/tally"));
    let manifest = to.join("dazzle.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(&manifest, text.replace("\"vendor/tally\"", "\"elsewhere/tally\"")).unwrap();
    assert!(build(&to), "a library whose source moved used the build of the old folder");
    assert!(!build(&to), "an unchanged library was built again");
    let _ = std::fs::remove_dir_all(&to);
}

#[test]
fn a_cmake_library_is_built_by_the_compilers_that_link_the_program() {
    // D-0090, T-0406: CMake is given the program's C compiler and its C++ driver, whichever
    // the build names, so the library and the program agree on runtime and ABI. Once CMake
    // took `clang++` and `clang` while the program was linked by `cc`, MinGW's gcc. Each of
    // gcc and clang there is builds the library in turn, `DZ_CC` and `DZ_CXX` cleared so
    // only `--cc` chooses, and `DZ_CFLAGS` too: CI's are for its row's compiler, `/WX` on the
    // msvc row, which clang reads as a file.
    if !have_cmake() {
        return;
    }
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    let dir = copy_fixture("cmake", "dz_cmake_compilers");
    let cache = dir.join("build/cmake/tally/Debug/build/CMakeCache.txt");
    for (cc, cxx) in [("gcc", "g++"), ("clang", "clang++")] {
        // MinGW's gcc on a Windows runner is not a toolchain `dz` is tested with there.
        if !runs(cc) || !runs(cxx) || (cfg!(windows) && cc == "gcc") {
            continue;
        }
        let out = Command::new(dz())
            .args(["build", dir.to_str().unwrap(), "--cc", cc])
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            .env_remove("DZ_CFLAGS")
            .output()
            .unwrap();
        assert!(out.status.success(), "{cc}: {}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(&cache).unwrap();
        let compiler = |key: &str| {
            let line = text.lines().find(|l| l.starts_with(&format!("{key}:"))).unwrap_or("");
            let value = line.split_once('=').map_or("", |(_, v)| v);
            Path::new(value).file_stem().map(|f| f.to_string_lossy().into_owned())
        };
        assert_eq!(compiler("CMAKE_C_COMPILER").as_deref(), Some(cc), "{text}");
        assert_eq!(compiler("CMAKE_CXX_COMPILER").as_deref(), Some(cxx), "{text}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_debug_postfix_the_pc_file_leaves_out_still_links() {
    // T-0408: SDL2's Debug build installs `SDL2-staticd.lib` while its `sdl2.pc` says
    // `-lSDL2-static`. Here the fixture's library takes a `d` in Debug and its pkg-config
    // file still says `-ltally`: the file that is there is linked, and the build says so.
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_postfix");
    let lists = dir.join("vendor/tally/CMakeLists.txt");
    let text = std::fs::read_to_string(&lists).unwrap();
    std::fs::write(
        &lists,
        format!("{text}\nset_target_properties(tally PROPERTIES DEBUG_POSTFIX d)\n"),
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("links `tally`") && stderr.contains("as `tallyd`"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn two_dz_processes_build_one_cmake_tree_once() {
    // T-0409: two `dz check` on one fresh project, the second started while the first is
    // configuring. Both once ran CMake in the same tree, each removing what the other was
    // building, and one then said the library had not been built (DZ0709). The second now
    // waits for the first and finds the install current.
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_two_processes");
    // A configure slow enough for the second to arrive while the first holds the tree.
    let lists = dir.join("vendor/tally/CMakeLists.txt");
    let text = std::fs::read_to_string(&lists).unwrap();
    std::fs::write(
        &lists,
        format!("{text}\nexecute_process(COMMAND ${{CMAKE_COMMAND}} -E sleep 2)\n"),
    )
    .unwrap();
    let spawn = || {
        Command::new(dz())
            .args(["check", dir.to_str().unwrap()])
            .stderr(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = spawn();
    std::thread::sleep(std::time::Duration::from_millis(700));
    let second = spawn();
    let mut built = 0;
    for child in [first, second] {
        let out = child.wait_with_output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        built += stderr.matches("building tally with CMake").count();
    }
    assert_eq!(built, 1, "the library was built by both processes");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cmake_build_that_fails_is_reported_at_its_recipe() {
    // DZ0708, with CMake's own words in the note, and nothing after it: every header the
    // build should have installed would only be reported missing too (D-0090).
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_broken");
    let lists = dir.join("vendor/tally/CMakeLists.txt");
    let text = std::fs::read_to_string(&lists).unwrap();
    std::fs::write(&lists, format!("{text}\nmessage(FATAL_ERROR \"tally is broken\")\n")).unwrap();
    let out = Command::new(dz())
        .args(["check", "--format=json", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(!out.status.success());
    let json: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    let text = json.to_string();
    assert!(text.contains("DZ0708"), "{text}");
    assert!(text.contains("tally is broken"), "{text}");
    assert!(!text.contains("DZ0709") && !text.contains("DZ0702"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_header_set_up_for_another_compiler_says_which() {
    // T-0755: SDL 2's CMake build, by MinGW's GCC, installs a header that includes
    // `strings.h`, which the Microsoft headers it is then read with do not have. DZ0702 names
    // the compiler and how to choose another.
    let text = |cc: &str| {
        let out = Command::new(cc).arg("--version").output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let microsoft = std::env::var_os("ProgramFiles(x86)")
        .is_some_and(|p| Path::new(&p).join("Windows Kits/10/Include").is_dir());
    let mingw = text("gcc").is_some_and(|t| t.contains("Free Software Foundation"));
    let cl = Path::new("C:/Program Files/Microsoft Visual Studio").is_dir();
    if !cfg!(windows) || !have_cmake() || !microsoft || !mingw || !cl {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_mingw");
    let header = dir.join("vendor/tally/tally.h");
    let was = std::fs::read_to_string(&header).unwrap();
    std::fs::write(&header, format!("#include <strings.h>\n{was}")).unwrap();
    let check = |cc: &str| {
        let out =
            Command::new(dz()).args(["check", "--cc", cc, dir.to_str().unwrap()]).output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let stderr = check("gcc");
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(stderr.contains("DZ0702") && stderr.contains("strings.h"), "{stderr}");
    assert!(stderr.contains("set `tally` up for `gcc`"), "{stderr}");
    assert!(stderr.contains("with no compiler named"), "{stderr}");
    assert!(!stderr.contains("include_dirs"), "{stderr}");
    // A header that is only misspelt says nothing of compilers, whoever builds it.
    std::fs::write(&header, was).unwrap();
    let manifest = dir.join("dazzle.toml");
    let text = std::fs::read_to_string(&manifest).unwrap();
    std::fs::write(
        &manifest,
        format!("{text}\n[cpp.libs.nope]\nimport = [\"no_such_header.h\"]\n")
            .replace("[dependencies]", "[dependencies]\nnope = { cpp = \"nope\" }"),
    )
    .unwrap();
    let stderr = check("gcc");
    assert!(stderr.contains("no_such_header.h"), "{stderr}");
    assert!(!stderr.contains("MinGW"), "{stderr}");
    // The other compiler the help names: `cl.exe` is given to CMake by its path, whose
    // backslashes CMake read as escapes.
    std::fs::write(&manifest, text).unwrap();
    let stderr = check("cl");
    assert!(!stderr.contains("DZ0708"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_library_that_fails_to_compile_is_blamed_on_the_library() {
    // DZ0803 says "this is a bug in the Dazzle compiler"; a vendored library's own error
    // must never be reported that way (spec §15.1).
    if c_compiler().is_none() {
        return;
    }
    let dir = scratch(
        "dz_vendored_broken",
        "[module]\nname = \"b\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n\
         [cpp.libs.broken]\nsources = [\"broken.c\"]\n",
        "fn main() {\n    println!(\"{}\", 1)\n}\n",
    );
    std::fs::write(dir.join("broken.c"), "int broken(void) { return }\n").unwrap();
    let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the build to fail:\n{stderr}");
    assert!(stderr.contains("DZ0701"), "expected DZ0701:\n{stderr}");
    assert!(!stderr.contains("DZ0803"), "a library's error is not a Dazzle bug:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_header_that_is_not_found_is_reported_at_the_import() {
    // spec §15.1 — clang's own words, attached to the line that asked for the header.
    let dir = scratch(
        "dz_import_missing",
        "[module]\nname = \"m\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nnope = { cpp = \"nope\" }\n\n[cpp.libs.nope]\nimport = [\"no_such_header.h\"]\n",
        "fn main() {\n    println!(\"{}\", 1)\n}\n",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the import to fail:\n{stderr}");
    // DZ0703 instead where this machine has no libclang: the import is refused either way.
    assert!(stderr.contains("DZ0702") || stderr.contains("DZ0703"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_into_c_is_type_checked_like_any_other() {
    // spec §15.2, §18.37 — `int *` is a `^mut i32`, so a read-only pointer does not pass,
    // and there are no implicit numeric conversions across the boundary either.
    let dir = scratch(
        "dz_import_types",
        "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n",
        "fn main() {\n    let xs: [2]i32 = [1, 2]\n    api::fill(xs.ptr, 2)\n    \
         let n: i64 = 3\n    api::fill(null, n)\n}\n",
    );
    std::fs::write(dir.join("api.h"), "#pragma once\nextern \"C\" void fill(int *out, int n);\n")
        .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0501").count(), 2, "expected two type mismatches:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §15.2, D-0094 point 6 (T-0135): a call that can hand C a pointer is `unsafe` until
/// the recipe vouches for the library with `keeps`, and a function `keeps` lists stays
/// `unsafe`. A function taking only values is safe either way. A name `keeps` lists must be
/// one the header declares.
#[test]
fn keeps_vouches_for_the_calls_that_take_a_pointer() {
    // `fill` takes a pointer and `scale` only a value: lines 3 and 4 of the program.
    let source = "fn main() {\n    let mut xs: [2]i32\n    api::fill(xs.ptr, 2)\n    \
                  let _ = api::scale(2)\n}\n";
    let header = "#pragma once\nextern \"C\" void fill(int *out, int n);\n\
                  extern \"C\" int scale(int v);\n";
    // Each diagnostic's code, and its line in whichever file it is in.
    let found = |keeps: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_keeps",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 api = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.h\"]\n{keeps}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .collect();
        // DZ0703: this machine has no libclang, so nothing here can be imported.
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unvouched) = found("") else { return };
    assert_eq!(unvouched, [("DZ0528".to_owned(), 3)], "only the pointer call is refused");
    assert_eq!(found("keeps = []").unwrap(), [], "vouched for, both calls are safe");
    assert_eq!(
        found("keeps = [\"scale\"]").unwrap(),
        [("DZ0528".to_owned(), 4)],
        "a function `keeps` lists is unsafe, and the rest are vouched for"
    );
    // The recipe's `keeps` is on line 11 of the manifest.
    assert_eq!(found("keeps = [\"scael\"]").unwrap(), [("DZ0004".to_owned(), 11)]);
}

/// Spec §6.3, §15.1 (T-0616): an `own` field takes the result of a C function only when the
/// recipe lists it in `owns`. A getter's result is its library's, and stored as an owner it
/// would be freed twice, so it needs `unsafe`, listed or not. An `owns` entry must name a
/// function the header declares, returning a pointer.
#[test]
fn an_own_field_takes_what_owns_lists() {
    // Line 9 stores a creator's result, line 10 a getter's.
    let source = "struct Person {\n    pub h: own ^mut api::Person = null\n}\n\n\
                  impl Drop for Person {\n    fn drop(&mut self) {}\n}\n\
                  fn main() {\n    let a = Person{ h: api::make_person() }\n    \
                  let b = Person{ h: api::partner(a.h) }\n}\n";
    let header = "#pragma once\ntypedef struct Person Person;\n\
                  extern \"C\" Person *make_person(void);\n\
                  extern \"C\" Person *partner(Person *p);\n\
                  extern \"C\" void free_person(Person *p);\n";
    let found = |owns: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_owns",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.h\"]\nkeeps = []\nthread_safe = true\n{owns}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .filter(|(c, _)| c != "DZ0406")
            .collect();
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unlisted) = found("") else { return };
    let at = |code: &str, lines: &[u32]| -> Vec<(String, u32)> {
        lines.iter().map(|l| (code.to_owned(), *l)).collect()
    };
    assert_eq!(unlisted, at("DZ0528", &[9, 10]), "nothing in `owns`: both stores refused");
    assert_eq!(
        found("owns = [\"make_person\"]").unwrap(),
        at("DZ0528", &[10]),
        "the creator's result is taken, and the getter's still refused"
    );
    // The recipe's `owns` is on line 14 of the manifest.
    assert_eq!(
        found("owns = [\"free_person\"]").unwrap(),
        at("DZ0004", &[14]),
        "returns no pointer"
    );
    assert_eq!(found("owns = [\"make_persn\"]").unwrap(), at("DZ0004", &[14]), "not in the header");
}

/// Spec §15.1 (D-0217, T-1036): a recipe's `rename` names something its header has, a C++ one's
/// namespaces, methods and enumerators too, and gives a name the header does not have beside it.
#[test]
fn a_recipes_rename_is_checked_against_the_header() {
    let header = "#pragma once\n#include <new>\nnamespace mut {\nstruct impl {\n    int in;\n    \
                  int defer(int by) const { return in * by; }\n    static int trait(int n) { return n + 1; }\n};\n\
                  enum class Kind { match = 3, Other };\ninline int use(Kind k) { return (int)k; }\n}\n\
                  inline int plain(int n) { return n; }\ninline int other(int n) { return n; }\n";
    let source = "fn main() {\n    let v = api::m::Impl{ in_: 4 }\n    \
                  println!(\"{} {} {} {}\", v.later(5), api::m::Impl::kind(6), api::m::use_it(api::m::Kind::Match), api::plain(1))\n}\n";
    let project = |rename: &str| {
        let dir = scratch(
            "dz_import_rename",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.hpp\"]\nkeeps = []\nthread_safe = true\nrename = {{ {rename} }}\n\
                 [build]\noutput = \"executable\"\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.hpp"), header).unwrap();
        dir
    };
    // Each by the header's own names, whatever the others give.
    let all = "mut = \"m\", \"mut::impl\" = \"Impl\", \"mut::impl.in\" = \"in_\", \"mut::impl::defer\" = \"later\", \
               \"mut::impl::trait\" = \"kind\", \"mut::Kind::match\" = \"Match\", \"mut::use\" = \"use_it\"";
    let dir = project(all);
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(stdout, "20 7 3 1\n", "{said}");
    for (more, what) in [
        ("plian = \"x\"", "`rename` names `plian`, which"),
        ("\"mut::impl.out\" = \"x\"", "`rename` names `mut::impl.out`, which"),
        ("plain = \"other\"", "the header has a `other` already"),
        ("plain = \"p\", other = \"p\"", "the header has a `p` already"),
    ] {
        let dir = project(&format!("{all}, {more}"));
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(said.matches("error[DZ0004]").count(), 1, "{more}: {said}");
        assert!(said.contains(what), "{more}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §15.2 (T-0615): a C string is a pointer C may keep, so text from a `String` given to
/// a library no recipe vouches for, or to a function `keeps` lists, is `unsafe`, checked
/// argument by argument. A literal lives as long as the program and is safe to give either.
/// A struct passed by value with a C string inside counts as a pointer as a whole.
#[test]
fn text_from_a_string_is_a_pointer_c_may_keep() {
    // Lines 3 to 6: a literal, then a `String` to each function, then a struct holding text.
    let source =
        "fn main() {\n    let name = String(\"Ada\")\n    api::remember(\"literal\")\n    \
                  api::remember(name)\n    let _ = api::len(name)\n    \
                  api::show(api::Label{ t: \"x\" })\n}\n";
    let header = "#pragma once\nextern \"C\" void remember(const char *t);\n\
                  extern \"C\" int len(const char *t);\n\
                  typedef struct Label { const char *t; } Label;\n\
                  extern \"C\" void show(Label l);\n";
    let found = |keeps: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_text",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\n\
                 include_dirs = [\".\"]\nimport = [\"api.h\"]\nthread_safe = true\n{keeps}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .filter(|(c, _)| c != "DZ0406")
            .collect();
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unvouched) = found("") else { return };
    let unsafe_at = |lines: &[u32]| -> Vec<(String, u32)> {
        lines.iter().map(|l| ("DZ0528".to_owned(), *l)).collect()
    };
    assert_eq!(unvouched, unsafe_at(&[4, 5, 6]), "a `String`'s text and the struct are refused");
    assert_eq!(found("keeps = []").unwrap(), [], "vouched for, every call is safe");
    assert_eq!(
        found("keeps = [\"remember\"]").unwrap(),
        unsafe_at(&[4]),
        "a function `keeps` lists takes a literal, and refuses a `String`'s text"
    );
}

/// Spec §15.2 (T-0678): a C handle passed through the program's own function to one that
/// kills through it is not followed, and the help names the binding that makes it safe, a
/// struct that owns the handle. That binding, with its C calls in methods and the handle
/// passed by `&mut`, checks clean with no `unsafe` but where it takes ownership.
#[test]
fn a_c_handle_passed_on_is_told_to_live_in_a_binding() {
    let header = "#pragma once\nextern \"C\" void *make_handle(void);\n\
                  extern \"C\" void use_handle(void *h);\nextern \"C\" void free_handle(void *h);\n";
    let check = |source: &str| -> Option<String> {
        let dir = scratch(
            "dz_c_handle_binding",
            "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
             include_dirs = [\".\"]\nimport = [\"lib.h\"]\nthread_safe = true\nkeeps = []\n",
            source,
        );
        std::fs::write(dir.join("lib.h"), header).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        // No libclang on this machine: nothing is imported, so nothing can be checked.
        (!stderr.contains("DZ0703")).then_some(stderr)
    };
    let raw = "fn start(h: ^mut void) kills h {\n    lib::use_handle(h)\n}\n\n\
               fn main() {\n    let h = lib::make_handle()\n    start(h)\n    \
               lib::free_handle(h)\n}\n";
    let Some(raw) = check(raw) else { return };
    assert_eq!(raw.matches("error[").count(), 1, "{raw}");
    assert!(raw.contains("error[DZ0436]") && raw.contains("main.dz:7:"), "{raw}");
    assert!(raw.contains("a struct that owns it") && raw.contains("spec §15.2"), "{raw}");
    let binding = "pub struct Handle {\n    h: own ^mut void = null\n}\n\n\
                   impl Handle {\n    pub fn new() -> Handle {\n        \
                   return Handle{ h: unsafe { lib::make_handle() } }\n    }\n\n    \
                   pub fn use(&mut self) {\n        lib::use_handle(self.h)\n    }\n}\n\n\
                   impl Drop for Handle {\n    fn drop(&mut self) {\n        \
                   lib::free_handle(self.h)\n    }\n}\n\n\
                   fn start(handle: &mut Handle) {\n    handle.use()\n}\n\n\
                   fn main() {\n    let mut handle = Handle::new()\n    start(&mut handle)\n    \
                   handle.use()\n}\n";
    let binding = check(binding).unwrap();
    assert!(!binding.contains("error"), "{binding}");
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
         return p^\n    }\n}\n\nfn main() {\n    println!(\"before\")\n    \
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

/// D-0173, T-0679: `dz bind` writes a binding for a C library from its header. What the types
/// show is safe is a plain call, and runs; the rest is set apart under `#[review]`, listed
/// when the binding is checked and refused where a program calls it.
#[test]
fn a_binding_is_generated_from_a_header() {
    let header = "#pragma once\n#include <stdarg.h>\n\
                  typedef struct Vec2 { float x; float y; } Vec2;\n\
                  typedef struct Shade { unsigned char r; unsigned char g; unsigned char b; \
                  unsigned char a; } Shade;\n\
                  typedef struct Buffer { int len; int *data; } Buffer;\n\
                  typedef void (*LogFn)(int level, const char *text, va_list args);\n\
                  #define RED (Shade){ 230, 41, 55, 255 }   // A red\n\
                  int add(int a, int b);   // Adds two numbers\n\
                  Vec2 scale(Vec2 v, float by);\n\
                  int brightness(Shade s);\n\
                  int text_len(const char *text);\n\
                  void set_title(const char *title);\n\
                  Buffer make_buffer(int len);\n\
                  void free_buffer(Buffer b);\n\
                  void fill(int *data, int count);\n\
                  void set_log(LogFn f);\n\
                  long ticks(void);\n\
                  void wait_for(long ms);\n\
                  typedef struct Event { int type; int view; } Event;\n\
                  int first_type(Event e);\n\
                  int Tick(void);\n\
                  int tick(void);\n\
                  void vlog(const char *fmt, va_list args);\n\
                  void each(const char *(*name_of)(int i));\n";
    let source = "#include \"lib.h\"\n#include <stdlib.h>\n#include <string.h>\n\
                  static const char *title;\n\
                  int add(int a, int b) { return a + b; }\n\
                  Vec2 scale(Vec2 v, float by) { Vec2 r = { v.x * by, v.y * by }; return r; }\n\
                  int brightness(Shade s) { return s.r + s.g + s.b; }\n\
                  int text_len(const char *text) { return (int)strlen(text); }\n\
                  void set_title(const char *t) { title = t; }\n\
                  Buffer make_buffer(int len) { Buffer b = { len, calloc(len, sizeof(int)) }; \
                  return b; }\n\
                  void free_buffer(Buffer b) { free(b.data); }\n\
                  void fill(int *data, int count) { for (int i = 0; i < count; i++) data[i] = i; }\n\
                  void set_log(LogFn f) { (void)f; (void)title; }\n\
                  long ticks(void) { return 7; }\n\
                  void wait_for(long ms) { (void)ms; }\n\
                  int first_type(Event e) { return e.type; }\n\
                  int Tick(void) { return 1; }\n\
                  int tick(void) { return 2; }\n\
                  void vlog(const char *fmt, va_list args) { (void)fmt; (void)args; }\n\
                  void each(const char *(*name_of)(int i)) { (void)name_of; }\n";
    let dir = scratch(
        "dz_bind_header",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = [\"set_title\"]\n",
        "fn main() {\n    println!(\"{}\", lib::add(1, 2))\n}\n",
    );
    std::fs::write(dir.join("lib.h"), header).unwrap();
    std::fs::write(dir.join("lib.c"), source).unwrap();
    let out =
        Command::new(dz()).args(["bind", "lib", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success(), "{said}");
    // Into another project's folder, or its own, it writes nothing (T-0847).
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("dazzle.toml"), "[module]\nname = \"other\"\n").unwrap();
    for (at, kept) in [(&other, "name = \"other\""), (&dir, "name = \"app\"")] {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .args(["--out", at.to_str().unwrap()])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success() && said.contains("another project"), "{said}");
        assert!(std::fs::read_to_string(at.join("dazzle.toml")).unwrap().contains(kept));
        assert!(!at.join("src/lib.dz").exists());
    }
    let binding = dir.join("bindings/lib");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    let text = std::fs::read_to_string(binding.join("src/lib.dz")).unwrap();
    // A struct of numbers is the binding's own; one holding a pointer is the library's; one
    // that is only a vector is std's, converted at each call (T-0751).
    assert!(text.contains("pub struct Shade {"), "{text}");
    assert!(!text.contains("pub struct Vec2 {"), "{text}");
    assert!(text.contains("pub fn scale(v: Vec2, by: f32) -> Vec2 {"), "{text}");
    assert!(manifest.contains("\"Buffer\""), "{manifest}");
    // A callback type taking a `va_list` is left out, read as the header writes it, whose
    // canonical type differs on each system (T-0709).
    assert!(!manifest.contains("\"LogFn\"") && !text.contains("LogFn"), "{manifest}\n{text}");
    // The library's paths lead back to it from the binding.
    assert!(manifest.contains("root         = \"../..\""), "{manifest}");
    assert!(text.contains("/// A red\npub const RED: Shade = Shade{"), "{text}");
    assert!(text.contains("/// Adds two numbers"), "{text}");
    assert!(text.contains("pub fn add(a: i32, b: i32) -> i32 {"), "{text}");
    assert!(text.contains("pub fn set_title(title: const &cstr) {"), "{text}");
    // A C `long` is 32 bits on Windows and the web, 64 elsewhere: a result is widened to
    // `i64`, which holds either, and an argument is set apart.
    assert!(text.contains("pub fn ticks() -> i64 {\n    return native::ticks() as i64"), "{text}");
    // A field named as a word Dazzle keeps, or one that begins a member, takes a `_`.
    assert!(text.contains("pub type_: i32") && text.contains("pub view_: i32"), "{text}");
    // Two C names Dazzle would spell alike: the second keeps its C name.
    assert!(
        text.contains("pub fn tick() -> i32 {") && text.contains("pub fn Tick() -> i32 {")
            || text.contains("pub fn Tick() -> i32 {") && text.contains("pub fn tick() -> i32 {"),
        "{text}"
    );
    assert!(text.contains("Named as C names it: `tick` is also `Tick`."), "{text}");
    // A `va_list` is nothing Dazzle can make: not bound, and said so.
    assert!(text.contains("// Not bound: `set_log`, `vlog`, which take a `va_list`"), "{text}");
    assert!(!text.contains("pub fn vlog(") && !text.contains("pub fn set_log("), "{text}");
    // A callback the header gives no name, returning a pointer, held as an address.
    assert!(text.contains("pub fn each(name_of: ^void) {"), "{text}");
    for apart in ["make_buffer", "free_buffer", "fill", "wait_for", "each"] {
        let at = text.find(&format!("pub fn {apart}(")).unwrap();
        assert!(text[..at].trim_end().lines().last().unwrap().starts_with("#[review("), "{apart}");
    }
    assert!(text.contains("take a slice, `[]mut i32`, and pass its length"), "{text}");
    assert!(text.contains("it is that type's `drop`"), "{text}");
    // A second run, the header as it was, keeps what the first wrote and adds nothing.
    let out =
        Command::new(dz()).args(["bind", "lib", "--path", dir.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("added 0 functions"), "{out:?}");
    assert_eq!(std::fs::read_to_string(binding.join("src/lib.dz")).unwrap(), text);
    assert!(!binding.join("src/added.dz").exists());
    // Checking the binding is the list of what awaits review, and nothing else.
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(checked.matches("warning[DZ0328]").count(), 5, "{checked}");
    assert_eq!(checked.matches("warning[").count() + checked.matches("error[").count(), 5);
    // A program on the binding: what is plain runs, warning-clean C included.
    let app = |main: &str| {
        std::fs::write(
            dir.join("dazzle.toml"),
            "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nlib = { path = \"bindings/lib\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap()
    };
    let out = app("fn main() {\n    lib::set_title(\"t\")\n    \
                   let v = lib::scale(Vec2{ x: 1, y: 2 }, 3)\n    \
                   println!(\"{} {} {} {} {}\", lib::add(1, 2), v.y, lib::brightness(lib::RED), \
                   lib::text_len(\"four\"), lib::ticks())\n    \
                   println!(\"{} {} {}\", lib::Tick(), lib::tick(), \
                   lib::first_type(lib::Event{ type_: 9, view_: 0 }))\n}\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "3 6 326 4 7\n1 2 9");
    assert!(!stderr.contains("warning"), "{stderr}");
    let out = app("fn main() {\n    lib::wait_for(3)\n}\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("error[DZ0327]: `wait_for` has not been reviewed yet"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz bind` drafts `std`'s vector for a library struct that is only one (spec §15.2,
/// D-0173 point 6, T-0751): two to four fields of one type, `f32` or `i32`, named `x, y`,
/// `x, y, z` or `x, y, z, w`, and a quaternion by its name. Each crosses converted field by
/// field, so the values come back right; a pointer to one is set apart, since many go to C
/// uncopied only where a test holds the layouts alike. A struct of any other shape stays
/// the binding's own, and a rerun adds nothing.
#[test]
fn a_binding_drafts_std_s_vectors() {
    let dir = scratch(
        "dz_bind_vectors",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = []\n",
        "fn main() {\n}\n",
    );
    std::fs::write(
        dir.join("lib.h"),
        "typedef struct V2 { float x, y; } V2;\n\
         typedef struct P2 { int x, y; } P2;\n\
         typedef struct V3 { float x, y, z; } V3;\n\
         typedef struct V4 { float x, y, z, w; } V4;\n\
         typedef struct Quaternion { float x, y, z, w; } Quaternion;\n\
         typedef struct I4 { int x, y, z, w; } I4;\n\
         typedef struct Mixed { float x; int y; } Mixed;\n\
         typedef struct Size { float w, h; } Size;\n\
         typedef struct Yx { float y, x; } Yx;\n\
         typedef struct D2 { double x, y; } D2;\n\
         typedef struct Bits { int x : 4; int y : 4; } Bits;\n\
         typedef struct Seg { V2 a; V2 b; } Seg;\n\
         V2 v2_add(V2 a, V2 b);\n\
         P2 p2_flip(P2 p);\n\
         V3 v3_scale(V3 v, float k);\n\
         float v4_sum(V4 v);\n\
         Quaternion q_conj(Quaternion q);\n\
         Seg seg_swap(Seg s);\n\
         int i4_sum(I4 v);\n\
         float size_area(Size s);\n\
         float yx_first(Yx v);\n\
         double d2_sum(D2 v);\n\
         int bits_sum(Bits b);\n\
         float mixed_sum(Mixed m);\n\
         float first_x(const V2 *ps, int n);\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.c"),
        "#include \"lib.h\"\n\
         V2 v2_add(V2 a, V2 b) { V2 r = { a.x + b.x, a.y + b.y }; return r; }\n\
         P2 p2_flip(P2 p) { P2 r = { p.y, p.x }; return r; }\n\
         V3 v3_scale(V3 v, float k) { V3 r = { v.x * k, v.y * k, v.z * k }; return r; }\n\
         float v4_sum(V4 v) { return v.x + v.y + v.z + v.w; }\n\
         Quaternion q_conj(Quaternion q) { Quaternion r = { -q.x, -q.y, -q.z, q.w }; return r; }\n\
         Seg seg_swap(Seg s) { Seg r = { s.b, s.a }; return r; }\n\
         int i4_sum(I4 v) { return v.x + v.y + v.z + v.w; }\n\
         float size_area(Size s) { return s.w * s.h; }\n\
         float yx_first(Yx v) { return v.y; }\n\
         double d2_sum(D2 v) { return v.x + v.y; }\n\
         int bits_sum(Bits b) { return b.x + b.y; }\n\
         float mixed_sum(Mixed m) { return m.x + (float)m.y; }\n\
         float first_x(const V2 *ps, int n) { return n > 0 ? ps[0].x : 0; }\n",
    )
    .unwrap();
    let bind = || {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let said = bind();
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    let binding = dir.join("bindings/lib");
    let text = std::fs::read_to_string(binding.join("src/lib.dz")).unwrap();
    for (c, dz) in [
        ("pub fn v2_add(a: Vec2, b: Vec2) -> Vec2 {", "V2"),
        ("pub fn p2_flip(p: Vec2i) -> Vec2i {", "P2"),
        ("pub fn v3_scale(v: Vec3, k: f32) -> Vec3 {", "V3"),
        ("pub fn v4_sum(v: Vec4) -> f32 {", "V4"),
        ("pub fn q_conj(q: Quat) -> Quat {", "Quaternion"),
    ] {
        assert!(text.contains(c), "{c}\n{text}");
        assert!(!text.contains(&format!("pub struct {dz} {{")), "{dz}\n{text}");
    }
    // A struct holding vectors is the binding's own, its fields std's.
    assert!(text.contains("pub struct Seg {\n    pub a: Vec2\n    pub b: Vec2\n}"), "{text}");
    // Not a vector: four `i32`s (std has no `Vec4i`), two types, other names, another order,
    // `double`s, bit-fields.
    for own in ["I4", "Mixed", "Size", "Yx", "D2"] {
        assert!(text.contains(&format!("pub struct {own} {{")), "{own}\n{text}");
    }
    assert!(!text.contains("bits_sum(b: Vec2i)"), "{text}");
    // A pointer to many is the review's: uncopied only once a test holds the layouts alike.
    let at = text.find("pub fn first_x(").unwrap();
    assert!(text[..at].contains("Many `Vec2` go to C uncopied only once a test"), "{text}");
    // A rerun adds nothing.
    let again = bind();
    assert!(again.contains("added 0 functions"), "{again}");
    assert_eq!(std::fs::read_to_string(binding.join("src/lib.dz")).unwrap(), text);
    // A program on the draft: each value crosses and comes back right, in warning-clean C.
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { path = \"bindings/lib\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        "fn main() {\n    \
         let v = lib::v2_add(Vec2{ x: 1, y: 2 }, Vec2{ x: 10, y: 20 })\n    \
         let p = lib::p2_flip(Vec2i{ x: 3, y: 4 })\n    \
         let w = lib::v3_scale(Vec3{ x: 1, y: 2, z: 3 }, 2)\n    \
         let q = lib::q_conj(Quat{ x: 1, y: 2, z: 3, w: 4 })\n    \
         let s = lib::seg_swap(lib::Seg{ a: Vec2{ x: 1, y: 2 }, b: Vec2{ x: 5, y: 6 } })\n    \
         println!(\"{} {} {} {} {} {}\", v.x, v.y, p.x, p.y, w.z, lib::v4_sum(Vec4{ x: 1, y: 2, z: 3, w: 4 }))\n    \
         println!(\"{} {} {} {} {} {}\", q.x, q.w, s.a.x, s.b.y, lib::i4_sum(lib::I4{ x: 1, y: 2, z: 3, w: 4 }), lib::size_area(lib::Size{ w: 2, h: 3 }))\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
    assert_eq!(normalise(&stdout), "11 22 4 3 6 10\n-1 4 5 2 10 6");
}

/// `dz bind` on a binding that exists (T-0682, D-0173 point 7): what a person wrote is
/// kept, what the header adds is written in a file of its own, and a function the header
/// changed or took away is marked for review, so no program calls it until it is looked at.
#[test]
fn a_binding_follows_its_header() {
    let header = |extra: &str| {
        format!(
            "#include <stdarg.h>\n\
             typedef struct Vec2 {{ float x, y; }} Vec2;\n\
             int add(int a, int b);\n\
             int twice(int a);\n\
             int keep(int a);\n\
             typedef struct Buf {{ int *data; }} Buf;\n\
             typedef struct rlData {{ int *p; }} rlData;\n\
             typedef struct rlPair {{ int a, b; }} rlPair;\n\
             void init_gl(void);\n\
             void vsay(const char *f, va_list a);\n\
             typedef void (*LogFn)(const char *f, va_list a);\n\
             void set_log(LogFn f);\n\
             void gone(int a);\n{extra}"
        )
    };
    let dir = scratch(
        "dz_bind_again",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = []\n",
        "fn main() {\n    println!(\"{}\", lib::add(1, 2))\n}\n",
    );
    std::fs::write(dir.join("lib.h"), header("")).unwrap();
    std::fs::write(
        dir.join("lib.c"),
        "#include \"lib.h\"\nint add(int a, int b) { return a + b; }\n",
    )
    .unwrap();
    let bind = || {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (ok, said) = bind();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(ok, "{said}");
    let source = dir.join("bindings/lib/src/lib.dz");
    let first = std::fs::read_to_string(&source).unwrap();
    // Each function records the declaration it was written from.
    assert!(first.contains("/// The library's `add`: `int add(int a, int b)`."), "{first}");
    // A review: `add` renamed and given a body of its own, `keep` made `unsafe`, and `Buf`,
    // which the draft exported as it is, taken out of the export list for a type of the
    // binding's own that holds one (T-0703).
    // It also leaves `init_gl` out on purpose, saying why, and holds `rlData`, a type named
    // in lowercase, as `native::rlData` (T-0714).
    assert!(first.contains("// Not bound: `set_log`, `vsay`, which take a `va_list`."), "{first}");
    let lines: Vec<&str> = first.lines().collect();
    let doc = lines.iter().position(|l| l.contains("The library's `init_gl`")).unwrap();
    let top = (0..=doc).rev().take_while(|&i| lines[i].starts_with("///")).last().unwrap();
    let end = (doc..lines.len()).find(|&i| lines[i] == "}").unwrap();
    let left_out = [
        &lines[..top],
        &["// Not bound: `init_gl`: the library calls it itself, and twice frees its tables."],
        &lines[end + 1..],
    ]
    .concat()
    .join("\n");
    // `rlPair` copied under a name of the binding's own, which keeps the draft's doc line; a
    // function bound by hand, `set_log`, which the import cannot read; and a doc line that
    // writes a call, not a name: none is lost or gone when the binding is run again.
    let lines: Vec<&str> = left_out.lines().collect();
    let pair = lines.iter().position(|l| l.starts_with("/// The library's `rlPair`")).unwrap();
    let end = (pair..lines.len()).find(|&i| lines[i] == "}").unwrap();
    let left_out = [&lines[..pair], &lines[end + 1..]].concat().join("\n")
        + "\n/// The library's `rlPair`, as the binding holds it.\npub struct Pair {\n    \
           pub a: i32\n    pub b: i32\n}\n\n/// The library's `set_log`, through C of the binding's \
           own.\npub fn log_to() {}\n\n/// The library's `add(1, 2)`, written out.\npub fn \
           three() -> i32 {\n    return 3\n}\n";
    let reviewed = left_out
        .replace("pub fn add(a: i32, b: i32) -> i32 {", "pub fn sum(a: i32, b: i32) -> i32 {")
        .replace("pub fn keep(a: i32) -> i32 {", "pub unsafe fn keep(a: i32) -> i32 {")
        + "\npub struct Buffer {\n    m: native::Buf\n}\n\npub struct Data {\n    m: native::rlData\n}\n";
    assert!(reviewed.contains("pub unsafe fn keep("), "{first}");
    assert!(!reviewed.contains("fn init_gl("), "{reviewed}");
    std::fs::write(&source, &reviewed).unwrap();
    let manifest = dir.join("bindings/lib/dazzle.toml");
    let exports = std::fs::read_to_string(&manifest).unwrap();
    let kept = exports.replace("\"Buf\",", "").replace("\"rlData\",", "");
    assert!(!kept.contains("rlData"), "{exports}");
    std::fs::write(&manifest, &kept).unwrap();
    // The library's next version: `twice` takes a second argument, `gone` is gone, and
    // `scale` and `Vec3` are new.
    std::fs::write(
        dir.join("lib.h"),
        header("Vec2 scale(Vec2 v, float by);\ntypedef struct Vec3 { float x, y, z; } Vec3;\n")
            .replace("int twice(int a);", "int twice(int a, int b);")
            .replace("void gone(int a);\n", ""),
    )
    .unwrap();
    let (ok, said) = bind();
    assert!(ok, "{said}");
    assert!(said.contains("added 1 function ("), "{said}");
    assert!(said.contains("marked 1 the library changed and 1 it no longer has"), "{said}");
    let again = std::fs::read_to_string(&source).unwrap();
    // Kept as the person left it.
    assert!(again.contains("pub fn sum(a: i32, b: i32) -> i32 {"), "{again}");
    // Changed: marked, with what it was and is, and the doc comment says what it is now.
    assert!(
        again.contains("#[review(\"the library changed `twice`: it was `int twice(int a)`, it is now `int twice(int a, int b)`\")]"),
        "{again}"
    );
    assert!(again.contains("/// The library's `twice`: `int twice(int a, int b)`."), "{again}");
    assert!(again.contains("#[review(\"the library no longer has `gone`"), "{again}");
    // New: in a file of its own, and the new type, only a vector, std's with its
    // conversions (T-0751).
    let added = std::fs::read_to_string(dir.join("bindings/lib/src/added.dz")).unwrap();
    assert!(added.contains("pub fn scale(v: Vec2, by: f32) -> Vec2 {"), "{added}");
    assert!(added.contains("fn vec3_to_c(v: Vec3) -> native::Vec3 {"), "{added}");
    assert!(!added.contains("pub struct Vec3 {"), "{added}");
    assert!(!added.contains("pub struct Vec2 {"), "{added}");
    assert!(!added.contains("fn add("), "{added}");
    assert!(!added.contains("fn keep("), "{added}");
    // What the binding says it leaves out is not added back, the draft's `va_list` form nor
    // the review's own (T-0714).
    assert!(!added.contains("init_gl") && !added.contains("vsay"), "{added}");
    assert!(!added.contains("set_log"), "{added}");
    assert!(!added.contains("rlPair"), "{added}");
    // What the review took out of the export list stays out, whatever its case.
    let exports = std::fs::read_to_string(&manifest).unwrap();
    assert!(!exports.contains("\"Buf\"") && !exports.contains("rlData"), "{exports}");
    // Checking it: the two marked, nothing else, so a program cannot call either.
    let out = Command::new(dz())
        .args(["check", dir.join("bindings/lib").to_str().unwrap()])
        .output()
        .unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(checked.matches("warning[DZ0328]").count(), 2, "{checked}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz bind` on a C++ header (T-0683, T-0688): a function in a namespace is called through
/// it, an overloaded name is bound once, a struct only a constructor builds is copied through
/// the one that takes its fields, a class with methods stays the library's, and a reference
/// result is set apart. A type in a namespace is exported by its path, `"ui::Mode"`, which a
/// program reaches by it, `b::ui::Mode`, and nothing else of the namespace (D-0174). The
/// draft checks with nothing but what awaits review.
#[test]
fn a_binding_is_generated_from_a_cpp_header() {
    let header = "#pragma once\n\
                  struct V2 { float x, y; V2(float x, float y) : x(x), y(y) {} };\n\
                  namespace ui {\n\
                  int area(int w, int h);\n\
                  float length(V2 v);\n\
                  void show(const V2 *v);\n\
                  void show(const V2 &v);\n\
                  int &counter();\n\
                  enum class Mode { Fast, Slow };\n\
                  Mode mode_of(int n);\n\
                  struct Vec3 { float x, y, z; float length() const; };\n\
                  float len3(Vec3 v);\n\
                  }\n";
    let dir = scratch(
        "dz_bind_cpp",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nui = { cpp = \"ui\" }\n\n[cpp.libs.ui]\n\
         sources = [\"ui.cpp\"]\ninclude_dirs = [\".\"]\nimport = [\"ui.hpp\"]\n\
         thread_safe = true\nkeeps = []\n",
        "fn main() {\n    println!(\"{}\", ui::ui::area(2, 3))\n}\n",
    );
    std::fs::write(dir.join("ui.hpp"), header).unwrap();
    std::fs::write(dir.join("ui.cpp"), "#include \"ui.hpp\"\n").unwrap();
    let out =
        Command::new(dz()).args(["bind", "ui", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success(), "{said}");
    let binding = dir.join("bindings/ui");
    let text = std::fs::read_to_string(binding.join("src/ui.dz")).unwrap();
    assert!(text.contains("return native::ui::area(w, h)"), "{text}");
    assert!(text.contains("return native::V2(v.x, v.y)"), "{text}");
    assert!(text.contains("return native::ui::length(v2_to_c(v))"), "{text}");
    assert_eq!(text.matches("pub fn show(").count(), 1, "{text}");
    let at = text.find("pub fn counter(").unwrap();
    assert!(text[..at].contains("a reference to `i32`: into what, and for how long?"), "{text}");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(manifest.contains("\"ui::Mode\"") && manifest.contains("\"ui::Vec3\""), "{manifest}");
    assert!(text.contains("pub fn mode_of(n: i32) -> ui::Mode {"), "{text}");
    // `Vec3` has a method, so it is not copied into a struct of the binding's.
    assert!(!text.contains("pub struct Vec3"), "{text}");
    assert!(text.contains("`ui::Vec3` is a C++ class with methods, crossing by value"), "{text}");
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    let apart = checked.matches("warning[DZ0328]").count();
    assert!(apart >= 2, "{checked}");
    assert_eq!(checked.matches("warning[").count() + checked.matches("error[").count(), apart);
    // A program on the binding reaches the type by its path; the namespace's other
    // declarations, never exported, are not there.
    let program = |name: &str, body: &str| {
        let app = scratch(
            name,
            "[module]\nname = \"user\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nb = { path = \"../dz_bind_cpp/bindings/ui\" }\n",
            body,
        );
        let out = Command::new(dz()).args(["check", app.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&app);
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let typed = program(
        "dz_bind_cpp_user",
        "fn main() {\n    let m: b::ui::Mode = b::mode_of(1)\n    if m == b::ui::Mode::Slow {\n        \
         println!(\"{}\", b::area(2, 3))\n    }\n}\n",
    );
    assert!(!typed.contains("error[") && !typed.contains("warning["), "{typed}");
    let refused = program(
        "dz_bind_cpp_user_bad",
        "fn main() {\n    println!(\"{}\", b::ui::area(2, 3))\n}\n",
    );
    assert_eq!(refused.matches("error[").count(), 1, "{refused}");
    assert!(refused.contains("has no `area`"), "{refused}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a header calls by a word Dazzle keeps cannot be written in a binding, so the draft leaves
/// it out and says so, and checks as it is (T-0971): it was written, and did not parse. A field
/// so called keeps its struct the library's, and a parameter is renamed. A callback type in a
/// namespace is named by its path.
#[test]
fn a_binding_renames_what_dazzle_cannot_name() {
    let header = "#pragma once\n\
                  struct impl { int x; };\n\
                  struct Plain { int x; };\n\
                  struct Odd { int in; int x; };\n\
                  int match(int a);\n\
                  int takes(impl v);\n\
                  int odd(Odd v);\n\
                  int plain(Plain mut, int defer);\n\
                  using Fn = int (*)(int);\n\
                  int with(Fn f);\n\
                  namespace n { using Inner = void (*)(int, float); int call(Inner f); int as(int a); }\n";
    let dir = scratch(
        "dz_bind_keywords",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nk = { cpp = \"k\" }\n\n[cpp.libs.k]\n\
         include_dirs = [\".\"]\nimport = [\"k.hpp\"]\nthread_safe = true\nkeeps = []\n",
        "fn main() {}\n",
    );
    std::fs::write(dir.join("k.hpp"), header).unwrap();
    let out =
        Command::new(dz()).args(["bind", "k", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success() && !said.contains("syntax errors"), "{said}");
    let binding = dir.join("bindings/k");
    let text = std::fs::read_to_string(binding.join("src/k.dz")).unwrap();
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(!text.contains("// Not bound"), "{text}");
    for name in
        ["impl = \"impl_\"", "\"Odd.in\" = \"in_\"", "match = \"match_\"", "\"n::as\" = \"as_\""]
    {
        assert!(manifest.contains(name), "{name}: {manifest}");
    }
    assert!(text.contains("pub fn takes(v: impl_) -> i32 {"), "{text}");
    assert!(text.contains("pub struct Odd {") && text.contains("native::match_(a)"), "{text}");
    assert!(text.contains("pub fn plain(mut_: Plain, defer_: i32) -> i32 {"), "{text}");
    assert!(text.contains("(f: n::Inner)") && text.contains("(f: Fn)"), "{text}");
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!checked.contains("error["), "{checked}\n{text}");
    // Run again, the names it has are the binding's own, and the library still has them.
    let out =
        Command::new(dz()).args(["bind", "k", "--path", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(binding.join("src/k.dz")).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A binding over another binding's types (T-0693): `top.h` includes `base.h`, whose binding
/// the project depends on. `dz bind top` leaves `base.h`'s functions to that binding, takes
/// its copy of `Box` as `base::Box`, converting it here, sets apart a function taking a
/// struct of it that holds a pointer, builds `top` against `base`'s recipe through `uses` (spec §15.1), and
/// drops the prefix `--strip-prefix` names. The program on it runs.
#[test]
fn a_binding_is_written_over_another_bindings_types() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("dz_bind_over_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "base/base.h",
        "#pragma once\ntypedef struct Box { int w; int h; } Box;\n\
         typedef struct Pic { int *pixels; } Pic;\nint base_area(Box b);\n",
    );
    write("base/base.c", "#include \"base.h\"\nint base_area(Box b) { return b.w * b.h; }\n");
    // The first project makes `base`'s binding, as `dz bind` writes it.
    write(
        "base/dazzle.toml",
        "[module]\nname = \"maker\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nbase = { cpp = \"base\" }\n\n[cpp.libs.base]\n\
         sources = [\"base.c\"]\ninclude_dirs = [\".\"]\nimport = [\"base.h\"]\nkeeps = []\n",
    );
    write("base/src/main.dz", "fn main() {}\n");
    let bind = |args: &[&str]| {
        let out = Command::new(dz()).arg("bind").args(args).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), said)
    };
    let (ok, said) = bind(&["base", "--path", dir.join("base").to_str().unwrap()]);
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(ok, "{said}");
    // The second imports `top.h`, which includes `base.h`, beside `base`'s binding.
    write(
        "top/top.h",
        "#pragma once\n#include \"base.h\"\nint top_sum(Box b, int k);\nvoid top_show(Pic p);\n\
         void top_fill(int *out, int n);\n",
    );
    write("top/top.c", "#include \"top.h\"\nint top_sum(Box b, int k) { return base_area(b) + k; }\nvoid top_show(Pic p) { (void)p; }\n\
         void top_fill(int *out, int n) { for (int i = 0; i < n; i++) out[i] = i; }\n");
    write(
        "top/dazzle.toml",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nbase = { path = \"../base/bindings/base\" }\n\
         top = { cpp = \"top\" }\n\n[cpp.libs.top]\nsources = [\"top.c\"]\n\
         include_dirs = [\".\"]\nimport = [\"top.h\"]\nuses = [\"base\"]\nkeeps = []\n\
         spans = [\"top_fill(out, n)\"]\n",
    );
    write("top/src/main.dz", "fn main() {}\n");
    let top = dir.join("top");
    let (ok, said) = bind(&["top", "--path", top.to_str().unwrap(), "--strip-prefix", "top_"]);
    assert!(ok, "{said}");
    let binding = top.join("bindings/top");
    let text = std::fs::read_to_string(binding.join("src/top.dz")).unwrap();
    assert!(text.contains("pub fn sum(b: base::Box, k: i32) -> i32 {"), "{text}");
    assert!(text.contains("return native::top_sum(box_to_c(b), k)"), "{text}");
    assert!(text.contains("fn box_to_c(v: base::Box) -> native::Box {"), "{text}");
    // A pointer `spans` pairs with its length is a slice, passed as it is.
    assert!(text.contains("pub fn fill(out: &mut []i32) {"), "{text}");
    // `base.h`'s own are `base`'s: neither its function nor a copy of `Box` is here.
    assert!(!text.contains("base_area") && !text.contains("pub struct Box"), "{text}");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(
        manifest.contains("base = { path = \"../../../base/bindings/base\", pub = true }"),
        "{manifest}"
    );
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!checked.contains("error["), "{checked}");
    assert_eq!(checked.matches("warning[DZ0328]").count(), 1, "{checked}");
    // A program on both bindings: `base::Box` goes to `top` as it is.
    write(
        "user/dazzle.toml",
        "[module]\nname = \"user\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\ntop = { path = \"../top/bindings/top\" }\n",
    );
    write(
        "user/src/main.dz",
        "fn main() {\n    println!(\"{}\", top::sum(top::base::Box{ w: 3, h: 4 }, 2))\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", dir.join("user").to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "14");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §6.7, §7.7 (D-0094 point 7, T-0136): a clause names a static in another module as
/// an expression does, `world::SCORES`, and a caller that leaves its callee's kill out is
/// told to add it, spelt that way, which `dz fix` writes; the program then checks clean.
#[test]
fn a_clause_names_a_static_in_another_module() {
    let dir = scratch(
        "dz_static_clause",
        "[module]\nname = \"game\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nworld = { path = \"world\" }\n",
        "#[main_thread]\nfn named(v: i32) kills world::SCORES.list@items {\n    world::add(v)\n}\n\n\
         #[main_thread]\nfn unnamed(v: i32) {\n    world::add(v)\n}\n\n\
         fn main() {\n    named(1)\n    unnamed(2)\n}\n",
    );
    std::fs::create_dir_all(dir.join("world/src")).unwrap();
    std::fs::write(
        dir.join("world/dazzle.toml"),
        "[module]\nname = \"world\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("world/src/lib.dz"),
        "pub struct Scores {\n    pub list: List<i32> = List<i32>()\n}\n\n\
         pub static SCORES: Scores = Scores{}\n\n\
         #[main_thread]\npub fn add(v: i32) kills SCORES.list@items {\n    SCORES.list.push(v)\n}\n",
    )
    .unwrap();
    let check = || {
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let before = check();
    assert_eq!(before.matches("DZ0415").count(), 1, "{before}");
    assert!(before.contains("main.dz:8:"), "the kill is `unnamed`'s call:\n{before}");
    let out = Command::new(dz()).args(["fix", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let main = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    assert!(main.contains("fn unnamed(v: i32) kills world::SCORES.list@items {"), "{main}");
    let after = check();
    assert!(!after.contains("error"), "{after}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_imported_handle_cannot_be_held_by_value() {
    // spec §15.2, §18.40 — the header declares `Handle` and never defines it, so nothing
    // here knows its size. Behind a pointer it is exactly what the library hands out.
    let dir = scratch(
        "dz_import_handle",
        "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn keep(h: ^api::Handle) -> ^api::Handle {\n    return h\n}\n\n\
         fn main() {\n    let h = api::api_open()\n    let _ = keep(h)\n    \
         let bad: api::Handle\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef struct Handle Handle;\nextern \"C\" Handle *api_open(void);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(
        stderr.matches("DZ0704").count(),
        1,
        "expected one handle-by-value error:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_handle_is_named_by_another_handle_but_never_held_by_value() {
    // D-0150, spec §15.2 — `std::vector<std::string>*` is `^mut api::std::vector<api::std::string>`:
    // a handle's arguments only name types, so a handle is one. A `List` holds its elements,
    // so `List<api::std::string>` is still a handle by value.
    let dir = scratch(
        "dz_import_handle_args",
        "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\n",
        "fn main() {\n    let names: ^mut api::std::vector<api::std::string> = api::names()\n    \
         let _ = names\n    let bad = List<api::std::string>()\n    let _ = bad\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\n#include <string>\n#include <vector>\nstd::vector<std::string>* names();\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 1, "expected one error:\n{stderr}");
    assert_eq!(stderr.matches("DZ0704").count(), 1, "expected a handle by value:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_c_union_literal_sets_one_member() {
    // spec §15.2, §18.41 — the members are the same memory, so setting two writes the same
    // bytes twice and only the last survives.
    let dir = scratch(
        "dz_import_union",
        "[module]\nname = \"u\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn main() {\n    let one = api::Value{ as_int: 1 }\n    \
         let two = api::Value{ as_int: 1, as_float: 2.0 }\n    \
         println!(\"{} {}\", one.as_int, two.as_int)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef union Value { int as_int; float as_float; } Value;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0705").count(), 1, "expected one union-literal error:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cpp_class_with_virtual_functions_is_not_built_with_a_literal() {
    // spec §15.2, T-0367 — a class with a virtual function is no C++ aggregate: a literal
    // would write its fields and leave its vtable out, and the virtual call would crash. The
    // default constructor C++ gives it is imported, and is what the help names; a plain
    // struct's literal is still how one is written.
    let dir = scratch(
        "dz_import_virtual_literal",
        "[module]\nname = \"v\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nlib = { cpp = \"api\", namespaces = [\"pr\"] }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\nkeeps = []\n",
        "fn main() {\n    let mut p = pr::Poly{ x: 2 }\n    let mut q = pr::Poly()\n    \
         let plain = pr::Plain{ x: 1 }\n    \
         println!(\"{} {} {}\", pr::call(&mut p), pr::call(&mut q), plain.x)\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\nnamespace pr {\nclass Poly {\npublic:\n    virtual int f() { return 1; }\n    \
         int x = 0;\n};\nstruct Plain { int x; };\ninline int call(Poly& p) { return p.f(); }\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 1, "expected one error:\n{stderr}");
    assert_eq!(stderr.matches("DZ0710").count(), 1, "expected the literal refused:\n{stderr}");
    assert!(stderr.contains("`pr::Poly()`"), "the help names the constructor:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0369: the hazards at the C++ boundary that are refused at compile time, one program
/// each, each refused once with its code. The ones that are defined at run time are
/// `tests/run/cpphazards`.
#[test]
fn cpp_interop_hazards_are_refused() {
    const HEADER: &str = "#pragma once
namespace hz {
class Grower {
public:
    Grower();
    Grower(const Grower&) = delete;
    ~Grower();
    int& at(int i);
    const int& peek(int i) const;
    int* data_ptr();
    void grow();
    int& operator[](int i);
private:
    int* data;
    int n;
};
class Table {
public:
    Table();
    const int& operator[](int i) const;
private:
    int cells[4];
};
void refill(Grower& g, const int& value);
void fill_n(int* out, int n, int v);
const int& identity(const int& x);
const char* transient(int i);
class Abstract {
public:
    virtual ~Abstract() = default;
    virtual int g() const = 0;
};
class Base {
public:
    Base() {}
    virtual int f() const { return 7; }
};
class Derived : public Base {
public:
    Derived() {}
    int f() const override { return 9; }
};
class Kept {
public:
    explicit Kept(int v) : v(v) {}
    Kept(Kept&& o) : v(o.v) {}
    int v;
};
struct RefMember {
    int& r;
    int read() const { return r; }
};
struct ConstMember {
    const int k;
    int v;
};
struct Bits {
    int s : 3;
    unsigned u : 4;
};
#pragma pack(push, 1)
struct Packed {
    char c;
    int i;
};
struct Inner { int v; int get() const { return v; } };
struct Outer { char c; Inner nested; int xs[2]; };
#pragma pack(pop)
class PrivateInit {
public:
    int get() const { return secret; }
private:
    int secret = 42;
};
struct HoldsVirtual {
    Base inner;
    int n;
};
class Owner {
public:
    explicit Owner(int v);
    ~Owner();
private:
    int* p;
};
struct HoldsOwner {
    Owner o;
    int n;
};
}
";
    let cases: &[(&str, &str, &str)] = &[
        // An abstract class has no constructor to call, nor a literal (spec §15.2).
        ("abstract_ctor", "    let a = hz::Abstract()\n    println!(\"{}\", a.g())\n", "DZ0503"),
        ("abstract_literal", "    let a = hz::Abstract{}\n    println!(\"{}\", a.g())\n", "DZ0710"),
        // A reference a method returns into its object, held across a method that may free
        // what it points into: every C++ method may kill its object (D-0094).
        (
            "ref_across_method",
            "    let mut g = hz::Grower()\n    let r = g.at(0)\n    g.grow()\n    r = 5\n",
            "DZ0413",
        ),
        // A function killing through `T&` while reading through `const T&` into the same
        // object: refused, though `&mut x` and `&x` to one that kills nothing are not.
        (
            "kill_and_read_one_object",
            "    let mut g = hz::Grower()\n    hz::refill(&mut g, g.peek(0))\n",
            "DZ0413",
        ),
        // A `const` method ends nothing of its object, which it only reads (T-0966); one that
        // is not does, whatever else is called.
        (
            "const_methods_end_nothing",
            "    let mut g = hz::Grower()\n    let a = g.peek(0)\n    let b = g.peek(1)\n    \
             println!(\"{} {}\", a, b)\n    let r = g.at(0)\n    println!(\"{}\", g.peek(1))\n    r = 5\n",
            "",
        ),
        (
            "const_then_not",
            "    let mut g = hz::Grower()\n    let a = g.peek(0)\n    g.grow()\n    println!(\"{}\", a)\n",
            "DZ0413",
        ),
        // A raw pointer into the object is tied to it as a reference is.
        (
            "pointer_across_method",
            "    let mut g = hz::Grower()\n    let p = g.data_ptr()\n    g.grow()\n    \
             hz::fill_n(p, 4, 7)\n",
            "DZ0413",
        ),
        // A reference C++ hands back into an argument does not outlive the argument.
        (
            "ref_to_local_returned",
            "    println!(\"{}\", get(&1))\n}\n\n#[main_thread]\nfn get(y: &i32) -> &i32 in y {\n    \
             let x = 5\n    return hz::identity(&x)\n",
            "DZ0413",
        ),
        // A C string C++ returns is tied to nothing, so it does not become a reference.
        ("untied_c_string", "    let a = hz::transient(1) or \"none\"\n    println!(\"{}\", a)\n", "DZ0418"),
        // A derived class is not its base by value: no slicing.
        ("slice_to_base", "    let b: hz::Base = hz::Derived()\n    println!(\"{}\", b.f())\n", "DZ0501"),
        // A class kept on the heap with no default constructor has no default.
        ("heap_kept_no_default", "    let k: hz::Kept\n    println!(\"{}\", k.v)\n", "DZ0590"),
        // Nor has an abstract class, which C++ makes only as a part of another (T-0368).
        ("abstract_no_value", "    let a: hz::Abstract\n    println!(\"{}\", a.g())\n", "DZ0590"),
        // A reference member is bound by a constructor, which this class has none of (T-0376).
        ("reference_member_literal", "    let r = hz::RefMember{}\n    println!(\"{}\", r.read())\n", "DZ0710"),
        // A `const` member is set by a literal and never written after (T-0384).
        (
            "const_member_assigned",
            "    let mut k = hz::ConstMember{ k: 3, v: 1 }\n    k.k = 4\n    println!(\"{}\", k.v)\n",
            "DZ0711",
        ),
        (
            "const_member_mut_ref",
            "    let mut k = hz::ConstMember{ k: 3, v: 1 }\n    let r = &mut k.k\n    println!(\"{}\", r)\n",
            "DZ0711",
        ),
        // A constant that does not fit a bit-field, assigned or in a literal (T-0382).
        (
            "bitfield_constant_assigned",
            "    let mut b = hz::Bits{ s: 3 }\n    b.u = 20\n    println!(\"{}\", b.u)\n",
            "DZ0502",
        ),
        ("bitfield_constant_literal", "    let b = hz::Bits{ s: 7 }\n    println!(\"{}\", b.u)\n", "DZ0502"),
        // A member of a packed class may sit at any byte: no reference to it (T-0383).
        (
            "packed_member_address",
            "    let p = hz::Packed{ c: 1, i: 2 }\n    let r = &p.i\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        // Nor a method call on one, which is handed its address, nor a reference to a place
        // inside one: an element of an array member, or a member of a class member (T-0399).
        (
            "packed_member_method",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             println!(\"{}\", o.nested.get())\n",
            "DZ0706",
        ),
        (
            "packed_member_element_address",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             let r = &o.xs[1]\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        (
            "packed_member_member_address",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             let r = &o.nested.v\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        // Read by value, each is fine: C reads a packed struct's members where they are, and
        // a format argument is copied first. A method is called on a copy.
        (
            "packed_member_read_by_value",
            "    let mut o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             o.xs[0] = 9\n    let inner = o.nested\n    let x = o.xs[1]\n    \
             println!(\"{} {} {} {}\", inner.get(), x, o.xs[0], o.nested.v)\n    \
             for e in o.xs {\n        println!(\"{}\", e)\n    }\n",
            "",
        ),
        // A private member, a member with a vtable, and a member with no default
        // constructor: each class is no aggregate a literal builds as C++ would (T-0375).
        ("private_member_literal", "    let p = hz::PrivateInit{}\n    println!(\"{}\", p.get())\n", "DZ0710"),
        ("virtual_member_literal", "    let h = hz::HoldsVirtual{ n: 1 }\n    println!(\"{}\", h.n)\n", "DZ0710"),
        ("no_default_member_literal", "    let h = hz::HoldsOwner{ n: 1 }\n    println!(\"{}\", h.n)\n", "DZ0710"),
        // Without `keeps`, a C++ constructor is `unsafe` to call: C++ hands it `this`, which it
        // could keep (spec §15.2). The recipe of this case alone leaves `keeps` out.
        ("unvouched_constructor", "    let k = hz::Kept(1)\n    println!(\"{}\", k.v)\n", "DZ0528"),
        // A non-`const` `operator[]` may grow its object, so a view into it dies at the next
        // `g[i]` (T-0374); one into another object does not, nor does a `const` one's.
        (
            "index_grows_its_object",
            "    let mut g = hz::Grower()\n    let r = &mut g[0]\n    g[100] = 1\n    r = 5\n",
            "DZ0413",
        ),
        (
            "index_into_another_object",
            "    let mut g = hz::Grower()\n    let mut h = hz::Grower()\n    let r = &mut h[0]\n    \
             g[100] = 1\n    r = 5\n",
            "",
        ),
        (
            "const_index_kills_nothing",
            "    let t = hz::Table()\n    let a = &t[0]\n    let b = t[1]\n    println!(\"{} {}\", a, b)\n",
            "",
        ),
    ];
    for (name, body, code) in cases {
        let keeps = if *name == "unvouched_constructor" { "" } else { "keeps = []\n" };
        let dir = scratch(
            &format!("dz_cpp_hazard_{name}"),
            &format!(
                "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\nlib = {{ cpp = \"api\", namespaces = [\"hz\"] }}\n\n\
                 [cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\n{keeps}"
            ),
            &format!("fn main() {{\n{body}}}\n"),
        );
        std::fs::write(dir.join("api.hpp"), HEADER).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        if code.is_empty() {
            assert_eq!(stderr.matches("error[").count(), 0, "{name}: expected no error:\n{stderr}");
            continue;
        }
        assert_eq!(stderr.matches("error[").count(), 1, "{name}: expected one error:\n{stderr}");
        assert!(stderr.contains(&format!("error[{code}]")), "{name}: expected {code}:\n{stderr}");
    }
}

/// The C side of T-0369's probes: each program reached undefined behaviour under ASan or
/// UBSan, and is now refused with one error, or accepted where the case's code is empty.
/// A header has no place in `tests/errors/`, whose programs are single files, so the
/// refusals are here, as `cpp_interop_hazards_are_refused` holds C++'s.
#[test]
fn c_interop_hazards_are_refused() {
    const HEADER: &str = "#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef enum Mode { MODE_A, MODE_B } Mode;
typedef struct Pair { int code; bool down; } Pair;
typedef union Overlap { uint32_t n; bool b; Mode mode; const char* text; uintptr_t addr; Pair pair; float f[2]; } Overlap;
size_t name_len(const char* s);
typedef struct Config { int (*on_tick)(int); const char* name; int value; } Config;
int run_config(Config c);
typedef struct Person Person;
Person* make_person(const char* name);
void free_person(Person* p);
int* first_score(Person* p);
const char* person_name(Person* p);
void fill_n(int* out, size_t n, int v);
size_t nn_len(const char* s) __attribute__((nonnull(1)));
size_t nn_len2(const char* _Nonnull s);
#ifdef __cplusplus
int& score_ref(Person* p);
#endif
int run_cb(int (*cb)(int), int x);
int run_cb_here(int (*cb)(int), int x);
typedef struct Hooks { int (*on_main)(int); int (*anywhere)(int); } Hooks;
int run_hooks(Hooks h);
";
    let cases: &[(&str, &str, &str)] = &[
        // A union member with invalid bit patterns is read only in `unsafe` (T-0380).
        ("union_bool_read", "    let u = c::Overlap{ n: 2 }\n    println!(\"{}\", u.b)\n", "DZ0528"),
        ("union_pointer_read", "    println!(\"{}\", c::name_len(c::Overlap{ addr: 16 }.text))\n", "DZ0528"),
        ("union_enum_read", "    let u = c::Overlap{ n: 9 }\n    let m = u.mode\n", "DZ0528"),
        ("union_struct_read", "    let u = c::Overlap{ n: 9 }\n    let p = u.pair\n", "DZ0528"),
        ("union_struct_part_read", "    let u = c::Overlap{ n: 9 }\n    let d = u.pair.down\n", "DZ0528"),
        // A number is any bits, and so is a number inside a struct member; writing any
        // member is safe; `unsafe` vouches for the rest.
        (
            "union_number_read",
            "    let u = c::Overlap{ n: 2 }\n    println!(\"{} {} {}\", u.n, u.pair.code, u.f[1])\n",
            "",
        ),
        (
            "union_member_written",
            "    let mut u = c::Overlap{ n: 2 }\n    u.b = true\n    u.pair.down = false\n    \
             println!(\"{}\", u.n)\n",
            "",
        ),
        (
            "union_read_in_unsafe",
            "    let u = c::Overlap{ b: true }\n    println!(\"{}\", unsafe { u.b })\n",
            "",
        ),
        // A C function pointer may be null, so it is `fn(…)?`, called through `or` or
        // `if let` (T-0381).
        (
            "fn_pointer_called_unchecked",
            "    let cfg = c::Config{ value: 3 }\n    println!(\"{}\", (cfg.on_tick)(3))\n",
            "DZ0503",
        ),
        (
            "fn_pointer_through_or",
            "    let cfg = c::Config{ on_tick: tick, value: 3 }\n    let f = cfg.on_tick or return\n    \
             println!(\"{} {}\", f(3), c::run_config(cfg))\n}\n\nfn tick(n: i32) -> i32 {\n    \
             return n + 1\n",
            "",
        ),
        // A result tied to nothing but a raw pointer it was given has no tie: a handle may
        // be freed under it, so `or` and a reference result need `unsafe` (T-0378).
        (
            "untied_pointer_result",
            "    let p = c::make_person(\"a\")\n    let s = c::first_score(p) or return\n    \
             println!(\"{}\", s)\n",
            "DZ0418",
        ),
        (
            "untied_text_result",
            "    let p = c::make_person(\"a\")\n    let n = c::person_name(p) or return\n    \
             println!(\"{}\", c::name_len(n))\n",
            "DZ0418",
        ),
        (
            "untied_reference_result",
            "    let p = c::make_person(\"a\")\n    let r = c::score_ref(p)\n    println!(\"{}\", r)\n",
            "DZ0418",
        ),
        (
            "untied_results_in_unsafe",
            "    let p = c::make_person(\"a\")\n    let s = unsafe { c::first_score(p) or return }\n    \
             let r = unsafe { c::score_ref(p) }\n    println!(\"{} {}\", s, r)\n",
            "",
        ),
        // `nonnull` and `_Nonnull` refuse `null`; a pointer with neither takes it.
        ("null_to_nonnull_attribute", "    println!(\"{}\", c::nn_len(null))\n", "DZ0712"),
        ("null_to_nonnull_type", "    println!(\"{}\", c::nn_len2(null))\n", "DZ0712"),
        ("null_to_nullable", "    println!(\"{}\", c::name_len(null))\n", ""),
        // The recipe's `frees`: the handle is gone after the call.
        (
            "freed_handle_used",
            "    let p = c::make_person(\"a\")\n    c::free_person(p)\n    c::free_person(p)\n",
            "DZ0401",
        ),
        (
            "freed_handle_replaced",
            "    let mut p = c::make_person(\"a\")\n    c::free_person(p)\n    \
             p = c::make_person(\"b\")\n    c::free_person(p)\n",
            "",
        ),
        // The recipe's `spans`: a pointer and its length are one slice.
        (
            "span_given_a_slice",
            "    let mut xs = [0, 0, 0]\n    c::fill_n(&mut xs, 1)\n    println!(\"{}\", xs[2])\n",
            "",
        ),
        ("span_takes_no_length", "    let mut xs = [0, 0, 0]\n    c::fill_n(&mut xs, 3, 1)\n", "DZ0504"),
        // A callback may run on any thread, so a `#[main_thread]` function is none, unless
        // the recipe's `same_thread` names the function taking it or the field holding it
        // (T-0366, D-0151). `on_main` calls C, which needs the main thread.
        (
            "main_thread_callback_refused",
            "    println!(\"{}\", c::run_cb(on_main, 1))\n}\n\n#[main_thread]\n\
             fn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "DZ0594",
        ),
        (
            "main_thread_callback_in_a_field_refused",
            "    println!(\"{}\", c::run_hooks(c::Hooks{ anywhere: on_main }))\n}\n\n\
             #[main_thread]\nfn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "DZ0594",
        ),
        (
            "main_thread_callback_named_same_thread",
            "    println!(\"{} {}\", c::run_cb_here(on_main, 1), c::run_hooks(c::Hooks{ on_main: on_main }))\n\
             }\n\n#[main_thread]\nfn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "",
        ),
        (
            "plain_callback_anywhere",
            "    println!(\"{}\", c::run_cb(plain, 1))\n}\n\nfn plain(x: i32) -> i32 {\n    return x + 1\n",
            "",
        ),
    ];
    for (name, body, code) in cases {
        let dir = scratch(
            &format!("dz_c_hazard_{name}"),
            "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nc = { cpp = \"api\" }\n\n\
             [cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n\
             frees = [\"free_person\"]\nspans = [\"fill_n(out, n)\"]\n\
             same_thread = [\"run_cb_here\", \"Hooks.on_main\"]\n",
            &format!("fn main() {{\n{body}}}\n"),
        );
        std::fs::write(dir.join("api.h"), HEADER).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        if code.is_empty() {
            assert_eq!(stderr.matches("error[").count(), 0, "{name}: expected no error:\n{stderr}");
            continue;
        }
        assert_eq!(stderr.matches("error[").count(), 1, "{name}: expected one error:\n{stderr}");
        assert!(stderr.contains(&format!("error[{code}]")), "{name}: expected {code}:\n{stderr}");
    }
}

/// A recipe's `frees` and `spans` name what the header declares (spec §15.1, T-0378): a
/// function it does not, a parameter the function lacks, and a pair that is not a pointer
/// and a length are each one error.
#[test]
fn a_recipe_frees_and_spans_what_the_header_declares() {
    let dir = scratch(
        "dz_import_frees_spans",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nfrees = [\"free_nobody\", \"fill_n\"]\nspans = [\"fill_n(v, n)\", \"fill_n(out, count)\", \"fill_n(out, n)\"]\n",
        "fn main() {\n    let mut xs = [1, 2]\n    api::fill_n(&mut xs, 0)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\n#include <stddef.h>\nvoid fill_n(int* out, size_t n, int v);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 3, "expected three errors:\n{stderr}");
    assert_eq!(stderr.matches("error[DZ0004]").count(), 3, "{stderr}");
}

/// A C header's enum is the header's own type in the C output, not the integer holding it:
/// MSVC holds every C enum in an `int` and takes a pointer to one as a type of its own, so
/// SDL's `SDL_GetRenderDrawBlendMode(r, &mode)` failed `/WX` when `mode` was a `uint32_t`
/// (T-0745). Both spellings: a tagged enum, and one a typedef names.
#[test]
fn a_c_headers_enum_is_the_headers_own_type() {
    let dir = scratch(
        "dz_import_enum_type",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n",
        "fn main() {\n    let mut m = api::Mode::MODE_A\n    api::get_mode(&mut m)\n    let mut s = api::Side::SIDE_L\n    api::get_side(&mut s)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef enum Mode { MODE_A, MODE_B } Mode;\ntypedef enum { SIDE_L, SIDE_R } Side;\nvoid get_mode(Mode* out);\nvoid get_side(Side* out);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    let c = std::fs::read_to_string(dir.join("build/c/a.c")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(c.contains("typedef enum Mode c__api_Mode;"), "{c}");
    assert!(c.contains("typedef Side c__api_Side;"), "{c}");
}

/// A C++ class two imports read is one type, described by one of them, and what each recipe
/// says of its members holds (spec §15.1, §15.2, T-0747): `vec`'s recipe says `V`'s
/// constructor runs on any thread, and `user`'s header, which includes `vec.hpp`, says
/// nothing of it. Before T-0747 the type was described by whichever import came first,
/// here `user`, and calling the constructor off the main thread was DZ0592, as ImGui's
/// `ImVec2` was in a backend binding over the imgui binding.
#[test]
fn a_class_two_imports_read_keeps_each_recipe_s_word_on_it() {
    let dir = scratch(
        "dz_import_shared_class",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nuser = { cpp = \"user\" }\nvec = { cpp = \"vec\" }\n\n[cpp.libs.user]\ninclude_dirs = [\".\"]\nimport = [\"user.hpp\"]\nkeeps = []\n\n[cpp.libs.vec]\ninclude_dirs = [\".\"]\nimport = [\"vec.hpp\"]\nkeeps = []\nthread_safe = [\"V::V\"]\n",
        "fn sum() -> f32 {\n    let v = vec::V(1, 2)\n    return v.x + v.y\n}\n\nfn main() {\n    let _ = sum()\n}\n",
    );
    std::fs::write(
        dir.join("vec.hpp"),
        "#pragma once\nstruct V {\n    float x, y;\n    V(float x_, float y_) : x(x_), y(y_) {}\n};\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("user.hpp"),
        "#pragma once\n#include \"vec.hpp\"\nfloat length(V v);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("error["), "{stderr}");
}

/// A library is built with the `[cpp]` of every module its module depends on (spec §15.1,
/// T-0749): `cfg`'s define says what `cfg.h` means, and `user`'s source, which includes it,
/// is built with it, as the program's C is. Before T-0749 only `user`'s own module's `[cpp]`
/// reached it, and ImGui's backends, built in modules of their own, laid out ImGui's structs
/// otherwise than ImGui did.
#[test]
fn a_library_is_built_with_the_cpp_of_what_its_module_depends_on() {
    let dir = scratch(
        "dz_lib_dep_cpp",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\ncfg = { path = \"cfg\" }\nuser = { cpp = \"user\" }\n\n[cpp.libs.user]\ninclude_dirs = [\".\"]\nsources = [\"user.c\"]\nimport = [\"user.h\"]\nkeeps = []\n",
        "fn main() {\n    println!(\"{} {}\", user::user_size(), cfg::size())\n}\n",
    );
    std::fs::create_dir_all(dir.join("cfg/src")).unwrap();
    std::fs::create_dir_all(dir.join("cfg/c")).unwrap();
    std::fs::write(
        dir.join("cfg/dazzle.toml"),
        "[module]\nname = \"cfg\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nnative = { cpp = \"cfg\" }\n\n[cpp]\ninclude_dirs = [\"c\"]\ndefines = [\"CFG_SIZE=7\"]\n\n[cpp.libs.cfg]\ninclude_dirs = [\"c\"]\nimport = [\"cfg.h\"]\nkeeps = []\nthread_safe = true\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cfg/c/cfg.h"),
        // No apostrophe in the `#error`: GCC lexes the skipped line too, and a lone `'` is
        // a warning there, an error under CI's `-Werror`.
        "#pragma once\n#ifndef CFG_SIZE\n#error CFG_SIZE is said by the cfg module\n#endif\nstatic inline int cfg_size(void) { return CFG_SIZE; }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("cfg/src/cfg.dz"),
        "pub fn size() -> i32 {\n    return native::cfg_size()\n}\n",
    )
    .unwrap();
    std::fs::write(dir.join("user.h"), "#pragma once\nint user_size(void);\n").unwrap();
    std::fs::write(
        dir.join("user.c"),
        "#include \"cfg.h\"\n#include \"user.h\"\nint user_size(void) { return cfg_size() * 2; }\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&stdout), "14 7");
}

/// A literal of a C header's struct gives an array member its value, whether a literal
/// array or any other, and the C compiles (spec §15.2, T-0744): the member is the C array
/// itself, so it is copied in after the rest, never initialised with Dazzle's own array
/// struct. Before T-0744 `dz check` passed SDL 2's `SDL_RendererInfo{ texture_formats: [0,
/// …] }` and gcc refused its C, "incompatible types when initializing type 'unsigned int'".
#[test]
fn a_c_struct_literal_gives_its_array_member_a_value() {
    let dir = scratch(
        "dz_c_array_member_literal",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nnative = { cpp = \"info\" }\n\n[cpp.libs.info]\ninclude_dirs = [\".\"]\nimport = [\"info.h\"]\nkeeps = []\n",
        "fn make(f: [4]u32, n: i32) -> native::Info {\n    return native::Info{ name: null, formats: f, count: n }\n}\n\nfn main() {\n    let a = native::Info{ name: null, formats: [1, 2, 3, 4], count: 0 }\n    let b = make([10, 20, 30, 40], 3)\n    let c = native::Info{ count: 5 }\n    println!(\"{} {} {} {}\", native::info_sum(a), native::info_sum(b), b.formats[2], native::info_sum(c))\n}\n",
    );
    std::fs::write(
        dir.join("info.h"),
        "#pragma once\ntypedef struct Info { const char *name; unsigned formats[4]; int count; } Info;\nstatic inline unsigned info_sum(Info i) {\n    unsigned s = (unsigned)i.count;\n    for (int k = 0; k < 4; k++) s += i.formats[k];\n    return s;\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&stdout), "10 103 30 5");
}

/// A recipe's `same_thread` names a function the header declares or a field holding a
/// callback (spec §15.1, D-0151): a misspelt one is an error, each.
#[test]
fn a_recipe_same_thread_names_what_the_header_declares() {
    let dir = scratch(
        "dz_import_same_thread",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nsame_thread = [\"run_cb\", \"run_cbs\", \"Hooks.on_main\", \"Hooks.count\", \"Hook.on_main\"]\n",
        "fn main() {\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\nint run_cb(int (*cb)(int), int x);\n\
         typedef struct Hooks { int (*on_main)(int); int count; } Hooks;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[DZ0004]").count(), 3, "expected three errors:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 3, "{stderr}");
}

/// A recipe's `static_text` names a function the header declares that returns C's text (spec
/// §15.1, T-0421): a misspelt one, and one returning a number, are an error each.
#[test]
fn a_recipe_static_text_names_a_function_returning_text() {
    let dir = scratch(
        "dz_import_static_text",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nstatic_text = [\"api_name\", \"api_bytes\", \"api_nam\", \"api_count\"]\n",
        "fn main() {\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\nconst char *api_name(void);\nconst unsigned char *api_bytes(void);\nint api_count(void);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[DZ0004]").count(), 2, "expected two errors:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 2, "{stderr}");
}

#[test]
fn a_c_bit_field_has_no_address() {
    // spec §15.2 — a bit-field is a few bits inside another member, and C++ has no pointer
    // or reference to one. The ordinary field beside it is unaffected.
    let dir = scratch(
        "dz_import_bitfield",
        "[module]\nname = \"b\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn main() {\n    let mut bits: api::Bits\n    let on = &mut bits.on\n    \
         let count = &mut bits.count\n    println!(\"{}\", bits.count)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef struct Bits { unsigned int on : 1; int count; } Bits;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0706").count(), 1, "expected one bit-field error:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_c_array_member_is_indexed_not_copied() {
    // spec §15.2 — a raw array cannot be copied or assigned in C++, so taking one as a
    // value is refused here rather than emitted as code that will not compile.
    let dir = scratch(
        "dz_import_carray",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn main() {\n    let box: api::Box\n    let first = box.items[0]\n    \
         let n = box.items.len\n    let copied = box.items\n    \
         println!(\"{} {} {}\", first, n, copied[0])\n}\n",
    );
    std::fs::write(dir.join("api.h"), "#pragma once\ntypedef struct Box { int items[4]; } Box;\n")
        .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    // Indexing and `.len` are fine; only the copy is refused.
    assert_eq!(stderr.matches("DZ0707").count(), 1, "expected one array-copy error:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0230: a `List` of an imported C++ class with no default constructor is a list like any
/// other (`tests/run/cppinterop` builds one), but `resize`, which builds elements at their
/// default, is refused where it is called (DZ0590), once.
#[test]
fn resize_of_a_class_with_no_default_is_refused() {
    let dir = scratch(
        "dz_import_no_default",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\nkeeps = []\n",
        "fn main() {\n    let mut xs = List<api::Pinned>()\n    xs.push(api::Pinned(1))\n    \
         xs.resize(3)\n    println!(\"{}\", xs.len())\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\nclass Pinned {\npublic:\n    explicit Pinned(int v) : value(v) {}\n    \
         int get() const { return value; }\nprivate:\n    int value;\n};\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0590").count(), 1, "expected one DZ0590:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "and nothing else:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0021: an imported integer constant is untyped as a literal is, and checked as one: it
/// converts to a type its value fits (`SMALL` to `u8`, `SOME_BIG` to `i64`), and is
/// `DZ0502` where it does not (`SOME_BIG` to `u8`), once, at the use.
#[test]
fn an_imported_constant_is_range_checked_as_a_literal() {
    let dir = scratch(
        "dz_import_const_range",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn main() {\n    let b: u8 = api::SOME_BIG\n    let s: u8 = api::SMALL\n    \
         let w: i64 = api::SOME_BIG\n    println!(\"{} {} {}\", b, s, w)\n}\n",
    );
    std::fs::write(dir.join("api.h"), "#pragma once\n#define SOME_BIG 300\n#define SMALL 7\n")
        .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0502").count(), 1, "expected one DZ0502:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "and nothing else:\n{stderr}");
    assert!(stderr.contains(":2:"), "at the narrowing use, line 2:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An imported integer constant is refused wherever a literal of its value would be (spec
/// §15.2, D-0038, T-0949): with nothing to type it, past an `i32`; as an operand, a label, an
/// element and an arm of a type that does not hold it; and twice in one `switch`.
/// `tests/run/foreign_numbers` has the uses that hold.
#[test]
fn an_imported_constant_that_does_not_fit_is_refused_as_a_literal() {
    let source = "fn take(n: u32) {}\n\
        fn main() {\n\
        \x20   let a = c::MASK\n\
        \x20   println!(\"{}\", c::BIG)\n\
        \x20   take(c::BIG)\n\
        \x20   let i: i8 = -c::OVER\n\
        \x20   let s: i32 = 5\n\
        \x20   let t = s & c::MASK\n\
        \x20   let u = c::MASK > s\n\
        \x20   let k: u8 = 1\n\
        \x20   let p = if s > 3 { k } else { c::OVER2 }\n\
        \x20   let q: u8? = c::OVER2\n\
        \x20   switch s {\n\
        \x20       case c::ONE { }\n\
        \x20       case 1 { }\n\
        \x20       default { }\n\
        \x20   }\n\
        \x20   let z = s / c::NIL\n\
        }\n";
    let dir = scratch(
        "dz_import_const_refused",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        source,
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\n#define MASK 0xFFFFFFFF\n#define BIG 5000000000\n#define OVER 129\n\
         #define OVER2 300\n#define NIL 0\nenum E { ONE = 1 };\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    for (code, line) in [
        ("DZ0502", 3),
        ("DZ0502", 4),
        ("DZ0502", 5),
        ("DZ0502", 6),
        ("DZ0502", 8),
        ("DZ0502", 9),
        ("DZ0502", 11),
        ("DZ0502", 12),
        ("DZ0548", 15),
        ("DZ0580", 18),
    ] {
        let at = format!("main.dz:{line}:");
        let found = stderr.split("error[").any(|d| d.starts_with(code) && d.contains(&at));
        assert!(found, "no {code} on line {line}:\n{stderr}");
    }
    assert_eq!(stderr.matches("error[").count(), 10, "and nothing else:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

// --- code quality ---------------------------------------------------------

/// Write a throwaway project and return its directory.
/// `type_info` decides what the table holds (spec §13.2): with `"none"` a reflection call
/// is an error; with `"all"` every declared type is described, a generic instance and an
/// imported header's type among what that reaches, and the table still compiles
/// warning-clean on both compilers (invariant 7).
#[test]
fn type_info_none_refuses_reflection_and_all_describes_everything() {
    let source = "struct Probe {\n    pub a: i32 = 0\n    pub bytes: List<u8>\n}\n\n\
                  struct Holder<T> {\n    pub item: T\n}\n\n\
                  union Shape {\n    Circle { radius: f32 }\n    Dot {}\n}\n\n\
                  fn main() {\n    println!(\"{}\", typeof<Probe>().name())\n    \
                  let h = Holder<List<u8>>{ item: List<u8>() }\n    println!(\"{}\", h.item.len())\n    \
                  let s = Shape::Dot{}\n    let _ = s\n}\n";
    let none = scratch(
        "dz_type_info_none",
        "[module]\nname = \"n\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\ntype_info = \"none\"\n",
        source,
    );
    let out = Command::new(dz()).args(["check", none.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("DZ0555"), "{stderr}");
    let _ = std::fs::remove_dir_all(&none);

    let all = scratch(
        "dz_type_info_all",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\ntype_info = \"all\"\n",
        source,
    );
    let out = Command::new(dz()).args(["c", all.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // The table is in the glue the program's files share.
    let table = all.join("build/c/dz_glue.c");
    let text = std::fs::read_to_string(&table).expect("the table is written");
    // Every declared type is in it, `Shape` included though nothing names it.
    for name in ["\"Probe\"", "\"Shape\"", "\"List<u8>\"", "\"TypeRow\""] {
        assert!(text.contains(name), "`{name}` missing from the table");
    }
    for cc in ["clang", "gcc"] {
        let Ok(out) = Command::new(cc)
            .args(["-std=c11", "-Wall", "-Wextra", "-fsyntax-only"])
            .arg(&table)
            .output()
        else {
            continue;
        };
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success() && stderr.trim().is_empty(), "{cc}: {stderr}");
    }
    let _ = std::fs::remove_dir_all(&all);
}

/// A program's own `List<T>` is not the generic `std`'s instances are of (spec §13.1, T-0299),
/// and a `Type` nothing gave a type to links, with no table to read, and panics when asked.
#[test]
fn a_type_knows_its_generic_and_a_default_one_names_none() {
    let manifest = "[module]\nname = \"g\"\nsources = [\"src/**/*.dz\"]\n\n\
                    [dependencies]\nstd = { open = true }\n";
    let own = scratch(
        "dz_type_own_list",
        manifest,
        "struct List<T> {\n    pub top: T\n}\n\nfn main() {\n    \
         let mine = typeof<List<i32>>()\n    \
         println!(\"{} {}\", mine.generic_type() == typeof<std::List>(), \
         mine.generic_type() == typeof<List>())\n}\n",
    );
    let unset = scratch(
        "dz_type_unset",
        manifest,
        "fn main() {\n    let t: Type\n    println!(\"{}\", t.name())\n}\n",
    );
    if !["clang++", "g++"]
        .iter()
        .any(|c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()))
    {
        return;
    }
    let out = Command::new(dz()).args(["run", own.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "false true");
    let out = Command::new(dz()).args(["run", unset.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("names no type"), "{stderr}");
    let _ = std::fs::remove_dir_all(&own);
    let _ = std::fs::remove_dir_all(&unset);
}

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

fn main() {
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

#[test]
fn the_access_helpers_cost_nothing_in_the_generated_code() {
    // Every `xs[i]` goes through `dz_index`, and every `xs[lo..hi]` through
    // `dz_check_range`. They are always-inline so that they do not survive into the object
    // code, at -O0 too, because a game has to stay playable in a debug build. This test
    // fails if that guarantee is ever lost. Inlined at every call, a `static` function is
    // not emitted at all, so the assembly must not name either; only the cold
    // `dz_panic_bounds` stays a call. Whatever the instruction is called (`call`, `bl`),
    // a name in the assembly is a call or a definition, and both mean it was not inlined.
    let Some(cc) = ["clang", "gcc"]
        .iter()
        .find(|c| matches!(Command::new(c).arg("--version").output(), Ok(o) if o.status.success()))
    else {
        return;
    };

    let dir = scratch(
        "dz_zero_overhead",
        "[module]\nname = \"perf\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "fn sum(xs: &[]i32) -> i32 {\n    let mut total = 0\n    for i in 0..xs.len {\n        \
         total += xs[i]\n    }\n    return total\n}\n\nfn main() {\n    println!(\"{}\", 0)\n}\n",
    );
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let c = std::fs::read_to_string(dir.join("build/c/perf.c")).unwrap();
    // Without a call to inline, the test would hold nothing.
    assert!(c.contains("dz_index("), "the index is no longer checked through `dz_index`:\n{c}");

    for opt in ["-O0", "-O2"] {
        let asm = dir.join(format!("perf{opt}.s"));
        let out = Command::new(cc)
            .args(["-std=c11", "-fno-strict-aliasing", opt, "-S"])
            .arg(dir.join("build/c/perf.c"))
            .arg("-o")
            .arg(&asm)
            .output()
            .expect("failed to run the C compiler");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

        let text = std::fs::read_to_string(&asm).unwrap();
        let leaked: Vec<&str> = text
            .lines()
            .filter(|l| l.contains("dz_index") || l.contains("dz_check_range"))
            .collect();
        assert!(
            leaked.is_empty(),
            "access helpers were not inlined at {opt} under {cc}:\n{}",
            leaked.join("\n")
        );
    }
    let _ = std::fs::remove_dir_all(&dir);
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

fn main() {{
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

// --- the web (spec §12.10, T-0502) ------------------------------------------------

/// What runs on the host alone, each with why. Listed, not skipped silently: a program that
/// starts working on the web, or that is gone, fails the test until it is taken off.
const HOST_ONLY: &[(&str, &str)] = &[
    ("region_stack", "it tests the region stack, which the web has not yet (T-0479)"),
    // A web build has threads when its Dazzle code can start one (T-0503); one started by
    // the program's own C library is not seen, and that library's `pthread_create` fails.
    ("atomics", "its C library starts the threads, which a web build does not see (T-0503)"),
    ("mutex", "its C library starts the threads, which a web build does not see (T-0503)"),
    // `exit_on_a_thread_yielding` is the one that runs there.
    (
        "exit_on_a_thread",
        "`main` never yields, so the page never hears that a thread called `exit`",
    ),
    ("thread_statics", "its C library starts the threads, which a web build does not see (T-0503)"),
];

/// Every program in `tests/run/` built for the web and run by Node, against `expected.web.txt`
/// where its output is the target's (a `usize`'s size, its last value), else the
/// `expected.txt` the host is held to (T-0502). Ignored without Emscripten; CI's `web` job
/// runs it with `--ignored`. A web build is slow, `emcc` linking each, so `DZ_WEB_JOBS`
/// builds that many at once, four by default.
#[test]
#[ignore]
fn every_program_runs_on_the_web() {
    let found = projects();
    for (name, _) in HOST_ONLY {
        assert!(found.iter().any(|(n, _)| n == name), "HOST_ONLY names {name}, which is gone");
    }
    let runs: Vec<(String, PathBuf)> =
        found.into_iter().filter(|(n, _)| !HOST_ONLY.iter().any(|(h, _)| h == n)).collect();
    let jobs = std::env::var("DZ_WEB_JOBS").ok().and_then(|j| j.parse().ok()).unwrap_or(4);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, dir)) = runs.get(i) else { break };
                if let Err(e) = web_run(name, dir) {
                    failures.lock().unwrap().push(e);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "{} of {} failed on the web:\n\n{}",
        failures.len(),
        runs.len(),
        failures.join("\n\n")
    );
    for (name, why) in HOST_ONLY {
        eprintln!("not run on the web: {name}, {why}");
    }
}

/// One program built for the web and run by Node: `Err` says how it differed.
fn web_run(name: &str, dir: &Path) -> Result<(), String> {
    let expected_file =
        if dir.join("expected.web.txt").exists() { "expected.web.txt" } else { "expected.txt" };
    let expected = normalise(&std::fs::read_to_string(dir.join(expected_file)).unwrap());
    let copy = copy_fixture(name, &format!("dz_web_{name}"));
    let build = Command::new(dz())
        .args(["build", "--target", "web", copy.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    if !build.status.success() {
        return Err(format!("{name}: the web build failed\n{said}"));
    }
    // Generated C is warning-clean on `emcc` as on every compiler (invariant 7).
    if said.contains(": warning:") {
        return Err(format!("{name}: emcc warned\n{said}"));
    }
    let page = said
        .lines()
        .find_map(|l| l.strip_prefix("built ").filter(|p| p.ends_with(".html")))
        .ok_or_else(|| format!("{name}: the build named no page\n{said}"))?;
    // The program is the one `.js` beside its page, named as `dz` was given it, absolute
    // here; Node runs in the program's folder, where it reads and writes its files.
    let folder = std::env::current_dir().unwrap().join(Path::new(page.trim()).parent().unwrap());
    let script = std::fs::read_dir(&folder)
        .ok()
        .and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "js"))
        })
        .ok_or_else(|| {
            format!(
                "{name}: no program beside the page
{said}"
            )
        })?;
    let mut node = Command::new("node");
    node.arg(&script).current_dir(&copy);
    let out = output_within(&mut node, std::time::Duration::from_secs(120))
        .ok_or_else(|| format!("{name}: still running on the web after two minutes"))?;
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    let result = match expected.strip_prefix("panic!\n") {
        Some(body) => {
            let missing: Vec<&str> = body
                .lines()
                .filter(|l| !stderr.contains(l.trim()) && !stdout.contains(l.trim()))
                .collect();
            if out.status.success() {
                Err(format!("{name}: expected a panic on the web\n{stderr}"))
            } else if !missing.is_empty() {
                Err(format!(
                    "{name}: on the web, no {missing:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ))
            } else {
                Ok(())
            }
        }
        None if !out.status.success() => {
            Err(format!("{name}: failed on the web\n{stdout}\n{stderr}"))
        }
        None if stdout != expected => Err(format!(
            "{name}: stdout differs on the web from {expected_file}\n{}",
            first_difference(&expected, &stdout)
        )),
        None => Ok(()),
    };
    let _ = std::fs::remove_dir_all(&copy);
    result
}

/// What `command` printed, or `None` once `limit` is over, with it stopped: one program that never
/// ends held the whole job for six hours, and nothing said which it was (T-0930).
fn output_within(
    command: &mut Command,
    limit: std::time::Duration,
) -> Option<std::process::Output> {
    use std::io::Read;
    fn drain(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = from.read_to_end(&mut all);
            all
        })
    }
    let piped = std::process::Stdio::piped;
    let mut child =
        command.stdout(piped()).stderr(piped()).spawn().expect("failed to run a program");
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let end = std::time::Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if std::time::Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let (stdout, stderr) = (out.join().unwrap(), err.join().unwrap());
    status.map(|status| std::process::Output { status, stdout, stderr })
}

/// The first line where `got` is not `want`, both shown.
fn first_difference(want: &str, got: &str) -> String {
    let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let at = (0..w.len().max(g.len())).find(|&i| w.get(i) != g.get(i)).unwrap_or(0);
    format!(
        "line {}:\n  want {:?}\n  got  {:?}",
        at + 1,
        w.get(at).unwrap_or(&""),
        g.get(at).unwrap_or(&"")
    )
}

/// A small project in a scratch folder: its manifest's `[build.target.web]` table, and a
/// program that prints and returns.
fn web_project(name: &str, web_table: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n\n[build.target.web]\n{web_table}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), "fn main() {\n    let mut xs = List<i32>()\n    for i in 0..100 {\n        xs.push(i)\n    }\n    println!(\"{}\", xs.len())\n}\n").unwrap();
    dir
}

/// `asyncify` is true or false, and a mistake in it is said on any target (spec §3.1, T-0500).
#[test]
fn asyncify_is_true_or_false() {
    let dir = web_project("dz_asyncify_typed", "asyncify = \"no\"");
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success()
            && said.contains("DZ0004")
            && said.contains("build.target.web.asyncify"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A web build without Asyncify runs a program that never blocks the same, and is smaller: what
/// a game that hands the browser its own frame gets back for it (T-0500).
#[test]
#[ignore]
fn a_web_build_without_asyncify_is_smaller() {
    let size = |name: &str, table: &str| {
        let dir = web_project(name, table);
        let out = Command::new(dz())
            .args(["build", "--target", "web", dir.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let web = dir.join("build/web");
        let run = Command::new("node").arg(web.join(format!("{name}.js"))).output().unwrap();
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "100", "{name}");
        let bytes = std::fs::metadata(web.join(format!("{name}.wasm"))).unwrap().len();
        let _ = std::fs::remove_dir_all(&dir);
        bytes
    };
    let (with, without) = (size("dz_asyncify_on", ""), size("dz_asyncify_off", "asyncify = false"));
    eprintln!("wasm with Asyncify {with} bytes, without {without}");
    assert!(without < with, "without Asyncify {without} bytes, with it {with}");
}

/// A web debug build's page keeps its functions' names, which a panic's stack shows, and no
/// DWARF: Asyncify rewrites the DWARF with every function, which was two thirds of an edit's
/// rebuild of a 3D game (T-0710).
#[test]
#[ignore]
fn a_web_debug_build_keeps_names_and_no_dwarf() {
    let dir = web_project("dz_web_debug_names", "");
    let out = Command::new(dz())
        .args(["build", "--target", "web", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let wasm = std::fs::read(dir.join("build/web/dz_web_debug_names.wasm")).unwrap();
    let has = |s: &[u8]| wasm.windows(s.len()).any(|w| w == s);
    assert!(has(b"\x04name"), "the page has no name section");
    assert!(has(b"main"), "main is not named");
    assert!(!has(b".debug_info"), "the page carries DWARF");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `[build] files` names files inside the project that exist: the program reads them at the
/// same paths, beside it or in its page, which a path out of the project could not have
/// (spec §3.1, T-0505, T-0716).
#[test]
fn files_names_what_the_project_has() {
    let dir = files_project("dz_files_refused", "[\"missing\", \"../elsewhere\", \"src\"]", "");
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert_eq!(said.matches("cannot carry").count(), 2, "{said}");
    assert!(
        said.contains("`missing`") && said.contains("`../elsewhere`") && !said.contains("`src`"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project of `name` whose `[build] files` is `files`, with `assets/text/hi.txt` and
/// `note.txt`, and a `main` of `body`.
fn files_project(name: &str, files: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("assets/text")).unwrap();
    std::fs::write(dir.join("assets/text/hi.txt"), "hi\n").unwrap();
    std::fs::write(dir.join("note.txt"), "a note\n").unwrap();
    let table =
        if files.is_empty() { String::new() } else { format!("\n[build]\nfiles = {files}\n") };
    std::fs::write(
        dir.join("dazzle.toml"),
        format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n{table}"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), format!("fn main() {{\n{body}}}\n")).unwrap();
    dir
}

/// What a program reads with each of its files: the file's first line, or `missing`.
const READS_ITS_FILES: &str = "    for p in [\"assets/text/hi.txt\", \"note.txt\"] {
        let text = File::read_text(&Path(p)) or String(\"missing\")
        println!(\"{}\", text.trim())
    }
";

/// A desktop build copies `[build] files` beside the program, which starts in its own folder,
/// so it finds them wherever it is started from. Built again, only what changed is copied,
/// what the project no longer names is taken away, and what the program wrote there stays
/// (spec §3.1, §16.5; T-0716).
#[test]
fn a_program_finds_its_files_wherever_it_is_started() {
    let dir = files_project("dz_files_carried", "[\"assets\", \"note.txt\"]", READS_ITS_FILES);
    let build = || {
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    };
    let bin = dir.join("build/c/bin");
    let exe = bin.join(if cfg!(windows) { "dz_files_carried.exe" } else { "dz_files_carried" });
    let elsewhere = std::env::temp_dir().join("dz_files_elsewhere");
    let _ = std::fs::create_dir_all(&elsewhere);
    let run = || {
        let out = Command::new(&exe).current_dir(&elsewhere).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    build();
    assert_eq!(run(), "hi\na note");
    assert!(bin.join("assets/text/hi.txt").is_file() && bin.join("note.txt").is_file());
    // A save the program wrote beside itself is its own, never the project's to take away.
    std::fs::write(bin.join("save.txt"), "kept").unwrap();
    // A file changed, and nothing else: the program is up to date, and the file is copied.
    std::fs::write(dir.join("assets/text/hi.txt"), "changed\n").unwrap();
    build();
    assert_eq!(run(), "changed\na note");
    // An entry and a file the project no longer has are taken away, with the folders left empty.
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), manifest.replace(", \"note.txt\"", "")).unwrap();
    std::fs::create_dir_all(dir.join("assets/old")).unwrap();
    std::fs::write(dir.join("assets/old/gone.txt"), "").unwrap();
    build();
    assert!(bin.join("assets/old/gone.txt").is_file());
    std::fs::remove_dir_all(dir.join("assets/old")).unwrap();
    build();
    assert_eq!(run(), "changed\nmissing");
    assert!(!bin.join("note.txt").exists() && !bin.join("assets/old").exists());
    assert_eq!(std::fs::read_to_string(bin.join("save.txt")).unwrap(), "kept");
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&elsewhere);
}

/// A program that names no `files` starts where it is started, as a tool that reads the
/// paths it is given must (spec §3.1, T-0716).
#[test]
fn a_program_without_files_starts_where_it_is_started() {
    let dir = files_project("dz_files_none", "", READS_ITS_FILES);
    let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let exe = dir.join("build/c/bin").join(if cfg!(windows) {
        "dz_files_none.exe"
    } else {
        "dz_files_none"
    });
    let out = Command::new(&exe).current_dir(&dir).output().unwrap();
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "hi\na note");
    assert!(!dir.join("build/c/bin/assets").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A file or folder of `files` named as the program is would be copied over it: the build
/// says so rather than overwrite either (T-0716).
#[test]
fn files_may_not_be_where_the_program_is() {
    let dir = files_project("dz_files_clash", "[\"dz_files_clash\"]", "");
    let clash = if cfg!(windows) { "dz_files_clash.exe" } else { "dz_files_clash" };
    std::fs::create_dir_all(dir.join(clash)).unwrap();
    std::fs::write(dir.join(clash).join("x.txt"), "").unwrap();
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        manifest.replace("\"dz_files_clash\"]", &format!("\"{clash}\"]")),
    )
    .unwrap();
    let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && said.contains("would be copied where the program"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A project of `name` whose manifest ends with `tables`, and a `main` that prints.
fn console_project(name: &str, tables: &str) -> PathBuf {
    let dir = files_project(name, "", "    println!(\"hello\")\n");
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), format!("{manifest}\n{tables}\n")).unwrap();
    dir
}

/// `console` is true or false, and only `[build.target.windows]` has it: no other system
/// opens a console window beside a program's own. Both are said on every system (spec §3.1,
/// T-0538).
#[test]
fn console_belongs_to_windows() {
    let dir = console_project(
        "dz_console_refused",
        "[build]\nconsole = false\n\n[build.target.windows]\nconsole = \"no\"",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{said}");
    assert!(said.contains("belongs in `[build.target.windows]`, not `[build]`"), "{said}");
    assert!(said.contains("`build.target.windows.console` must be true or false"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program of no console is entered through `WinMain` on Windows, which its C has only
/// then, and elsewhere is the same program (spec §3.1, §16.5; T-0538).
#[test]
fn a_program_of_no_console_has_a_winmain() {
    let has_winmain = |name: &str, tables: &str| {
        let dir = console_project(name, tables);
        let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let c = std::fs::read_dir(dir.join("build/c"))
            .unwrap()
            .flatten()
            .filter(|e| e.path().extension().is_some_and(|x| x == "c"))
            .any(|e| std::fs::read_to_string(e.path()).unwrap().contains("int __stdcall WinMain("));
        let _ = std::fs::remove_dir_all(&dir);
        c
    };
    assert!(has_winmain("dz_console_none", "[build.target.windows]\nconsole = false"));
    assert!(!has_winmain("dz_console_kept", ""));
}

/// On Windows, `console = false` links the program for the GUI subsystem, which the PE
/// header's `Subsystem` says: 2, where a console program's is 3. Started with its streams, as
/// `dz run` starts it, it still writes to them (spec §3.1, T-0538). Run with every compiler
/// CI's Windows rows name.
#[test]
#[cfg(windows)]
fn a_program_of_no_console_is_a_gui_program() {
    let subsystem = |name: &str, tables: &str| {
        let dir = console_project(name, tables);
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let exe = dir.join("build/c/bin").join(format!("{name}.exe"));
        let run = Command::new(&exe).output().unwrap();
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "hello");
        let pe = std::fs::read(&exe).unwrap();
        let at = u32::from_le_bytes(pe[0x3C..0x40].try_into().unwrap()) as usize;
        // The signature, the file header's 20 bytes, then the optional header, whose
        // `Subsystem` is 68 bytes in, in PE32 and PE32+ alike.
        let subsystem = u16::from_le_bytes(pe[at + 24 + 68..at + 24 + 70].try_into().unwrap());
        let _ = std::fs::remove_dir_all(&dir);
        subsystem
    };
    assert_eq!(subsystem("dz_gui_none", "[build.target.windows]\nconsole = false"), 2);
    assert_eq!(subsystem("dz_gui_kept", ""), 3);
}

/// A web page reads the files it names at their paths, and what it writes is there on its next run
/// in the same browser (T-0505). Node has no IndexedDB, so `tests/web/indexeddb.js` stands in
/// for one, kept in a file; without it nothing is kept.
#[test]
#[ignore]
fn a_web_build_keeps_what_it_writes() {
    let dir = std::env::temp_dir().join("dz_web_saves");
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&repo_root().join("tests/web/saves"), &dir);
    let out = Command::new(dz())
        .args(["build", "--target", "web", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let web = dir.join("build/web");
    let store = dir.join("indexeddb.json");
    let shim = repo_root().join("tests/web/indexeddb.js");
    let run = |kept: bool| {
        let mut node = Command::new("node");
        if kept {
            node.arg("--require").arg(&shim).env("DZ_TEST_IDB", &store);
        }
        let out = node.arg("saves.js").current_dir(&web).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    let first = "hello from a preloaded file\nruns 1 gone false";
    assert_eq!(run(false), first);
    assert_eq!(run(false), first, "nothing is kept without IndexedDB");
    assert_eq!(run(true), first);
    assert_eq!(run(true), "hello from a preloaded file\nruns 2 gone false");
    let kept = std::fs::read_to_string(&store).unwrap();
    assert!(kept.contains("/saves/runs.txt") && !kept.contains("gone.txt"), "{kept}");
    let _ = std::fs::remove_dir_all(&dir);
}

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

/// A web program that starts threads is built with them, and its page, when not isolated across
/// origins, stops before `main` saying why; one that starts none is built without, and runs on
/// any host (T-0503, the user's call).
#[test]
#[ignore]
fn a_web_build_has_threads_only_when_it_starts_one() {
    let build = |name: &str| {
        let copy = copy_fixture(name, &format!("dz_web_threads_{name}"));
        let out = Command::new(dz())
            .args(["build", "--target", "web", copy.to_str().unwrap()])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{said}");
        let js = std::fs::read_to_string(copy.join(format!("build/web/{name}.js"))).unwrap();
        (copy, said, js)
    };
    let (plain, said, js) = build("hello");
    assert!(
        !said.contains("isolated across origins") && !js.contains("SharedArrayBuffer support"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&plain);
    let (threaded, said, js) = build("threads");
    assert!(
        said.contains("isolated across origins") && js.contains("SharedArrayBuffer support"),
        "{said}"
    );
    // A page that is not isolated: Node standing in for it, with a `window` and no isolation.
    let page = format!(
        "globalThis.window = {{}}; globalThis.crossOriginIsolated = false; require({:?})",
        threaded.join("build/web/threads.js")
    );
    let out = Command::new("node").args(["-e", &page]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("Cross-Origin-Embedder-Policy: require-corp"),
        "{stderr}"
    );
    assert!(out.stdout.is_empty(), "main ran: {}", String::from_utf8_lossy(&out.stdout));
    let _ = std::fs::remove_dir_all(&threaded);
}

/// A header type two imports both define, the inner binding's own and the outer one's by
/// `#include`, is the inner binding's, whose recipe imports the header and whose `native`
/// is public (T-0754): raygui's
/// header includes raylib's, and raylib's binding's `pub fn matrix_to_c(v: Mat4) ->
/// native::Matrix` was refused as exposing raygui's private dependency, since the outer
/// import, first in module order, had been made the type's owner.
#[test]
fn a_header_type_is_the_binding_s_whose_header_it_is() {
    let dir = std::env::temp_dir().join("dz_shared_header_owner");
    let _ = std::fs::remove_dir_all(&dir);
    let file = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    file(
        "inner/dazzle.toml",
        "[module]\nname = \"inner\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nnative = { cpp = \"inner\", pub = true }\n\n[build]\noutput = \"static-lib\"\n\n\
         [cpp.libs.inner]\nroot = \".\"\ninclude_dirs = [\"include\"]\nimport = [\"inner.h\"]\n\
         keeps = []\n",
    );
    file("inner/include/inner.h", "typedef struct { float x; float y; } Thing;\n");
    file(
        "inner/src/lib.dz",
        "pub fn thing(x: f32) -> native::Thing {\n    return native::Thing{ x: x, y: 0.0 }\n}\n",
    );
    file(
        "outer/dazzle.toml",
        "[module]\nname = \"outer\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\ninner = { path = \"../inner\", pub = true }\n\
         native = { cpp = \"outer\" }\n\n[build]\noutput = \"static-lib\"\n\n\
         [cpp.libs.outer]\nroot = \".\"\ninclude_dirs = [\"include\"]\nuses = [\"inner\"]\n\
         import = [\"outer.h\"]\nkeeps = []\n",
    );
    file("outer/include/outer.h", "#include \"inner.h\"\nfloat thing_x(Thing t);\n");
    file(
        "outer/src/lib.dz",
        "#[main_thread]\npub fn x_of(x: f32) -> f32 {\n    return native::thing_x(inner::thing(x))\n}\n",
    );
    let out =
        Command::new(dz()).args(["check", dir.join("outer").to_str().unwrap()]).output().unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    assert!(out.status.success() && !said.contains("DZ0311"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// MinGW's GCC passes a value aligned past 16 bytes off its alignment, so a program with one is
/// built by another compiler where none is named and there is one, optimised builds too, and
/// says so where GCC is asked for (T-0983).
#[test]
fn mingw_gives_way_for_a_value_aligned_past_16() {
    let text = |cc: &str| {
        let out = Command::new(cc).arg("--version").output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).into_owned())
    };
    let mingw = |cc: &str| text(cc).is_some_and(|t| t.contains("Free Software Foundation"));
    let cl = Path::new("C:/Program Files/Microsoft Visual Studio").is_dir();
    if !cfg!(windows) || !mingw("gcc") || !cl {
        eprintln!("skipping: it takes MinGW's GCC and Visual Studio");
        return;
    }
    let dir = copy_fixture("stack_over_aligned", "dz_mingw_over_aligned");
    let main = dir.join("src/main.dz");
    let was = std::fs::read_to_string(&main).unwrap().replace("\r\n", "\n");
    // What was passed is asked, and not a copy. `volatile` in C, since a compiler may answer for
    // an address from the type.
    let header = dir.join("vendor/wide/wide.h");
    let wide = std::fs::read_to_string(&header).unwrap();
    let asked = "return (uintptr_t)w % 64 == 0;";
    assert!(wide.contains(asked));
    let volatile = "const Wide64* volatile p = w; return (uintptr_t)p % 64 == 0;";
    std::fs::write(&header, wide.replace(asked, volatile)).unwrap();
    let now = was.replace("wide::at_64(&mine) && mine.n", "wide::at_64(&w) && w.n");
    assert!(now != was);
    std::fs::write(&main, now).unwrap();
    let run = |args: &[&str]| {
        let out = Command::new(dz())
            .arg("run")
            .arg(&dir)
            .args(args)
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            // CI's `/WX` is for the compiler it names.
            .env_remove("DZ_CFLAGS")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{args:?}: {stderr}");
        (normalise(&String::from_utf8_lossy(&out.stdout)), stderr)
    };
    let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
    for args in [&["--release"][..], &[]] {
        let (stdout, stderr) = run(args);
        assert_eq!(stdout, expected, "{args:?}: {stderr}");
        assert!(!stderr.contains("MinGW"), "{args:?}: {stderr}");
        // An address may be right by chance, so the compiler is asked too.
        let (_, used) = built_by(&dir, Path::new(""));
        assert!(!used.is_empty());
        for by in &used {
            assert!(!mingw(by.rsplit(char::from(9)).next().unwrap()), "{args:?}: {by}");
        }
    }
    let (_, stderr) = run(&["--release", "--cc", "gcc"]);
    assert_eq!(
        stderr.matches("MinGW's GCC aligns one passed by value to 16").count(),
        1,
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §13.6 (T-0029): a trait's default over `Self::fields` is, in the C, the calls an `impl`
/// written by hand makes, with braces round each field's. Nothing is looked up, and no loop is left.
#[test]
fn a_field_loop_costs_what_the_lines_by_hand_do() {
    let source = "\
struct Out {
    pub n: i32

    pub fn key(&mut self, k: &str) {
        n += k.len() as i32
    }
}

trait Save {
    fn save(&self, out: &mut Out) {
        #for f: Save in Self::fields {
            out.key(f.name())
            self[f].save(out)
        }
    }
}

impl Save for i32 {
    fn save(&self, out: &mut Out) {
        out.n += self
    }
}

struct Looped {
    pub hp: i32
    pub speed: i32
}

impl Save for Looped {}

struct Written {
    pub hp: i32
    pub speed: i32
}

impl Save for Written {
    fn save(&self, out: &mut Out) {
        out.key(\"hp\")
        self.hp.save(out)
        out.key(\"speed\")
        self.speed.save(out)
    }
}

fn main() {
    let mut out = Out{}
    Looped{ hp: 1, speed: 2 }.save(&mut out)
    Written{ hp: 1, speed: 2 }.save(&mut out)
    println!(\"{}\", out.n)
}
";
    let manifest = "[module]\nname = \"cost\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let dir = scratch("dz_field_for_cost", manifest, source);
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    // A default an `impl` takes is an instance, in a file of its own.
    let c = ["cost.c", "cost.inst.c"]
        .map(|f| std::fs::read_to_string(dir.join("build/c").join(f)).unwrap())
        .concat();
    let body = |of: &str| -> Vec<String> {
        let name = format!("{of}__cost_Save__save(");
        let mut lines = c.lines().skip_while(|l| !(l.contains(&name) && l.ends_with('{')));
        assert!(lines.next().is_some(), "no `{name}` in:\n{c}");
        lines
            .take_while(|l| *l != "}")
            .map(|l| l.trim().replace(of, "It"))
            // The braces, and where each line came from.
            .filter(|l| !matches!(l.as_str(), "{" | "}" | "") && !l.starts_with("#line"))
            .filter(|l| !l.starts_with("dz_tf.line") && !l.starts_with("dz_trace_frame"))
            .collect()
    };
    let (looped, written) = (body("Looped"), body("Written"));
    assert!(looped.len() > 4, "{looped:?}");
    assert_eq!(looped, written);
}

/// `a * b + c` rounds twice where the processor could do it in one step (spec §5.1, T-1080):
/// `tests/run/same_floats` prints what it prints everywhere. On ARM, which always could, it is
/// that program's own run that says so.
#[test]
fn floats_are_the_same_on_a_processor_that_fuses() {
    #[cfg(target_arch = "x86_64")]
    let fuses = std::arch::is_x86_feature_detected!("fma");
    #[cfg(not(target_arch = "x86_64"))]
    let fuses = false;
    let has =
        |cc: &str| Command::new(cc).arg("--version").output().is_ok_and(|o| o.status.success());
    let ccs: Vec<&str> = ["clang", "gcc"].into_iter().filter(|cc| has(cc)).collect();
    if !fuses || ccs.is_empty() {
        eprintln!("skipping: it takes an x86-64 processor with FMA, and clang or GCC");
        return;
    }
    let dir = copy_fixture("same_floats", "dz_same_floats_fma");
    let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
    for cc in ccs {
        let out = Command::new(dz())
            .arg("run")
            .arg(&dir)
            .args(["--release", "--cc", cc])
            .env_remove("DZ_CC")
            .env("DZ_CFLAGS", "-mfma")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{cc}: {stderr}");
        assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), expected, "{cc}: {stderr}");
    }
}
