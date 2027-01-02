//! Deeply nested expressions (T-0270): every phase walks an expression by recursion, and a
//! debug build's frames are large, so a chain of twenty additions once overflowed the main
//! thread's 1 MiB stack on Windows and took the process down — the editor's analysis with
//! it. `dz` now runs on a thread with a stack of its own, and these drive the real binary,
//! a debug build in `cargo test`, through checking and C emission.
//!
//! Those need no C compiler: `dz c` stops at the generated files. The long programs below them are
//! built and run (T-0820), since what stopped them was the C compiler: clang at 256 brackets in
//! one another, MSVC at 128 blocks.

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
        format!("fn s(x: i32) -> i32 {{\n    return {body}\n}}\n\non start() {{\n    println!(\"{{}}\", s(1))\n}}\n"),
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
    dz(&["c"], &dir);
}

#[test]
fn an_expression_nested_two_hundred_deep_checks_and_emits() {
    // `x + (x + (x + …))`: nested on the right, so the parser recurses too.
    let body = format!("{}x{}", "x + (".repeat(200), ")".repeat(200));
    let dir = project("nested", &body);
    dz(&["check"], &dir);
    dz(&["c"], &dir);
}

/// A project of `main.dz` alone, built and run with the C compiler `DZ_CC` names, or the one `dz`
/// picks: what it prints.
fn prints(name: &str, main: &str) -> String {
    let dir = project(name, "x");
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("run").arg(&dir).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{name} failed ({:?}):\n{said}", out.status);
    assert!(!said.contains("warning"), "{name}: {said}");
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n")
}

/// `if … else if … else …`, `steps` long.
fn chain(steps: usize, cond: impl Fn(usize) -> String, last: &str) -> String {
    let step = |n| format!("if {} {{\n        r = {n}\n    }} else ", cond(n));
    (0..steps).map(step).collect::<String>() + "{\n        r = " + last + "\n    }"
}

#[test]
fn long_sums_build() {
    let sum = |ty: &str, n: usize| {
        format!("fn s(x: {ty}) -> {ty} {{\n    return {}\n}}\n", vec!["x"; n].join(" + "))
    };
    for (ty, given, answer) in [
        ("i32", "1", "1000"),
        ("u16", "65", "65000"),
        ("i64", "-2", "-2000"),
        ("f64", "0.5", "500"),
    ] {
        let main =
            sum(ty, 1000) + &format!("on start() {{\n    println!(\"{{}}\", s({given}))\n}}\n");
        assert_eq!(prints(&format!("sum_{ty}"), &main).trim(), answer);
    }
    let any = (0..500).map(|n| format!("x == {}", n * 2)).collect::<Vec<_>>().join(" || ");
    let main = format!(
        "fn s(x: i32) -> bool {{\n    return {any}\n}}\non start() {{\n    println!(\"{{}} {{}}\", s(998), s(999))\n}}\n"
    );
    assert_eq!(prints("any", &main).trim(), "true false");
}

#[test]
fn a_long_chain_of_else_ifs_builds() {
    let body = chain(400, |n| format!("x == {n}"), "-1");
    let main = format!(
        "fn s(x: i32) -> i32 {{\n    let mut r = 0\n    {body}\n    return r\n}}\non start() {{\n    println!(\"{{}} {{}} {{}}\", s(0), s(377), s(400))\n}}\n"
    );
    assert_eq!(prints("elses", &main).trim(), "0 377 -1");
}

/// Each condition makes a value, dropped once the chain is done, whichever branch ran: the last
/// made goes first, and none that was not made goes at all.
#[test]
fn a_long_chain_drops_what_each_condition_made() {
    let body = chain(200, |n| format!("made({n}) != none && x == {n}"), "-1");
    let main = format!(
        "struct Loud {{\n    pub id: i32\n}}\n\nimpl Drop for Loud {{\n    fn drop(&mut self) {{\n        print!(\"{{}} \", id)\n    }}\n}}\n\nfn made(n: i32) -> Loud? {{\n    return Loud{{ id: n }}\n}}\n\nfn s(x: i32) -> i32 {{\n    let mut r = 0\n    {body}\n    return r\n}}\n\non start() {{\n    for x in [0, 150, 200] {{\n        println!(\"= {{}}\", s(x))\n    }}\n}}\n"
    );
    let ran = |last: i32, r: i32| {
        (0..=last).rev().map(|n| format!("{n} ")).collect::<String>() + &format!("= {r}\n")
    };
    assert_eq!(prints("drops", &main), ran(0, 0) + &ran(150, 150) + &ran(199, -1));
}

#[test]
fn a_text_switch_of_four_hundred_cases_builds() {
    let cases: String = (0..400).map(|n| format!("        case \"k{n}\" {{ {n} }}\n")).collect();
    let main = format!(
        "fn s(x: &str) -> i32 {{\n    return switch x {{\n{cases}        default {{ -1 }}\n    }}\n}}\non start() {{\n    println!(\"{{}} {{}} {{}}\", s(\"k0\"), s(\"k377\"), s(\"none\"))\n}}\n"
    );
    assert_eq!(prints("text", &main).trim(), "0 377 -1");
}

/// Nested tens of thousands deep, a source once overflowed the parser's stack and took `dz` down,
/// and the editor's analysis with it (T-0973). It is one error, at the place that is too deep, and
/// what is after it is read as usual.
#[test]
fn a_source_nested_far_too_deep_is_one_error() {
    const N: usize = 40_000;
    let deep = |open: &str, middle: &str, close: &str| {
        format!("{}{middle}{}", open.repeat(N), close.repeat(N))
    };
    let sources = [
        ("parens", format!("    let x = {}\n", deep("(", "1", ")"))),
        ("arrays", format!("    let x = {}\n", deep("[", "1", "]"))),
        ("calls", format!("    let x = {}\n", deep("f(", "1", ")"))),
        ("blocks", format!("    {}\n", deep("{ ", "", " }"))),
        ("ifs", format!("    {}\n", deep("if true { ", "", " }"))),
        ("signs", format!("    let x = {}1\n", "!".repeat(N))),
        ("types", format!("    let x: {} = 1\n", deep("Box<", "i32", "> "))),
        ("pointers", format!("    let x: {}i32 = 1\n", "^ ".repeat(N))),
    ];
    for (name, body) in sources {
        let dir = project(&format!("too_{name}"), "x");
        let main = format!("on start() {{\n{body}    let mut = 5\n}}\n");
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_dz")).arg("check").arg(&dir).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert_eq!(out.status.code(), Some(1), "{name}: {:?}", out.status);
        let codes: Vec<&str> =
            said.lines().filter_map(|l| l.strip_prefix("error[")?.split(']').next()).collect();
        assert_eq!(codes[0], "DZ0225", "{name}: {codes:?}");
        assert_eq!(codes.len(), 2, "{name}, and the mistake after it: {codes:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// As deep as the parser reads is as deep as the phases after it can walk.
#[test]
fn what_the_parser_takes_the_rest_can_walk() {
    let dir = project("deepest", &format!("{}x{}", "(".repeat(900), ")".repeat(900)));
    dz(&["c"], &dir);
    let _ = std::fs::remove_dir_all(&dir);
    let dir = project("right", &format!("{}x{}", "x + (".repeat(450), ")".repeat(450)));
    dz(&["c"], &dir);
    let _ = std::fs::remove_dir_all(&dir);
}
