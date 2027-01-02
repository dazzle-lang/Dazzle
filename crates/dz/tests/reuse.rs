//! An edit lowers only the modules it can affect (T-0197, T-0349): the others' C is put
//! together from the pieces the last build stored. `crates/dz/tests/incremental.rs` holds
//! the result to a clean build; this pins that something is in fact kept, and that
//! `DZ_INCREMENTAL=verify` would say if what was kept were wrong.
//!
//! The project is an app over a library. The library's stored piece is changed by hand,
//! keeping its size, to multiply by three: only whether it is lowered again can tell.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

#[cfg(feature = "cranelift")]
mod tcc;

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_reuse_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for d in ["src", "lib/src"] {
        std::fs::create_dir_all(dir.join(d)).unwrap();
    }
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { path = \"lib\", open = true }\n\n\
         [build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib/dazzle.toml"),
        "[module]\nname = \"lib\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n",
    )
    .unwrap();
    // `unused` is a warning the library's ownership check gives, printed again for it while
    // it is not checked again.
    std::fs::write(
        dir.join("lib/src/lib.dz"),
        "pub fn twice(x: i32) -> i32 {\n    let unused = 1\n    return x * 2\n}\n",
    )
    .unwrap();
    write_main(&dir, 1);
    dir
}

fn write_main(dir: &Path, n: i32) {
    let text = format!("on start() {{\n    println!(\"{{}}\", twice({n}))\n}}\n");
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
}

fn dz(dir: &Path, incremental: Option<&str>) -> Output {
    dz_by("c", dir, incremental)
}

fn dz_by(backend: &str, dir: &Path, incremental: Option<&str>) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_dz"));
    cmd.args(["run", "--backend", backend]).current_dir(dir);
    for name in ["DZ_INCREMENTAL", "DZ_REGIONS", "DZ_CFLAGS", "DZ_STAMP_IDENTITY"] {
        cmd.env_remove(name);
    }
    if let Some(v) = incremental {
        cmd.env("DZ_INCREMENTAL", v);
    }
    cmd.env("DZ_CACHE_DIR", std::env::temp_dir().join("dz_reuse_cache"));
    cmd.output().expect("failed to run dz")
}

/// The store of the pieces the last build's C was put together from, with the library's
/// `* 2` made `* 3`, the same length. The store is in two parts, the pieces the build lowered
/// and the rest (T-0424), and the library's is in whichever the last build left it in.
fn tamper(dir: &Path) {
    let objects = dir.join("build/c/obj/dz");
    let store = std::fs::read_dir(&objects)
        .unwrap()
        .flatten()
        .find(|e| e.path().join("pieces").is_file())
        .expect("the store of pieces")
        .path();
    let mut found = false;
    for part in ["pieces", "pieces.lowered"] {
        let Ok(text) = std::fs::read_to_string(store.join(part)) else { continue };
        let Some(at) = text.find("dz_prod_i32(") else { continue };
        let changed = text[..at].to_owned() + &text[at..].replacen(", 2, ", ", 3, ", 1);
        if changed != text {
            std::fs::write(store.join(part), changed).unwrap();
            found = true;
            break;
        }
    }
    assert!(found, "the library's piece multiplies by two");
}

#[test]
fn an_edit_keeps_the_modules_it_cannot_affect() {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    if !["cc", "clang", "gcc"].into_iter().any(runs) && std::env::var_os("DZ_CC").is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = project("edit");
    let first = dz(&dir, None);
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    assert_eq!(String::from_utf8_lossy(&first.stdout).trim(), "2");

    // The app's edit cannot reach the library, so its piece is kept, even changed by hand.
    tamper(&dir);
    write_main(&dir, 2);
    let edited = dz(&dir, None);
    let stderr = String::from_utf8_lossy(&edited.stderr);
    assert!(edited.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&edited.stdout).trim(), "6", "the piece was not kept");
    assert!(stderr.contains("DZ0406"), "the library's warning is printed again:\n{stderr}");

    // Verify lowers the whole program too, and sees the file is not what it would write.
    write_main(&dir, 3);
    let verified = dz(&dir, Some("verify"));
    let stderr = String::from_utf8_lossy(&verified.stderr);
    assert!(!verified.status.success(), "verify must refuse a kept piece that is wrong");
    assert!(stderr.contains("lib.c"), "it names the file:\n{stderr}");

    // Without reuse, every module is lowered, which puts it right.
    let whole = dz(&dir, Some("0"));
    assert!(whole.status.success(), "{}", String::from_utf8_lossy(&whole.stderr));
    assert_eq!(String::from_utf8_lossy(&whole.stdout).trim(), "6");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A build stopped after the pieces it lowered were stored and before its records were leaves
/// no record beside a piece that is not its own (T-0850): with the edit undone, the module is
/// lowered again rather than taken for the one it was. Stopped here by a folder where the
/// store's layout goes, which is written between the two.
#[test]
fn an_edit_undone_after_a_stopped_build_is_lowered_again() {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    if !["cc", "clang", "gcc"].into_iter().any(runs) && std::env::var_os("DZ_CC").is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = project("stopped");
    let lib = dir.join("lib/src/lib.dz");
    let before = std::fs::read_to_string(&lib).unwrap();
    let ran = || {
        let out = dz(&dir, None);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(ran(), "2");
    let store = std::fs::read_dir(dir.join("build/c/obj/dz"))
        .unwrap()
        .flatten()
        .find(|e| e.path().join("pieces").is_file())
        .expect("the store of pieces")
        .path();
    let _ = std::fs::remove_file(store.join("layout"));
    std::fs::create_dir_all(store.join("layout/in the way")).unwrap();

    std::fs::write(&lib, before.replace("x * 2", "x * 5")).unwrap();
    assert_eq!(ran(), "5");
    std::fs::write(&lib, &before).unwrap();
    assert_eq!(ran(), "2", "the edit's C was taken for what it was before");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Cranelift's build writes the next store beside the last one while it links (T-1616). One stopped
/// before it was in place leaves it there, and one stopped between the store's two files leaves one
/// of them: the next build takes the first away and lowers every module for the second.
#[cfg(feature = "cranelift")]
#[test]
fn a_store_half_written_is_not_read() {
    if tcc::no_linker() {
        return;
    }
    let dir = project("half");
    let ran = |incremental| {
        let out = dz_by("cranelift", &dir, incremental);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    assert_eq!(ran(None), "2");
    let store = std::fs::read_dir(dir.join("build/clif/obj/dz"))
        .unwrap()
        .flatten()
        .map(|e| e.path())
        .find(|p| p.join("pieces").is_file())
        .expect("the store of pieces");
    let left = store.join("pieces.1.tmp");
    std::fs::write(&left, "half of a store").unwrap();
    write_main(&dir, 2);
    assert_eq!(ran(Some("verify")), "4");
    assert!(!left.exists(), "what the stopped build left is taken away");

    std::fs::remove_file(store.join("pieces.lowered")).unwrap();
    write_main(&dir, 3);
    assert_eq!(ran(Some("verify")), "6");
    assert!(store.join("pieces.lowered").is_file(), "both of the store's files are there again");
    let _ = std::fs::remove_dir_all(&dir);
}
