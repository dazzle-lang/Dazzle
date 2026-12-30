//! Libraries C links (spec §15.5, T-0083): `tests/library`, built as a static and as a shared
//! library, and called by the C program beside it, which each C compiler builds warning-clean.
//!
//! The compiler is the one `run.rs` tests with, `DZ_CC` or the first there is, for the library
//! and the program both. One that cannot build a library, TCC, is left out.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn dz() -> &'static str {
    env!("CARGO_BIN_EXE_dz")
}

fn is_cl(cc: &str) -> bool {
    Path::new(cc).file_stem().is_some_and(|name| name.eq_ignore_ascii_case("cl"))
}

/// The C compiler to test with, or `None` where there is none to test with.
fn c_compiler() -> Option<String> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    match std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()) {
        Some(cc) if is_cl(&cc) => Some(cc),
        Some(cc) if cc.contains("tcc") => None,
        Some(cc) => runs(&cc).then_some(cc),
        None => ["cc", "clang", "gcc"].into_iter().find(|cc| runs(cc)).map(str::to_owned),
    }
}

/// The C++ compiler beside `cc`: `DZ_CXX`, else the driver of the same family.
fn cxx_compiler(cc: &str) -> Option<String> {
    if is_cl(cc) {
        return Some(cc.to_owned());
    }
    let named = std::env::var("DZ_CXX").ok().filter(|c| !c.is_empty());
    let cxx = named.unwrap_or_else(|| {
        if cc.contains("clang") {
            cc.replace("clang", "clang++")
        } else if cc.contains("gcc") {
            cc.replace("gcc", "g++")
        } else {
            "c++".to_owned()
        }
    });
    matches!(Command::new(&cxx).arg("--version").output(), Ok(o) if o.status.success())
        .then_some(cxx)
}

fn compiler_command(cc: &str) -> Command {
    #[cfg(windows)]
    if is_cl(cc) {
        if let Some(tool) = find_msvc_tools::find_tool(std::env::consts::ARCH, "cl.exe") {
            return tool.to_command();
        }
    }
    Command::new(cc)
}

/// `tests/library` in a folder of its own, building `output`, with `more` under `[build]`.
fn library(name: &str, output: &str, more: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/library");
    let to = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&to);
    for dir in ["src", "c"] {
        std::fs::create_dir_all(to.join(dir)).unwrap();
        for file in std::fs::read_dir(from.join(dir)).unwrap() {
            let file = file.unwrap();
            std::fs::copy(file.path(), to.join(dir).join(file.file_name())).unwrap();
        }
    }
    let manifest = std::fs::read_to_string(from.join("dazzle.toml")).unwrap();
    let manifest = manifest
        .replace("\r\n", "\n")
        .replace("output = \"static-lib\"\n", &format!("output = \"{output}\"\n{more}"));
    assert!(manifest.contains(&format!("output = \"{output}\"")), "{manifest}");
    std::fs::write(to.join("dazzle.toml"), manifest).unwrap();
    to
}

fn said(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
        .replace("\r\n", "\n")
}

/// `dz build` of `dir` through `cc`, which must succeed.
fn build(dir: &Path, cc: &str, more: &[&str]) {
    let o =
        Command::new(dz()).arg("build").arg(dir).args(["--cc", cc]).args(more).output().unwrap();
    assert!(o.status.success(), "{}", said(&o));
    // The C it generates is warning-clean (invariant 7), so no C compiler said anything.
    assert!(!said(&o).contains("warning:"), "{}", said(&o));
}

/// The library file a program links to call the library built in `dir`.
fn link_file(dir: &Path) -> PathBuf {
    let build = dir.join("build");
    ["libengine.a", "engine.lib", "libengine.dll.a", "libengine.so", "libengine.dylib"]
        .iter()
        .map(|n| build.join(n))
        .find(|p| p.is_file())
        .unwrap_or_else(|| panic!("no library in {}", build.display()))
}

/// The C or C++ program `c/<source>`, built warning-clean with the library's header, in the
/// library's own folder, where Windows finds the DLL beside it.
fn program(dir: &Path, cc: &str, source: &str) -> PathBuf {
    let build = dir.join("build");
    let exe = build.join(format!("caller-{}.exe", source.replace('.', "-")));
    let cpp = source.ends_with(".cpp");
    let mut c = compiler_command(cc);
    c.current_dir(&build);
    // What the library was built with, a sanitizer say, its program is linked with too.
    let extra = std::env::var("DZ_CFLAGS").unwrap_or_default();
    c.args(extra.split_whitespace());
    if is_cl(cc) {
        let mut fe = std::ffi::OsString::from("/Fe:");
        fe.push(&exe);
        c.args(["/nologo", "/W4", "/WX", "/I."]);
        c.args(if cpp { ["/std:c++17", "/EHsc"] } else { ["/std:c11", "/utf-8"] });
        c.arg(dir.join("c").join(source)).arg(link_file(dir)).arg(fe);
    } else {
        c.args([if cpp { "-std=c++17" } else { "-std=c11" }, "-Wall", "-Wextra", "-Werror", "-I."]);
        c.arg(dir.join("c").join(source)).arg(link_file(dir)).arg("-o").arg(&exe);
        if cfg!(not(windows)) {
            c.args(["-lm", "-pthread"]);
            c.arg(format!("-Wl,-rpath,{}", build.display()));
        }
    }
    let o = c.output().unwrap();
    assert!(o.status.success(), "{cc} on {source}:\n{}", said(&o));
    exe
}

