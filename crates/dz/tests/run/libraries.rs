//! C and C++ libraries built from a recipe: once, again when something changed, and their errors.

use super::*;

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
        "on start() {\n    let mut c = lib::Counter(5)\n    println!(\"{}\", c.next())\n}\n",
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

/// What stops a library's own CMake is shown as CMake said it, and the recipe's `options` are
/// named only where it names one of them (T-1104).
#[test]
fn a_failed_configure_blames_an_option_only_where_cmake_does() {
    if !c_compiler().is_some() || !have_cmake() {
        return;
    }
    let dir = copy_fixture("cmake", "dz_cmake_failed");
    let lists = dir.join("vendor/tally/CMakeLists.txt");
    let text = std::fs::read_to_string(&lists).unwrap();
    for (why, blamed) in [("no frobnicator on this machine", false), ("TALLY_STEP is not 3", true)]
    {
        std::fs::write(&lists, format!("{text}\nmessage(FATAL_ERROR \"{why}\")\n")).unwrap();
        let out = Command::new(dz()).args(["build", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("DZ0708") && stderr.contains(why), "{stderr}");
        assert_eq!(stderr.contains("recipe's `options`"), blamed, "{stderr}");
    }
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
        "on start() {\n    println!(\"{}\", 1)\n}\n",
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
        "on start() {\n    println!(\"{}\", 1)\n}\n",
    );
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected the import to fail:\n{stderr}");
    // DZ0703 instead where this machine has no libclang: the import is refused either way.
    assert!(stderr.contains("DZ0702") || stderr.contains("DZ0703"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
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
        "on start() {\n    println!(\"{} {}\", user::user_size(), cfg::size())\n}\n",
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

/// What a compiler warns of in a library's header is not the project's to fix (spec §15.1,
/// T-1187), and the C after it is held to `-Wall -Wextra` as before.
#[test]
fn a_librarys_header_warns_of_nothing_in_a_build() {
    let dir = scratch(
        "dz_header_warns",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nnoisy = { cpp = \"noisy\" }\n\n[cpp.libs.noisy]\ninclude_dirs = [\".\"]\nimport = [\"noisy.h\"]\nkeeps = []\nthread_safe = true\n",
        "on start() {\n    let p = noisy::Pair{ a: 2 }\n    println!(\"{} {}\", noisy::quiet(3), noisy::less(p.a, 5))\n}\n",
    );
    std::fs::write(
        dir.join("noisy.h"),
        "#pragma once\n#include <stdint.h>\ntypedef struct Flex { int n; int data[]; } Flex;\n\
         #pragma pack(push, 2)\ntypedef struct Tight { uint8_t a; uint64_t b; uint8_t *c; } Tight;\n\
         #pragma pack(pop)\ntypedef struct Pair { int a, b; } Pair;\n#pragma something_unknown\n\
         static int never(int unused, unsigned u) { int left; int i = -1; if (u > i) { return 1; } /* /* */ return 0; }\n\
         static inline int quiet(int unused) { Pair p = { 1 }; int m = 0; switch (p.a) { case 1: m = 1; case 2: m = 2; } return m; }\n\
         static inline int less(int a, unsigned b) { return a < b; }\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    if String::from_utf8_lossy(&out.stderr).contains("DZ0703") {
        return; // no libclang here
    }
    let cl: Option<&str> = None;
    #[cfg(windows)]
    let cl = cl.or(find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe").map(|_| "cl"));
    for cc in warning_compilers().into_iter().chain(cl) {
        let run = ["run", dir.to_str().unwrap(), "--cc", cc];
        // CI sets the flags of its own compiler, which another does not know.
        let flags = if cc == "cl" { "/WX" } else { "-Werror" };
        let out = Command::new(dz()).args(run).env("DZ_CFLAGS", flags).output().unwrap();
        let (said, stderr) =
            (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(normalise(&said), "2 1", "{cc}: {stderr}");
        assert!(!said.contains("warning") && !stderr.contains("warning"), "{cc}: {said}{stderr}");
        if cc == "cl" {
            continue;
        }
        let c = dir.join("build/c/a.c");
        let mut text = std::fs::read_to_string(&c).unwrap();
        text.push_str("\nstatic int own_mistake(int a) { return 1; }\n");
        let own = dir.join("build/c/own.c");
        std::fs::write(&own, text).unwrap();
        let out = Command::new(cc)
            .args(["-std=c11", "-Wall", "-Wextra", "-fsyntax-only", "-I", dir.to_str().unwrap()])
            .arg(&own)
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(stderr.contains("own_mistake"), "{cc}: {stderr}");
        assert!(!stderr.contains("noisy.h:"), "{cc}: {stderr}");
        std::fs::remove_file(&own).unwrap();
    }
    let _ = std::fs::remove_dir_all(&dir);
}
