//! Microsoft\x27s C++ headers refuse a clang older than they were written for, and Visual Studio
//! carries one they accept (T-0774). In a test program of its own: the libclang a process reads
//! with is chosen once.
#![cfg(windows)]

use std::path::{Path, PathBuf};

use dz_cppimport::{import, Request};

/// The LLVM on PATH, whose libclang is the one found first.
fn installed() -> Option<PathBuf> {
    let path = std::env::var_os("PATH")?;
    let bin = std::env::split_paths(&path)
        .find(|d| d.join("clang.exe").is_file() && d.join("libclang.dll").is_file())?;
    bin.parent().map(Path::to_path_buf)
}

/// A Visual Studio is made whose libclang is the installed one again, told apart by a header
/// among clang\x27s own: `yvals_core.h` refuses a clang that has not got it.
#[test]
fn headers_that_refuse_the_clang_found_first_are_read_by_visual_studio_s() {
    if std::env::var_os("LIBCLANG_PATH").is_some() {
        eprintln!("skipped: LIBCLANG_PATH names the libclang to use");
        return;
    }
    let Some(llvm) = installed() else {
        eprintln!("skipped: no LLVM on PATH");
        return;
    };
    // One folder for every run: the copy of libclang in it is 80 MB, and still loaded at the end.
    let root = Path::new(env!("CARGO_TARGET_TMPDIR")).join("visual_studio");
    let _ = std::fs::remove_dir_all(&root);
    let tools = root.join("VC").join("Tools");
    let include = tools.join("MSVC").join("14.99.1").join("include");
    let host = if cfg!(target_arch = "aarch64") { "ARM64" } else { "x64" };
    let bin = tools.join("Llvm").join(host).join("bin");
    std::fs::create_dir_all(&include).unwrap();
    std::fs::create_dir_all(&bin).unwrap();
    std::fs::write(
        include.join("yvals_core.h"),
        "#pragma once\n#if !__has_include(<dz_newer.h>)\n#error STL1000: Unexpected compiler \
         version, expected Clang 99 or newer.\n#endif\n",
    )
    .unwrap();
    std::fs::write(
        include.join("shape.h"),
        "#pragma once\n#include <yvals_core.h>\nnamespace shape { int sides(int n); }\n",
    )
    .unwrap();

    let headers = ["shape.h".to_owned()];
    let dirs = [include.clone()];
    let req = Request {
        headers: &headers,
        include_dirs: &dirs,
        defines: &[],
        cpp_standard: "c++17",
        from_dir: &root,
        instantiate: &[],
        cache: None,
        target: &[],
    };
    // With no clang beside them the refusal stands.
    let refused = import(&req).err().map(|e| format!("{e:?}")).unwrap_or_default();
    assert!(refused.contains("STL1000"), "{refused}");

    std::fs::copy(llvm.join("bin/libclang.dll"), bin.join("libclang.dll")).unwrap();
    let version = std::fs::read_dir(llvm.join("lib/clang")).unwrap().flatten().next().unwrap();
    let own = tools.join("Llvm").join(host).join("lib/clang").join(version.file_name());
    std::fs::create_dir_all(own.join("include")).unwrap();
    for name in ["stddef.h", "dz_newer.h"] {
        std::fs::write(own.join("include").join(name), "#pragma once\n").unwrap();
    }
    let read = import(&req);
    assert!(read.is_ok(), "{read:?}");
}
