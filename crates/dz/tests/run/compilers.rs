//! Which C compiler builds a program: the bundled TCC, the one chosen, and what each needs.

use super::*;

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
        // TCC makes debug builds: a release one takes a compiler that optimizes.
        let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
        if manifest.contains("optimize = \"release\"") {
            return;
        }
        let expected = normalise(&std::fs::read_to_string(dir.join("expected.txt")).unwrap());
        let copy = copy_fixture(name, &format!("dz_bundled_tcc_{name}"));
        // Both, so `dz` pairs the compilers itself: where TCC cannot build a library, the
        // system's C compiler and its own C++ driver build it. CI's Windows row names
        // `clang++`, which targets MSVC's runtime, and a MinGW `cc` beside it does not link.
        let out = Command::new(dz())
            .args(["run", copy.to_str().unwrap(), "--backend", "c"])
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

/// A library that is there already, built by the system's compiler, takes `{ bool, double }` in one
/// register of each kind, and TCC on x86-64 Linux would hand it two of one (T-1612). So the system's
/// compiler builds that program, and a pointer to one leaves it to TCC.
#[test]
#[cfg(all(target_os = "linux", target_arch = "x86_64"))]
fn the_bundled_tcc_leaves_what_it_would_pass_wrongly_to_the_system() {
    let (Some(tcc), Some(cc)) = (bundled_tcc(), c_compiler()) else {
        eprintln!("skipping: no TCC beside dz, or no compiler for the library");
        return;
    };
    let dir = std::env::temp_dir().join(format!("dz_tcc_passing_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let types = "#include <stdbool.h>\ntypedef struct { bool has; double value; } Found;\n";
    let by_value = format!("{types}Found twice(Found f);\n");
    let by_pointer = format!("{types}void twice(const Found *f, Found *to);\n");
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"passing\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\nfound = { cpp = \"found\" }\n\n\
         [cpp.libs.found]\nroot = \".\"\ninclude_dirs = [\".\"]\nlib_dirs = [\".\"]\n\
         link_libs = [\"found\"]\nimport = [\"found.h\"]\nkeeps = []\n",
    )
    .unwrap();
    let run = |header: &str, body: &str, main: &str| {
        std::fs::write(dir.join("found.h"), header).unwrap();
        std::fs::write(dir.join("found.c"), format!("#include \"found.h\"\n{body}")).unwrap();
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        let mut make = Command::new(&cc);
        make.current_dir(&dir).args(["-c", "found.c", "-o", "found.o"]);
        assert!(make.status().unwrap().success());
        let mut pack = Command::new("ar");
        assert!(pack
            .current_dir(&dir)
            .args(["rcs", "libfound.a", "found.o"])
            .status()
            .unwrap()
            .success());
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), "--backend", "c"])
            .env_remove("DZ_CC")
            .env_remove("DZ_CXX")
            .output()
            .expect("failed to run dz");
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(String::from_utf8_lossy(&out.stdout), "true 5\n", "{stderr}");
        (built_by(&dir, &tcc).0, stderr)
    };
    let (by_tcc, said) = run(
        &by_value,
        "Found twice(Found f) { f.value *= 2; return f; }\n",
        "on start() {\n    let f = found::twice(found::Found{ has: true, value: 2.5 })\n    \
         println!(\"{} {}\", f.has, f.value)\n}\n",
    );
    assert!(!by_tcc && said.contains("`twice` passes a `Found` by the system's rules"), "{said}");
    let (by_tcc, said) = run(
        &by_pointer,
        "void twice(const Found *f, Found *to) { *to = *f; to->value *= 2; }\n",
        "on start() {\n    let f = found::Found{ has: true, value: 2.5 }\n    \
         let mut to = found::Found{ has: false, value: 0 }\n    \
         unsafe {\n        found::twice(&f, &mut to)\n    }\n    \
         println!(\"{} {}\", to.has, to.value)\n}\n",
    );
    assert!(by_tcc, "{said}");
    let _ = std::fs::remove_dir_all(&dir);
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
    edit("src/main.dz", "step {}\", unsafe { parts::parts_step(21) }", "stepped\"");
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
            .args([verb, copy.to_str().unwrap(), "--backend", "c"])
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
        "on start() {\n    println!(\"linked\")\n}\n",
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
        "on start() {\n    println!(\"linked\")\n}\n",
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
    let src = "on start() {\n    println!(\"ok\")\n}\n";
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

/// A link with link-time optimisation that fails is tried again as it is, since what stopped it
/// may be over; one that fails twice is made without, and the program is built again, with
/// nothing edited, once the marker the note names is deleted (T-1502). A linker killed once
/// left every later build of the project without it. The compiler here is a script that
/// refuses as many links as its file says.
#[cfg(unix)]
#[test]
fn a_link_that_failed_once_keeps_link_time_optimisation() {
    use std::os::unix::fs::PermissionsExt;
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let real = std::env::split_paths(&std::env::var_os("PATH").unwrap_or_default())
        .map(|d| d.join(&cc))
        .find(|p| p.is_file())
        .unwrap_or_else(|| PathBuf::from(&cc));
    let dir = copy_fixture("hello", &format!("dz_lto_once_{}", std::process::id()));
    let bin = dir.join("compiler");
    std::fs::create_dir_all(&bin).unwrap();
    let left = dir.join("refusals");
    let wrapper = bin.join(real.file_name().unwrap());
    let script = format!(
        "#!/bin/sh\nn=$(cat '{left}')\ncase \" $* \" in\n  *\" -c \"*) ;;\n  *-flto*)\n    \
         if [ \"$n\" -gt 0 ]; then echo $((n - 1)) > '{left}'; \
         echo 'linker command failed with exit code 143' >&2; exit 1; fi ;;\nesac\n\
         exec '{}' \"$@\"\n",
        real.display(),
        left = left.display(),
    );
    std::fs::write(&wrapper, script).unwrap();
    std::fs::set_permissions(&wrapper, std::fs::Permissions::from_mode(0o755)).unwrap();
    let cache = dir.join("cache");
    let build = |refusals: u32| {
        std::fs::write(&left, format!("{refusals}\n")).unwrap();
        let out = Command::new(dz())
            .args(["build", "--release", "--cc", wrapper.to_str().unwrap(), dir.to_str().unwrap()])
            .env("DZ_CACHE_DIR", &cache)
            .env_remove("DZ_CFLAGS")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(out.status.success(), "{stderr}");
        let left = std::fs::read_to_string(&left).unwrap().trim().parse::<u32>().unwrap();
        (stderr.contains("without link-time optimisation"), refusals - left)
    };
    let markers = || {
        let found = std::fs::read_dir(cache.join("obj")).into_iter().flatten().flatten();
        found
            .map(|e| e.path())
            .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("no-lto-"))
            .collect::<Vec<_>>()
    };
    assert_eq!(build(1), (false, 1), "the second try links");
    assert!(markers().is_empty());
    std::fs::remove_dir_all(dir.join("build")).unwrap();
    assert_eq!(build(2), (true, 2), "two refusals and it is linked without");
    let [marker] = &markers()[..] else { panic!("one marker") };
    // Heeded for as long as it is there.
    assert_eq!(build(1).1, 0);
    std::fs::remove_file(marker).unwrap();
    assert_eq!(build(1), (false, 1), "built again, with it");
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
        "on start() {\n    println!(\"linked\")\n}\n",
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

on start() {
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
