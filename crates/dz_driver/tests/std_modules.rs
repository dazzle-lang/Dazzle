//! The modules inside `std` (spec §14.4, D-0283): `io::flush` where a manifest opens `std`,
//! `std::io::flush` where it does not, and what of the program's own is named before them.

use std::path::{Path, PathBuf};

/// A program of `files`, whose manifest's `[dependencies]` are `deps`.
fn program(name: &str, deps: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_std_modules_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let toml = format!(
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n{deps}\n"
    );
    for (path, text) in [("dazzle.toml", &*toml)].iter().chain(files) {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

/// The codes of its errors and warnings, and all that is said of them.
fn told(dir: &Path) -> (Vec<&'static str>, String) {
    let a = dz_driver::analyse(dir);
    let codes = a.diags.iter().filter_map(|d| d.code).collect();
    let text = dz_diag::render_to_string(&a.map, &a.diags);
    std::fs::remove_dir_all(dir).ok();
    (codes, text)
}

#[track_caller]
fn checks(dir: &Path) {
    let (codes, text) = told(dir);
    assert!(codes.is_empty(), "{text}");
}

const OPEN: &str = "std = { open = true }";

#[test]
fn it_is_reached_by_its_name_and_through_std_where_that_is_closed() {
    let open = "on start() {\n    let line = io::read_line() or return\n    io::flush()\n    \
                std::io::flush()\n    println!(\"{}\", line)\n}\n";
    checks(&program("open", OPEN, &[("src/main.dz", open)]));
    let closed = "on start() {\n    let line = std::io::read_line() or return\n    \
                  println!(\"{}\", line)\n}\n";
    checks(&program("closed", "std = {}", &[("src/main.dz", closed)]));
    let named = "import std::io::{ flush }\n\non start() {\n    flush()\n}\n";
    checks(&program("named", "std = {}", &[("src/main.dz", named)]));
}

/// A build carries the parts of `std` its program names, and what those need (T-1614): each of them
/// stands without the others.
#[test]
fn a_build_is_without_the_parts_the_program_does_not_name() {
    let without = |name: &str, body: &str| {
        let main = format!("on start() !-> void {{\n{body}}}\n");
        let dir = program(name, OPEN, &[("src/main.dz", &main)]);
        let options = dz_driver::BuildOptions { trim_std: true, ..Default::default() };
        let a = dz_driver::analyse_for(&dir, &|_| None, dz_driver::Mode::Build, &options);
        std::fs::remove_dir_all(&dir).ok();
        assert!(a.diags.is_empty(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
        a.ws.unwrap().std_unused
    };
    // A longer name has another's letters in it, and is not it, nor is a name of the program's own.
    let none = "    let audio_io_jsons = 1\n    let json = 2\n    println!(\"json {}\", audio_io_jsons + json)\n";
    assert_eq!(without("none", none), ["base64", "csv", "io", "json", "toml", "data", "hash"]);
    assert_eq!(
        without("io", "    io::flush()\n"),
        ["base64", "csv", "json", "toml", "data", "hash"]
    );
    let read = |of: &str| format!("    let _ = {of}::read<i32>(\"\") or return\n");
    assert_eq!(without("json", &read("json")), ["base64", "csv", "io", "toml", "hash"]);
    assert_eq!(without("toml", &read("toml")), ["base64", "csv", "io", "json", "hash"]);
    assert_eq!(without("csv", &read("csv")), ["base64", "io", "json", "toml", "hash"]);
    let kind = "    let k = DataKind::Text\n    println!(\"{}\", k == .Text)\n";
    assert_eq!(without("data", kind), ["base64", "csv", "io", "json", "toml", "hash"]);
    let text = "    println!(\"{}\", base64::encode(\"a\" as &[]u8))\n";
    assert_eq!(without("base64", text), ["csv", "io", "json", "toml", "data", "hash"]);
    let hash = "    println!(\"{}\", sha256(\"a\" as &[]u8))\n";
    assert_eq!(without("hash", hash), ["base64", "csv", "io", "json", "toml", "data"]);
}

/// A type, a dependency's key and a local, each of the program's own.
#[test]
fn the_programs_own_name_is_meant_before_it() {
    let own = "struct io {\n    n: i32\n    pub fn mine() -> i32 {\n        return 7\n    }\n}\n\n\
               on start() {\n    println!(\"{}\", io::mine())\n    std::io::flush()\n}\n";
    checks(&program("own", OPEN, &[("src/main.dz", own)]));
    let lib = "[module]\nname = \"io\"\nsources = [\"src/**/*.dz\"]\n";
    let files = [
        ("src/main.dz", "on start() {\n    println!(\"{}\", io::mine())\n}\n"),
        ("lib/dazzle.toml", lib),
        ("lib/src/lib.dz", "pub fn mine() -> i32 {\n    return 7\n}\n"),
    ];
    let deps = "std = { open = true }\nio = { path = \"lib\" }";
    checks(&program("key", deps, &files));
    let local = "on start() {\n    let io = 3\n    println!(\"{}\", io)\n    io::flush()\n}\n";
    checks(&program("local", OPEN, &[("src/main.dz", local)]));
}

/// What is said of a name that is not where it was written, one error to each.
#[test]
fn a_name_that_is_not_there_says_where_it_is() {
    let bad = "import std::io as t\n\non start() {\n    let a = io::readline()\n    \
               let b = read_line()\n    let c = io::input_read\n    let d: io = 3\n}\n";
    let (codes, text) = told(&program("bad", OPEN, &[("src/main.dz", bad)]));
    assert_eq!(codes, ["DZ0303", "DZ0305", "DZ0301", "DZ0304", "DZ0501"], "{text}");
    for help in ["did you mean `read_line`?", "write `io::read_line`", "`io` is a module and"] {
        assert!(text.contains(help), "`{help}` is missing:\n{text}");
    }
    let closed = "on start() {\n    let b = read_line()\n}\n";
    let (_, text) = told(&program("bad_closed", "std = {}", &[("src/main.dz", closed)]));
    assert!(text.contains("write `std::io::read_line`"), "{text}");
    let value = "on start() {\n    let a = io.read_line()\n}\n";
    let (codes, text) = told(&program("bad_value", OPEN, &[("src/main.dz", value)]));
    assert_eq!(codes, ["DZ0503"], "{text}");
    assert!(text.contains("written `io::name`"), "{text}");
    let moved = "on start() {\n    Process::flush()\n}\n";
    let (codes, text) = told(&program("moved", OPEN, &[("src/main.dz", moved)]));
    assert_eq!(codes, ["DZ0305"], "{text}");
    assert!(text.contains("it is `io::flush()` now"), "{text}");
}
