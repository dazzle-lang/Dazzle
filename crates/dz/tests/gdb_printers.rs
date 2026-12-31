//! A debug build in gdb, through C and through Cranelift (T-1063): where a breakpoint stops, the
//! variables there are at a line, and the pretty-printers the VS Code extension loads,
//! `editors/vscode/dazzle_gdb.py` (T-0657): a `String` as its text, short and long, a `List` as
//! its elements, an optional as its value or `none`, a slice and a `&str`. The printers read the C's
//! layout, so this is what holds them to it when `std`'s `String` or a container's fields change.
//! Skipped where there is no gdb.

use std::path::PathBuf;
use std::process::Command;

mod tcc;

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

/// Whether there is a gdb here, and `backend` makes programs it reads.
fn gdb_reads(backend: &str) -> bool {
    let made = match backend {
        "cranelift" => cfg!(feature = "cranelift") && !tcc::no_linker(),
        _ => cfg!(target_os = "linux"),
    };
    let there = made && Command::new("gdb").arg("--version").output().is_ok();
    if !there {
        eprintln!("skipping: no gdb, or no program made with `--backend {backend}` for it");
    }
    there
}

/// What gdb says as it does each of `asked` with `program`, built by `backend`.
fn gdb(name: &str, backend: &str, program: &str, asked: &[&str]) -> String {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let dir = std::env::temp_dir().join(format!("dz_gdb_{name}_{backend}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), program).unwrap();
    let built = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(["build", "--backend", backend])
        .arg(&dir)
        .output()
        .unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));

    let script = root.join("editors/vscode/dazzle_gdb.py").display().to_string().replace('\\', "/");
    // In files: some `gdb.exe`s are a small program that starts another and forgets the quotes round an
    // argument with a space in it. One for each, as a mistake, which some ask for, ends its file.
    let mut gdb = Command::new("gdb");
    gdb.args(["-batch", "-nx"]);
    for (i, a) in
        std::iter::once(&*format!("source {script}")).chain(asked.iter().copied()).enumerate()
    {
        let file = dir.join(format!("{i}.gdb"));
        std::fs::write(&file, format!("{a}\n")).unwrap();
        gdb.arg("-x").arg(file);
    }
    let out = gdb
        .arg(dir.join(format!("build/c/bin/app{}", std::env::consts::EXE_SUFFIX)))
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let said = [out.stdout, b"\n".to_vec(), out.stderr].concat();
    String::from_utf8_lossy(&said).replace("\r\n", "\n")
}

/// The values it printed.
fn printed(text: &str) -> Vec<&str> {
    text.lines()
        .filter_map(|l| l.split_once(" = ").filter(|(k, _)| k.starts_with('$')))
        .map(|(_, v)| v)
        .collect()
}

#[test]
fn gdb_shows_dazzle_values_as_their_values() {
    let asked = [
        // Near the top of `main` a breakpoint stopped before the lines above it had run, what the
        // function begins with being counted as the lines after its head (T-0858).
        "break main.dz:10",
        "run",
        "print xs",
        // The line of the `show(…)` call, after every value is made.
        "break main.dz:17",
        "continue",
        // The C adds `_` to a name C or the runtime keeps for itself (`short`, `long`).
        "print short_",
        "print long_",
        "print xs",
        "print names",
        "print some",
        "print empty",
        "print view",
        "print part",
    ];
    let want = [
        "List of 1 = {3}",
        "\"hi there\"",
        "\"a text longer than fifteen bytes, kept apart\"",
        "List of 2 = {3, 5}",
        "List of 1 = {\"ann\"}",
        "7",
        "none",
        "\"a view\"",
        "slice of 2 = {3, 5}",
    ];
    for backend in ["c", "cranelift"] {
        if gdb_reads(backend) {
            let text = gdb("printers", backend, PROGRAM, &asked);
            assert_eq!(printed(&text), want, "{backend}: {text}");
        }
    }
}

const SCOPES: &str = r#"struct Point {
    pub x: i32
    pub y: f64
    pub on: bool
}

static COUNT: i32 = 40

#[main_thread]
fn add(a: i32, p: &Point, big: [4]i64) -> i64 {
    let mut sum = a as i64
    for i in 0..4 {
        let part = big[i] * 2
        sum += part
    }
    COUNT += 2
    if p.on {
        let sum = p.y
        println!("{}", sum)
    }
    return sum
}

on start() {
    let p = Point{ x: 3, y: 9.5, on: true }
    println!("{}", add(p.x, &p, [10, 20, 30, 40]))
}
"#;

/// A breakpoint on a function stops once its parameters are what they were given; a variable is
/// known from its own line to the end of its block, the inner of two with a name first; and a
/// caller is at the line of its call, with its own.
#[test]
fn gdb_shows_the_variables_there_are_at_a_line() {
    if !gdb_reads("cranelift") {
        return;
    }
    let text = gdb(
        "scopes",
        "cranelift",
        SCOPES,
        &[
            "break app::add",
            "run",
            "print a",
            "print *p",
            "print big",
            "break main.dz:14",
            "continue",
            "print part",
            "print sum",
            "continue",
            "print part",
            "print sum",
            "info locals",
            "clear main.dz:14",
            "break main.dz:19",
            "continue",
            "print sum",
            "print part",
            "print app__COUNT",
            "break main.dz:21",
            "continue",
            "print sum",
            "backtrace",
            "up",
            "print p",
        ],
    );
    let want = [
        "3",
        "{x = 3, y = 9.5, on = true}",
        "{v = {10, 20, 30, 40}}",
        "20",
        "3",
        "40",
        "23",
        "9.5",
        "42",
        "203",
        "{x = 3, y = 9.5, on = true}",
    ];
    assert_eq!(printed(&text), want, "{text}");
    // By the names the program has, with none of the compiler's among them.
    let locals = |l: &&str| l.starts_with(|c: char| c.is_alphabetic()) && l.contains(" = ");
    let locals: Vec<&str> = text.lines().filter(locals).collect();
    assert_eq!(locals, ["part = 40", "i = 1", "sum = 23"], "{text}");
    // `part` after its block is no variable, and the calls are of the program's own lines.
    assert!(text.contains("No symbol \"part\" in current context."), "{text}");
    assert!(text.contains("#0  app::add (a=3, "), "{text}");
    assert!(text.contains(" in app::on start () at "), "{text}");
    assert!(text.contains("src/main.dz:26\n"), "{text}");
}