const EXPECTED: &str = "\
same size: 1
kind 1, at 1.5 2.0, class 7
path 1.0 2.0, grid 2 3
limit 1 2.5, near 1 2
goal 1 4.0
shape 0 1.25
layers 1, title world, last 4321
step 101
step 102
drawn 6, labels 123
applied 107.0
applied 128730.0
tank 6 3, power 18
taken down after 2 steps
";

fn runs(exe: &Path) {
    let o = Command::new(exe).output().unwrap();
    assert!(o.status.success(), "{}: {}", o.status, said(&o));
    assert_eq!(said(&o), EXPECTED);
}

/// Each misuse panics, naming the function called and the one that had to come first.
fn refuses_misuse(exe: &Path) {
    for (how, says) in [
        ("early", "`engine_world_size` was called before `engine_init`"),
        ("late", "`engine_world` was called after `engine_shutdown`"),
        ("init-twice", "`engine_init` was called twice"),
        ("shutdown-first", "`engine_shutdown` was called before `engine_init`"),
    ] {
        let o = Command::new(exe).arg(how).output().unwrap();
        assert!(!o.status.success(), "{how} ran: {}", said(&o));
        assert!(said(&o).contains(says), "{how}: {}", said(&o));
    }
}

#[test]
fn a_c_program_links_a_static_library() {
    let Some(cc) = c_compiler() else { return };
    let dir = library("dz_library_static", "static-lib", "");
    build(&dir, &cc, &["--debug"]);
    let exe = program(&dir, &cc, "main.c");
    runs(&exe);
    refuses_misuse(&exe);

    // C++ reads the same header.
    if let Some(cxx) = cxx_compiler(&cc) {
        let exe = program(&dir, &cxx, "main.cpp");
        let o = Command::new(&exe).output().unwrap();
        assert_eq!(said(&o), "101 1.5 7 1\n");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_c_program_links_a_shared_library() {
    let Some(cc) = c_compiler() else { return };
    let dir = library("dz_library_shared", "shared-lib", "");
    build(&dir, &cc, &["--debug"]);
    let exe = program(&dir, &cc, "main.c");
    runs(&exe);
    refuses_misuse(&exe);
    let _ = std::fs::remove_dir_all(&dir);
}

/// An optimised library's objects are plain ones, so a program built without link-time
/// optimisation links them; and it calls the library with no check of its setup.
#[test]
fn an_optimised_library_links_both_ways() {
    let Some(cc) = c_compiler() else { return };
    for output in ["static-lib", "shared-lib"] {
        let dir = library(&format!("dz_library_release_{output}"), output, "");
        build(&dir, &cc, &["--release"]);
        runs(&program(&dir, &cc, "main.c"));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// The checking build (`DZ_CHECK_MEMORY`) checks the setup when optimised too.
#[test]
fn a_checking_build_refuses_a_call_before_init() {
    let Some(cc) = c_compiler() else { return };
    let dir = library("dz_library_checking", "static-lib", "");
    let mut flags = std::env::var("DZ_CFLAGS").unwrap_or_default();
    flags.push_str(" -DDZ_CHECK_MEMORY=1");
    let o = Command::new(dz())
        .arg("build")
        .arg(&dir)
        .args(["--cc", &cc, "--release"])
        .env("DZ_CFLAGS", flags)
        .output()
        .unwrap();
    assert!(o.status.success(), "{}", said(&o));
    refuses_misuse(&program(&dir, &cc, "main.c"));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The manifest names the two setup functions, and a library with no `main` has them too.
#[test]
fn the_manifest_names_the_setup() {
    let dir = library(
        "dz_library_names",
        "static-lib",
        "init = \"Engine_Start\"\nshutdown = \"Engine_Stop\"\n",
    );
    std::fs::write(
        dir.join("src/lib.dz"),
        "#[export]\nfn engine_one() -> i32 {\n    return 1\n}\n",
    )
    .unwrap();
    // `dz c` needs no C compiler, and writes the header as a build does.
    let o = Command::new(dz()).arg("c").arg(&dir).output().unwrap();
    assert!(o.status.success(), "{}", said(&o));
    let header = std::fs::read_to_string(dir.join("build/engine.h")).unwrap();
    for proto in
        ["void Engine_Start(void);", "void Engine_Stop(void);", "int32_t engine_one(void);"]
    {
        assert!(header.contains(proto), "no `{proto}` in:\n{header}");
    }
    assert!(!header.contains("engine_init"), "{header}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A setup name C cannot use, two that are the same, and one on a program: each is an error
/// in the manifest.
#[test]
fn a_bad_setup_name_is_refused_in_the_manifest() {
    for (output, more, says) in [
        ("static-lib", "init = \"main\"\n", "`main` cannot be a C function's name"),
        ("static-lib", "shutdown = \"dz_stop\"\n", "`dz_stop` cannot be a C function's name"),
        ("shared-lib", "init = \"a_b\"\nshutdown = \"a_b\"\n", "are both `a_b`"),
        ("executable", "init = \"Start\"\n", "names a library's C function"),
    ] {
        let dir = library("dz_library_bad_setup", output, more);
        let o = Command::new(dz()).arg("check").arg(&dir).output().unwrap();
        assert!(!o.status.success(), "{more}: accepted");
        assert!(said(&o).contains("DZ0004") && said(&o).contains(says), "{more}: {}", said(&o));
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A struct that crosses to C keeps no owner arena, so C sees the fields it declares
/// (T-0602); the same struct in a program keeps one.
#[test]
fn a_struct_that_crosses_keeps_no_arena() {
    let c_of = |dir: &Path| {
        let o = Command::new(dz()).arg("c").arg(dir).output().unwrap();
        assert!(o.status.success(), "{}", said(&o));
        std::fs::read_to_string(dir.join("build/c/engine.c")).unwrap()
    };
    let dir = library("dz_library_no_arena", "static-lib", "");
    let as_library = c_of(&dir);
    assert!(!as_library.contains("dz_arena_m_queue"), "an arena slot crosses to C");
    let _ = std::fs::remove_dir_all(&dir);

    let dir = library("dz_library_as_program", "executable", "");
    let path = dir.join("src/lib.dz");
    let source = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
    let source = source.replace("#[export]\n", "").replace("#[export(c)]\n", "");
    let source = source.replace("    STEPS = 100\n", "    let mut w = engine_world(1.0, 2.0)\n    println!(\"{}\", engine_step(&mut w, \"a\"))\n");
    std::fs::write(&path, source).unwrap();
    assert!(
        c_of(&dir).contains("dz_arena_m_queue"),
        "no arena in a program: the test shows nothing"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A library's `on start` runs in its init, which gives C nothing, so it cannot fail or make a
/// state, and nothing would call an `on tick` (spec §3.1).
#[test]
fn a_library_s_on_start_cannot_fail() {
    let dir = std::env::temp_dir().join(format!("dz_library_main_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let toml = "[module]\nname = \"engine\"\nsources = [\"src/**/*.dz\"]\n\n\
                [build]\noutput = \"static-lib\"\n\n[dependencies]\nstd = { open = true }\n";
    std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
    let check = |main: &str| {
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        Command::new(dz()).arg("check").arg(&dir).output().unwrap()
    };
    for wrong in [
        "on start() !-> void {\n    return error(\"no\")\n}\n",
        "on start() -> i32 {\n    return 1\n}\n",
        "on start() {}\n\non tick() -> Flow {\n    return .Stop\n}\n",
    ] {
        let o = check(wrong);
        assert!(!o.status.success() && said(&o).contains("DZ0938"), "{}", said(&o));
    }
    let o = check("on start() {}\n");
    assert!(o.status.success(), "{}", said(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build with nothing to do is up to date only while all of the library is there.
#[test]
fn a_deleted_header_is_written_again() {
    let Some(cc) = c_compiler() else { return };
    let dir = library("dz_library_header_again", "static-lib", "");
    build(&dir, &cc, &[]);
    let header = dir.join("build/engine.h");
    let first = std::fs::read_to_string(&header).unwrap();
    std::fs::remove_file(&header).unwrap();
    build(&dir, &cc, &[]);
    assert_eq!(std::fs::read_to_string(&header).unwrap(), first);
    let _ = std::fs::remove_dir_all(&dir);
}

/// What only a program has is refused, each saying so.
#[test]
fn a_library_is_not_run_profiled_or_built_for_the_web() {
    let dir = library("dz_library_refused", "static-lib", "");
    for (args, says) in [
        (vec!["run"], "no program to run"),
        (vec!["build", "--profile"], "not profiled"),
        (vec!["build", "--target", "web"], "not built for the web"),
    ] {
        let o = Command::new(dz()).args(&args).arg(&dir).output().unwrap();
        assert!(!o.status.success(), "{args:?} succeeded");
        assert!(said(&o).contains(says), "{args:?}: {}", said(&o));
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A library that is there built already is linked by its name, from the folder it is in: `link_libs`
/// and `lib_dirs` (spec §15.1, T-0882). One that is not there is named, and so is what a program that
/// asks for none is missing (T-1512).
#[test]
fn a_library_built_already_is_linked_by_name() {
    let Some(cc) = c_compiler() else { return };
    let dir = library("dz_library_by_name", "shared-lib", "");
    std::fs::write(
        dir.join("src/lib.dz"),
        "#[export]\nfn engine_twice(n: i32) -> i32 {\n    return n * 2\n}\n",
    )
    .unwrap();
    build(&dir, &cc, &["--debug"]);
    let built = dir.join("build").display().to_string().replace('\\', "/");
    let game = dir.join("game");
    std::fs::create_dir_all(game.join("src")).unwrap();
    std::fs::write(
        game.join("src/main.dz"),
        "on start() {\n    engine::engine_init()\n    println!(\"{}\", engine::engine_twice(21))\n}\n",
    )
    .unwrap();
    let manifest = |lib: &str| {
        format!(
            "[module]\nname = \"game\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n\
             engine = {{ cpp = \"engine\" }}\n\n[cpp.libs.engine]\nroot = \"{built}\"\ninclude_dirs = [\".\"]\nimport = [\"engine.h\"]\n\
             lib_dirs = [\".\"]\nlink_libs = [{lib}]\n\n\
             [build]\noutput = \"executable\"\n"
        )
    };
    let run = |lib: &str| {
        std::fs::write(game.join("dazzle.toml"), manifest(lib)).unwrap();
        let path = std::env::var_os("PATH").unwrap_or_default();
        let paths = std::iter::once(dir.join("build")).chain(std::env::split_paths(&path));
        Command::new(dz())
            .arg("run")
            .arg(&game)
            .args(["--cc", &cc])
            .env("PATH", std::env::join_paths(paths).unwrap())
            .env("LD_LIBRARY_PATH", dir.join("build"))
            .env("DYLD_LIBRARY_PATH", dir.join("build"))
            .output()
            .unwrap()
    };
    let o = run("\"engine\"");
    assert!(o.status.success(), "{}", said(&o));
    assert_eq!(String::from_utf8_lossy(&o.stdout).trim_end(), "42", "{}", said(&o));
    let o = run("\"no_such_engine\"");
    assert!(!o.status.success(), "{}", said(&o));
    assert!(said(&o).contains("could not find the library `no_such_engine`"), "{}", said(&o));
    let o = run("");
    assert!(!o.status.success(), "{}", said(&o));
    assert!(said(&o).contains("engine_twice"), "{}", said(&o));
    let _ = std::fs::remove_dir_all(&dir);
}

/// `--cxx` names the C++ compiler, before `[build] cxx`: only a program with C++ in it asks for one.
#[test]
fn the_cxx_flag_names_the_cpp_compiler() {
    let Some(cc) = c_compiler() else { return };
    let dir = std::env::temp_dir().join("dz_cxx_flag");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"flagged\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n\
         [cpp.libs.one]\nroot = \"vendor\"\nsources = [\"one.cpp\"]\n\n[build]\noutput = \"executable\"\ncxx = \"no-compiler-of-the-manifest\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("vendor/one.cpp"), "extern \"C\" int one() { return 1; }\n").unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {\n    println!(\"built\")\n}\n").unwrap();
    let run = |more: &[&str]| {
        let mut c = Command::new(dz());
        c.arg("run").arg(&dir).args(["--cc", &cc]).args(more).env_remove("DZ_CXX");
        c.output().unwrap()
    };
    let o = run(&[]);
    assert!(
        !o.status.success() && said(&o).contains("no-compiler-of-the-manifest"),
        "{}",
        said(&o)
    );
    for flag in [&["--cxx", "no-compiler-of-the-flag"][..], &["--cxx=no-compiler-of-the-flag"]] {
        let o = run(flag);
        assert!(
            !o.status.success() && said(&o).contains("no-compiler-of-the-flag"),
            "{}",
            said(&o)
        );
        assert!(!said(&o).contains("of-the-manifest"), "{}", said(&o));
    }
    if let Some(cxx) = cxx_compiler(&cc) {
        let o = run(&["--cxx", &cxx]);
        assert!(o.status.success(), "{}", said(&o));
        assert!(said(&o).contains("built"), "{}", said(&o));
    }
    let _ = std::fs::remove_dir_all(&dir);
}
