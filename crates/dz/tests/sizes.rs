//! The editor's layouts against the C compiler's (T-0071).
//!
//! The editor says how big a type is, and where its fields are, by reading the C the output
//! writes for it and laying that out by C's rule (`dz_c::sizes`), with no C compiler. Here
//! each type a generated program defines is laid out by that reader and the answer written
//! into the program's own C as `_Static_assert`s, which a C compiler then checks: the
//! programs are run-corpus ones with unions, trait objects, polymorphic structs, closures,
//! packs, optionals and mirrored C++ classes (`_Alignas`, `#pragma pack`).

use std::path::{Path, PathBuf};
use std::process::Command;

use dz_c::sizes::{Reader, Target};

const PROGRAMS: &[&str] = &[
    "plain_unions",
    "unions",
    "recursive_union",
    "dynamic",
    "virtual_home",
    "virtual_results",
    "optionals",
    "optional_refs",
    "optional_owned",
    "closures",
    "pack_types",
    "parallel_rc",
    "const_array_slices",
    "cppinterop",
    "cpphazards",
];

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn c_compiler() -> Option<String> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    match std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()) {
        Some(cc) if is_cl(&cc) => Some(cc),
        Some(cc) => runs(&cc).then_some(cc),
        None => ["cc", "clang", "gcc"].into_iter().find(|cc| runs(cc)).map(str::to_owned),
    }
}

fn is_cl(cc: &str) -> bool {
    Path::new(cc).file_stem().is_some_and(|s| s.eq_ignore_ascii_case("cl"))
}

/// Whether `file` compiles, its syntax and its `_Static_assert`s only, with `include` on the
/// path; and what the compiler said.
fn compiles(cc: &str, file: &Path, include: &Path) -> (bool, String) {
    let mut cmd = Command::new(cc);
    if is_cl(cc) {
        cmd.args(["/nologo", "/std:c11", "/Zs"]).arg(format!("/I{}", include.display()));
    } else {
        cmd.args(["-std=c11", "-fsyntax-only", "-w"]).arg("-I").arg(include);
    }
    match cmd.arg(file).output() {
        Ok(o) => (
            o.status.success(),
            format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
        ),
        Err(e) => (false, e.to_string()),
    }
}

fn copy_dir(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (src, dst) = (entry.path(), to.join(entry.file_name()));
        if entry.file_name() == "build" {
            continue;
        }
        if src.is_dir() {
            copy_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).unwrap();
        }
    }
}

/// The `_Static_assert`s that hold `reader`'s answer for every type `text` defines.
fn asserts(reader: &Reader, names: &[String]) -> (String, usize) {
    let mut out = String::from("\n#include <stddef.h>\n");
    let mut n = 0;
    for name in names {
        let Some(l) = reader.layout(name) else { continue };
        out.push_str(&format!(
            "_Static_assert(sizeof({name}) == {} && _Alignof({name}) == {}, \"{name}\");\n",
            l.size, l.align
        ));
        for f in &l.fields {
            out.push_str(&format!(
                "_Static_assert(offsetof({name}, {}) == {}, \"{name}.{}\");\n",
                f.name, f.offset, f.name
            ));
        }
        n += 1;
    }
    (out, n)
}

/// The names `struct NAME {` defines in `text`, which `Reader` read.
fn defined(text: &str) -> Vec<String> {
    let mut out: Vec<String> = text
        .lines()
        .filter_map(|l| l.strip_prefix("struct "))
        .filter_map(|l| l.split_once(" {").map(|(n, _)| n))
        .filter(|n| n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_'))
        .map(str::to_owned)
        .collect();
    out.sort();
    out.dedup();
    out
}

#[test]
fn every_type_the_editor_lays_out_is_where_the_c_compiler_puts_it() {
    let Some(cc) = c_compiler() else {
        eprintln!("skipping: no C compiler available");
        return;
    };
    let root = std::env::temp_dir().join(format!("dz_sizes_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let mut checked = 0;
    let mut failures = Vec::new();
    for program in PROGRAMS {
        let dir = root.join(program);
        copy_dir(&repo_root().join("tests/run").join(program), &dir);
        let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("c").arg(&dir).output().unwrap();
        if !out.status.success() {
            // `cppinterop` needs libclang, which a machine may not have.
            eprintln!("{program}: not generated\n{}", String::from_utf8_lossy(&out.stderr));
            continue;
        }
        let c_dir = dir.join("build/c");
        let header = std::fs::read_to_string(c_dir.join("dz_rt.h")).unwrap_or_default();
        let mut files: Vec<PathBuf> = std::fs::read_dir(&c_dir)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|e| e == "c"))
            .collect();
        files.sort();
        // The runtime's files define its own types, behind the preprocessor's branches.
        files.retain(|f| !f.file_name().is_some_and(|n| n.to_string_lossy().starts_with("dz_")));
        for file in files {
            let text = std::fs::read_to_string(&file).unwrap();
            // A file that needs a library's headers on the path is not this test's to build.
            if !compiles(&cc, &file, &c_dir).0 {
                continue;
            }
            let mut reader = Reader::new(Target::host());
            reader.read(&header);
            reader.read(&text);
            let (checks, n) = asserts(&reader, &defined(&text));
            let probe = file.with_extension("sizes.c");
            std::fs::write(&probe, format!("{text}{checks}")).unwrap();
            let (ok, said) = compiles(&cc, &probe, &c_dir);
            if !ok {
                failures.push(format!("{program}/{}:\n{said}", file.display()));
            }
            checked += n;
            eprintln!("{program}/{}: {n} types", file.file_name().unwrap().to_string_lossy());
        }
    }
    assert!(failures.is_empty(), "the layouts disagree with {cc}:\n{}", failures.join("\n"));
    // A reader that lays out nothing would pass; the corpus has hundreds of types.
    assert!(checked > 200, "only {checked} types were laid out");
    let _ = std::fs::remove_dir_all(&root);
}
