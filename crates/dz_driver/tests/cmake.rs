//! A recipe that names its CMake build, as analysis sees it (spec §15.1, D-0090). Analysis
//! never runs CMake (`dz`'s own tests build one); it reads what a build installed, and says
//! so when nothing has been.

use std::path::{Path, PathBuf};

use dz_driver::{analyse_with, Mode};

/// A fresh project in the temp dir: `files` as (relative path, contents).
fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-cmake-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in files {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    dir
}

fn codes(dir: &Path, mode: Mode) -> Vec<&'static str> {
    analyse_with(dir, &|_| None, mode).diags.iter().filter_map(|d| d.code).collect()
}

const MANIFEST: &str = "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n\
    [dependencies]\ntally = { cpp = \"tally\" }\n\n\
    [cpp.libs.tally]\ncmake = \"vendor/tally\"\nimport = [\"tally.h\"]\n";
const MAIN: &str = "on start() {\n    let n: i32 = tally::tally_add(1, 2)\n}\n";
const CMAKELISTS: &str = "cmake_minimum_required(VERSION 3.16)\nproject(tally C)\n";

#[test]
fn a_cmake_library_no_build_has_installed_is_reported_as_not_built() {
    let dir = project(
        "unbuilt",
        &[
            ("dazzle.toml", MANIFEST),
            ("src/main.dz", MAIN),
            ("vendor/tally/CMakeLists.txt", CMAKELISTS),
        ],
    );
    for mode in [Mode::Build, Mode::Editor] {
        let found = codes(&dir, mode);
        assert!(found.contains(&"DZ0709"), "{mode:?}: {found:?}");
        // Not clang's "file not found", which would not say why.
        assert!(!found.contains(&"DZ0702"), "{mode:?}: {found:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_install_made_in_another_folder_is_reported_as_not_built() {
    // A project moved or copied keeps what its build installed where it was, and that
    // install's pkg-config file names the old folder throughout. Analysis never builds, so
    // it does not read that install either, and says why instead of "file not found".
    let dir = project(
        "moved",
        &[
            ("dazzle.toml", MANIFEST),
            ("src/main.dz", MAIN),
            ("vendor/tally/CMakeLists.txt", CMAKELISTS),
            ("build/cmake/tally/Debug/install/include/tally.h", "int tally_add(int a, int b);\n"),
            ("build/cmake/tally/Debug/dz-stamp", "0\n0\n/the/folder/the/project/left\n"),
        ],
    );
    for mode in [Mode::Build, Mode::Editor] {
        let found = codes(&dir, mode);
        assert!(found.contains(&"DZ0709"), "{mode:?}: {found:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cmake_library_is_read_from_its_install() {
    // What a debug build of the library leaves in `build/cmake/tally/Debug/install`: the
    // header requires the define the pkg-config file gives, so it reads only if both the
    // include dir and the define came from there.
    let pc = "prefix=${pcfiledir}/../..\nincludedir=${prefix}/include\n\
              Name: tally\nLibs: -ltally\nCflags: -I${includedir} -DTALLY_OK=1\n";
    let header = "#ifndef TALLY_OK\n#error \"no define from tally.pc\"\n#endif\n\
                  #ifdef __cplusplus\nextern \"C\"\n#endif\nint tally_add(int a, int b);\n";
    let dir = project(
        "installed",
        &[
            ("dazzle.toml", MANIFEST),
            ("src/main.dz", MAIN),
            ("vendor/tally/CMakeLists.txt", CMAKELISTS),
            ("build/cmake/tally/Debug/install/include/tally.h", header),
            ("build/cmake/tally/Debug/install/lib/pkgconfig/tally.pc", ""),
        ],
    );
    // `${pcfiledir}` is pkg-config's own; this reader expands only the file's variables, so
    // the prefix is written out.
    let install = dir.join("build/cmake/tally/Debug/install");
    let pc = pc.replace("${pcfiledir}/../..", &install.to_string_lossy().replace('\\', "/"));
    std::fs::write(install.join("lib/pkgconfig/tally.pc"), pc).unwrap();
    // What `dz` writes once a build has installed, whose last line says where it was made.
    let build = dir.join("build/cmake/tally/Debug");
    let stamp = format!("0\n0\n{}\n", dz_project::cmake::location(&build));
    std::fs::write(build.join("dz-stamp"), stamp).unwrap();

    let analysis = analyse_with(&dir, &|_| None, Mode::Build);
    if analysis.diags.iter().any(|d| d.code == Some("DZ0703")) {
        eprintln!("skipping: libclang is not available");
        return;
    }
    let found: Vec<_> = analysis.diags.iter().filter_map(|d| d.code).collect();
    assert!(!analysis.diags.has_errors(), "{found:?}");
    let ws = analysis.ws.as_ref().unwrap();
    let link = ws.link_inputs();
    assert!(link.libs.contains(&"tally".to_owned()), "{:?}", link.libs);
    let _ = std::fs::remove_dir_all(&dir);
}

/// `uses` names another recipe of the same manifest, which a CMake one may be: ImGui's
/// SDL3 backend includes SDL's installed headers (spec §15.1).
#[test]
fn uses_names_another_recipe_of_the_manifest() {
    let manifest = "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n\
        [cpp.libs.tally]\ncmake = \"vendor/tally\"\n\n\
        [cpp.libs.plain]\nsources = [\"vendor/tally/*.c\"]\n\
        uses = [\"tally\", \"plain\", \"absent\"]\n";
    let dir = project(
        "uses",
        &[
            ("dazzle.toml", manifest),
            ("src/main.dz", "on start() {}\n"),
            ("vendor/tally/CMakeLists.txt", CMAKELISTS),
            ("vendor/tally/tally.c", "int tally;\n"),
        ],
    );
    let analysis = analyse_with(&dir, &|_| None, Mode::Build);
    let messages: Vec<&str> = analysis
        .diags
        .iter()
        .filter(|d| d.code == Some("DZ0004"))
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "`[cpp.libs.plain]` cannot use itself",
            "no recipe `[cpp.libs.absent]` in this manifest or one it depends on",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// `uses` may name a recipe of a module the manifest depends on: raygui's binding builds
/// raygui against the recipe of raylib's binding (spec §15.1).
#[test]
fn uses_names_a_recipe_of_a_dependency() {
    let dir = project(
        "uses_dep",
        &[
            (
                "dazzle.toml",
                "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
                 base = { path = \"base\" }\n\n[cpp.libs.top]\nsources = [\"top.c\"]\n\
                 uses = [\"basel\"]\n",
            ),
            ("src/main.dz", "on start() {}\n"),
            ("top.c", "int top;\n"),
            (
                "base/dazzle.toml",
                "[module]\nname = \"base\"\nsources = [\"src/*.dz\"]\n\n\
                 [cpp.libs.basel]\nsources = [\"base.c\"]\ninclude_dirs = [\".\"]\n",
            ),
            ("base/src/lib.dz", "pub fn one() -> i32 {\n    return 1\n}\n"),
            ("base/base.c", "int base;\n"),
        ],
    );
    let analysis = analyse_with(&dir, &|_| None, Mode::Build);
    let uses: Vec<&str> = analysis
        .diags
        .iter()
        .filter(|d| d.code == Some("DZ0004"))
        .map(|d| d.message.as_str())
        .collect();
    assert!(uses.is_empty(), "{uses:?}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cmake_recipe_refuses_the_keys_that_build_from_source() {
    let manifest = "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n\
        [cpp.libs.tally]\ncmake = \"vendor/tally\"\nsources = [\"vendor/tally/*.c\"]\n\
        defines = [\"X=1\"]\n\n\
        [cpp.libs.plain]\nsources = [\"vendor/tally/*.c\"]\noptions = { X = true }\n";
    let dir = project(
        "keys",
        &[
            ("dazzle.toml", manifest),
            ("src/main.dz", "on start() {}\n"),
            ("vendor/tally/CMakeLists.txt", CMAKELISTS),
            ("vendor/tally/tally.c", "int tally;\n"),
        ],
    );
    let analysis = analyse_with(&dir, &|_| None, Mode::Build);
    let messages: Vec<&str> = analysis
        .diags
        .iter()
        .filter(|d| d.code == Some("DZ0004"))
        .map(|d| d.message.as_str())
        .collect();
    assert_eq!(
        messages,
        [
            "`sources` cannot be used with `cmake`",
            "`defines` cannot be used with `cmake`",
            "`options` in `[cpp.libs.plain]` needs `cmake`",
        ]
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two versions of a library are one error, that there are two modules of the name, and not
/// one more for each recipe both have (T-0941).
#[test]
fn two_versions_of_a_library_are_said_once() {
    let library = |name: &str| {
        format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/*.dz\"]\n\n[cpp.libs.imgui]\nimport = \
             [\"imgui.h\"]\ninclude_dirs = [\".\"]\n\n[cpp.libs.fonts]\nimport = [\"fonts.h\"]\n\
             include_dirs = [\".\"]\n"
        )
    };
    let app = "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
        one = { path = \"one\" }\ntwo = { path = \"two\" }\n";
    let codes_with = |second: &str| {
        let mut files =
            vec![("dazzle.toml", app.to_owned()), ("src/main.dz", "on start() {}\n".to_owned())];
        for (at, name) in [
            (["one/dazzle.toml", "one/imgui.h", "one/fonts.h", "one/src/a.dz"], "imgui"),
            (["two/dazzle.toml", "two/imgui.h", "two/fonts.h", "two/src/a.dz"], second),
        ] {
            files.push((at[0], library(name)));
            files.push((at[1], "void imgui_begin(void);\n".to_owned()));
            files.push((at[2], "void fonts_load(void);\n".to_owned()));
            files.push((at[3], "pub fn unused() {}\n".to_owned()));
        }
        let files: Vec<(&str, &str)> = files.iter().map(|(p, t)| (*p, t.as_str())).collect();
        let dir = project(&format!("two_versions_{second}"), &files);
        let analysis = analyse_with(&dir, &|_| None, Mode::Build);
        let codes: Vec<_> = analysis.diags.iter().filter_map(|d| d.code).collect();
        let _ = std::fs::remove_dir_all(&dir);
        codes
    };
    assert_eq!(codes_with("imgui"), ["DZ0010"]);
    // Two libraries that build the same C library are still told, once for each.
    assert_eq!(codes_with("other"), ["DZ0004", "DZ0004"]);
}

/// A recipe named `libc` clashes with the standard library's, which the compiler makes and no
/// manifest holds: the error says so, and points at nothing in `std`'s sources (T-0594).
#[test]
fn a_recipe_named_like_std_s_own_is_refused_at_the_recipe_alone() {
    let manifest = "[module]\nname = \"app\"\nsources = [\"src/*.dz\"]\n\n\
        [cpp.libs.libc]\nimport = [\"stdlib.h\"]\n";
    let dir =
        project("libc_recipe", &[("dazzle.toml", manifest), ("src/main.dz", "on start() {}\n")]);
    let analysis = analyse_with(&dir, &|_| None, Mode::Build);
    let clashes: Vec<_> = analysis.diags.iter().filter(|d| d.code == Some("DZ0004")).collect();
    assert_eq!(clashes.len(), 1, "{clashes:?}");
    assert_eq!(clashes[0].message, "library `libc` is the standard library's");
    assert_eq!(clashes[0].labels.len(), 1, "{:?}", clashes[0].labels);
    let _ = std::fs::remove_dir_all(&dir);
}
