//! The gdb pretty-printers the VS Code extension loads, `editors/vscode/dazzle_gdb.py`
//! (T-0657), against a debug build: a `String` as its text, short and long, a `List` as its
//! elements, an optional as its value or `none`, a slice and a `&str`. Skipped where there is
//! no gdb, which is most of CI: the printers read the C's layout, so this is what holds them
//! to it when `std`'s `String` or a container's fields change.

use std::path::PathBuf;
use std::process::Command;

const PROGRAM: &str = r#"fn show(n: usize) {
    println!("{}", n)
}

on start() {
    let short = String("hi there")
    let long = String("a text longer than fifteen bytes, kept apart")
    let mut xs = List<i32>()
    xs.push(3)
    xs.push(5)
    let mut names = List<String>()
    names.push(String("ann"))
    let some: i32? = 7
    let empty: i32? = none
    let view: &str = "a view"
    let part: &[]i32 = xs.as_slice()
    show(short.byte_len() + long.byte_len() + xs.len() + names.len() + view.len() + part.len())
    println!("{} {}", some or 0, empty or 0)
}
"#;

#[test]
fn gdb_shows_dazzle_values_as_their_values() {
    if !cfg!(target_os = "linux") || Command::new("gdb").arg("--version").output().is_err() {
        eprintln!("skipping: no gdb");
        return;
    }
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("dz_gdb_printers_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), PROGRAM).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_dz")).arg("build").arg(&dir).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let script = root.join("editors/vscode/dazzle_gdb.py");
    let mut gdb = Command::new("gdb");
    gdb.args(["-batch", "-nx", "-ex", &format!("source {}", script.display())]);
    // Near the top of `main` a breakpoint stopped before the lines above it had run, what the
    // function begins with being counted as the lines after its head (T-0858).
    gdb.args(["-ex", "break main.dz:10", "-ex", "run", "-ex", "print xs"]);
    // The line of the `show(…)` call, after every value is made.
    gdb.args(["-ex", "break main.dz:17", "-ex", "continue"]);
    // The C adds `_` to a name C or the runtime keeps for itself (`short`, `long`).
    let shown = ["short_", "long_", "xs", "names", "some", "empty", "view", "part"];
    for name in shown {
        gdb.args(["-ex", &format!("print {name}")]);
    }
    let out = gdb.arg(dir.join("build/c/bin/app")).output().unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let printed: Vec<&str> = text
        .lines()
        .filter_map(|l| l.split_once(" = ").filter(|(k, _)| k.starts_with('$')))
        .map(|(_, v)| v)
        .collect();
    assert_eq!(
        printed,
        [
            "List of 1 = {3}",
            "\"hi there\"",
            "\"a text longer than fifteen bytes, kept apart\"",
            "List of 2 = {3, 5}",
            "List of 1 = {\"ann\"}",
            "7",
            "none",
            "\"a view\"",
            "slice of 2 = {3, 5}",
        ],
        "{text}\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let _ = std::fs::remove_dir_all(&dir);
}
