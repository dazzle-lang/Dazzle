//! Deeply nested expressions (T-0270): every phase walks an expression by recursion, and a
//! debug build's frames are large, so a chain of twenty additions once overflowed the main
//! thread's 1 MiB stack on Windows and took the process down — the editor's analysis with
//! it. `dz` now runs on a thread with a stack of its own, and these drive the real binary,
//! a debug build in `cargo test`, through checking and C++ emission.
//!
//! No C++ compiler is needed: `dz cpp` stops at the generated files.

use std::path::PathBuf;
use std::process::Command;

fn project(name: &str, body: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_deep_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"deep\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        format!("fn s(x: i32) -> i32 {{\n    return {body}\n}}\n\nfn main() {{\n    println!(\"{{}}\", s(1))\n}}\n"),
    )
    .unwrap();
    dir
}

fn dz(args: &[&str], dir: &PathBuf) {
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).args(args).arg(dir).output().unwrap();
    assert!(
        out.status.success(),
        "dz {} failed ({:?})\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        out.status,
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
}

#[test]
fn a_chain_of_two_hundred_additions_checks_and_emits() {
    let dir = project("chain", &vec!["x"; 200].join(" + "));
    dz(&["check"], &dir);
    dz(&["cpp"], &dir);
}

#[test]
fn an_expression_nested_two_hundred_deep_checks_and_emits() {
    // `x + (x + (x + …))`: nested on the right, so the parser recurses too.
    let body = format!("{}x{}", "x + (".repeat(200), ")".repeat(200));
    let dir = project("nested", &body);
    dz(&["check"], &dir);
    dz(&["cpp"], &dir);
}
