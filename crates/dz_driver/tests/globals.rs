//! A header's global variable is a Dazzle `static` C++ owns (spec §7.7, §15.2; T-0364): a
//! function that touches one is the main thread's, said with `#[main_thread]` (§22.5), and
//! one that touches it only inside `unsafe` vouches for it there. A const that has no value
//! the import can read, and a variable whose type does not cross, are left out with their
//! reasons, which a use of one shows.
//!
//! Each case is a small workspace written to a temporary folder around one header. Reading
//! a header needs libclang, which a machine may not have: then the case says so and passes,
//! as the other tests that import headers do.

use std::path::{Path, PathBuf};

use dz_diag::{codes, Severity};

const HEADER: &str = "\
#pragma once
namespace gui {
extern int frames;
extern const int later;
}
extern float scale;
";

/// A workspace whose dependency `lib` is `HEADER`, with `source` as its one file.
fn workspace(tag: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_globals_{tag}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(dir.join("vendor/lib.hpp"), HEADER).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         lib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\nroot = \"vendor\"\ninclude_dirs = [\".\"]\n\
         import = [\"lib.hpp\"]\nkeeps = []\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

/// The analysis, or `None` when this machine cannot read a header at all.
fn analyse(dir: &Path) -> Option<dz_driver::Analysis> {
    let a = dz_driver::analyse(dir);
    if a.diags.iter().any(|d| d.code == Some(codes::CPP_UNAVAILABLE)) {
        eprintln!("skipping: libclang is not available");
        return None;
    }
    Some(a)
}

fn errors(a: &dz_driver::Analysis) -> Vec<&'static str> {
    let mut out: Vec<&'static str> =
        a.diags.iter().filter(|d| d.severity == Severity::Error).filter_map(|d| d.code).collect();
    out.sort();
    out
}

fn check(tag: &str, source: &str) -> Option<(Vec<&'static str>, String)> {
    let dir = workspace(tag, source);
    let a = analyse(&dir)?;
    let shown = a.diags.iter().map(|d| format!("{d:?}\n")).collect::<String>();
    let out = (errors(&a), shown);
    let _ = std::fs::remove_dir_all(dir);
    Some(out)
}

#[test]
fn a_global_is_a_static_on_the_main_thread() {
    let source = "\
#[main_thread]
fn bump() -> i32 {
    lib::gui::frames += 1
    lib::scale = lib::scale * 2.0
    return lib::gui::frames
}

on start() {
    let f: i32 = bump()
    let s: f32 = lib::scale
    println!(\"{} {}\", f, s)
}
";
    let Some((errors, shown)) = check("marked", source) else { return };
    assert!(errors.is_empty(), "{shown}");
}

#[test]
fn touching_a_global_without_the_mark_is_an_error() {
    let source = "\
fn bump() {
    lib::gui::frames += 1
}

on start() {
    bump()
}
";
    let Some((errors, shown)) = check("unmarked", source) else { return };
    assert_eq!(errors, [codes::MAIN_THREAD_NOT_DECLARED], "{shown}");
}

#[test]
fn inside_unsafe_a_global_needs_no_mark() {
    let source = "\
fn bump() {
    unsafe {
        lib::gui::frames += 1
    }
}

on start() {
    bump()
}
";
    let Some((errors, shown)) = check("unsafe", source) else { return };
    assert!(errors.is_empty(), "{shown}");
}

#[test]
fn a_const_with_no_value_is_left_out_saying_why() {
    let source = "\
on start() {
    let n = lib::gui::later
}
";
    let Some((errors, shown)) = check("later", source) else { return };
    assert_eq!(errors.len(), 1, "{shown}");
    assert!(shown.contains("not a number, `bool` or enumerator"), "{shown}");
}
