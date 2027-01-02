//! A sum that does not fit its type stops a debug build and wraps in a release one, unless the
//! manifest says `check_overflow` (spec §5.1, D-0063, T-1640): each sum of each integer type at its
//! ends, in each kind of build. The program is `tests/run/overflow`.

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

mod tcc;

/// The integer types, each with how many bits it has and whether it has a sign.
const TYPES: [(&str, u32, bool); 10] = [
    ("i8", 8, true),
    ("i16", 16, true),
    ("i32", 32, true),
    ("i64", 64, true),
    ("isize", 64, true),
    ("u8", 8, false),
    ("u16", 16, false),
    ("u32", 32, false),
    ("u64", 64, false),
    ("usize", 64, false),
];

fn ends((_, bits, signed): (&str, u32, bool)) -> (i128, i128) {
    match signed {
        true => (-(1 << (bits - 1)), (1 << (bits - 1)) - 1),
        false => (0, (1 << bits) - 1),
    }
}

/// Each sum the program is asked for by a type and a name: what it says where it stops, and what it
/// prints where it wraps.
fn sums() -> Vec<([String; 2], String, String)> {
    let mut all = Vec::new();
    for of in TYPES {
        let (name, bits, signed) = of;
        let (min, max) = ends(of);
        let mut add = |what: &str, said: String, v: i128| {
            let wrapped = min + (v - min).rem_euclid(1 << bits);
            let said = format!("panic: {said} does not fit in `{name}`");
            all.push(([name.to_owned(), what.to_owned()], said, wrapped.to_string()));
        };
        for to in ["add", "add_to"] {
            add(to, format!("{max} + 1"), max + 1);
        }
        for to in ["sub", "sub_from"] {
            add(to, format!("{min} - 1"), min - 1);
        }
        for to in ["mul", "mul_by", "generic"] {
            add(to, format!("{max} * 2"), max * 2);
        }
        if signed {
            add("neg", format!("`-` of {min}"), -min);
            for to in ["div", "div_by"] {
                add(to, format!("{min} / -1"), -min);
            }
        }
    }
    all
}

fn project(name: &str, build: &str) -> PathBuf {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/overflow");
    let dir = std::env::temp_dir().join(format!("dz_overflow_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::copy(from.join("src/main.dz"), dir.join("src/main.dz")).unwrap();
    let manifest = std::fs::read_to_string(from.join("dazzle.toml")).unwrap().replace("\r\n", "\n");
    assert!(manifest.contains("[build]\n"), "{manifest}");
    let manifest = manifest.replacen("[build]\n", &format!("[build]\n{build}"), 1);
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    dir
}

/// The program built with `args`, or `None` where there is no C compiler.
fn built(dir: &Path, args: &[&str]) -> Option<PathBuf> {
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    if !["cc", "clang", "gcc"].into_iter().any(runs) && std::env::var_os("DZ_CC").is_none() {
        eprintln!("skipping: no C compiler available");
        return None;
    }
    let mut dz = Command::new(env!("CARGO_BIN_EXE_dz"));
    dz.arg("build").args(args).current_dir(dir).env_remove("DZ_CFLAGS");
    let out = dz.output().expect("run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    Some(dir.join("build/c/bin").join(format!("overflow{}", std::env::consts::EXE_SUFFIX)))
}

fn said(out: &Output) -> (String, String) {
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    (text(&out.stdout), text(&out.stderr))
}

/// Runs the program for each sum, and holds it to stop there, or to print the wrap.
fn hold(program: &Path, stops: bool) {
    for (args, stop, wrap) in sums() {
        let out = Command::new(program).args(&args).output().expect("the program starts");
        let (printed, error) = said(&out);
        if stops {
            assert!(!out.status.success(), "{args:?} printed {printed}");
            assert_eq!(error.lines().next(), Some(stop.as_str()), "{args:?}");
            assert!(error.contains("main.dz:"), "{args:?}: {error}");
        } else {
            assert!(out.status.success(), "{args:?}: {error}");
            assert_eq!(printed.trim(), wrap, "{args:?}");
        }
    }
    let of_a_game = [
        ("damage", "20 - 25 does not fit in `u8`", Some("251")),
        // An index out of bounds stops in both, and nothing outside the list is read.
        ("index", "0 - 1 does not fit in `usize`", None),
        ("parallel", "10 - 25 does not fit in `u8`", Some("241")),
        ("thread", "2147483647 + 1 does not fit in `i32`", Some("-2147483646")),
    ];
    for (what, stop, wrap) in of_a_game {
        let out = Command::new(program).args(["game", what]).output().expect("the program starts");
        let (printed, error) = said(&out);
        match wrap {
            Some(wrap) if !stops => {
                assert!(out.status.success(), "{what}: {error}");
                assert_eq!(printed.trim(), wrap, "{what}");
            }
            _ => {
                let past = format!("index {} is out of bounds for a List of length 1", usize::MAX);
                let stop = if stops { stop } else { &past };
                assert!(!out.status.success(), "{what} printed {printed}");
                assert!(error.starts_with(&format!("panic: {stop}\n")), "{what}: {error}");
            }
        }
        if stops {
            assert!(error.contains("  `wrapping_"), "{what}: {error}");
        }
    }
}

/// The sums of `tests/run/overflow_engine`, by the module whose code each is: what a macro of the
/// library's makes is the game's, whose function invokes it.
const OF_THE_GAME: [&str; 3] = ["own", "own_generic", "macro"];
const OF_THE_ENGINE: [&str; 6] = ["function", "inline", "generic", "closure", "field", "parameter"];

/// A game and its library, `check_overflow` in neither manifest yet.
struct Engine(PathBuf);

impl Engine {
    fn new(name: &str) -> Engine {
        let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/overflow_engine");
        let dir = std::env::temp_dir().join(format!("dz_overflow_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        for file in ["dazzle.toml", "src/main.dz", "engine/dazzle.toml", "engine/src/engine.dz"] {
            let to = dir.join(file);
            std::fs::create_dir_all(to.parent().unwrap()).unwrap();
            std::fs::copy(from.join(file), to).unwrap();
        }
        Engine(dir)
    }

    /// What each manifest's `[build]` says of it, if anything.
    fn says(&self, game: &str, engine: &str) {
        for (file, line) in [("dazzle.toml", game), ("engine/dazzle.toml", engine)] {
            let path = self.0.join(file);
            let text = std::fs::read_to_string(&path).unwrap();
            let kept = text.lines().filter(|l| !l.starts_with("check_overflow"));
            let text = kept.collect::<Vec<_>>().join("\n") + "\n";
            assert!(text.contains("[build]\n"), "{text}");
            std::fs::write(path, text.replace("[build]\n", &format!("[build]\n{line}"))).unwrap();
        }
    }

    /// Builds it, and holds each sum to stop where its module's `stops` is true.
    fn hold(&self, args: &[&str], stops: (bool, bool)) -> Option<()> {
        let program = built(&self.0, args)?
            .with_file_name(format!("overflow_engine{}", std::env::consts::EXE_SUFFIX));
        for (sums, stops) in [(&OF_THE_GAME[..], stops.0), (&OF_THE_ENGINE[..], stops.1)] {
            for sum in sums {
                let out = Command::new(&program).arg(sum).output().expect("the program starts");
                let (printed, error) = said(&out);
                assert_eq!(!out.status.success(), stops, "{args:?} {sum}: {printed}{error}");
                if stops {
                    let panic = "panic: 250 + 10 does not fit in `u8`\n";
                    assert!(error.starts_with(panic), "{args:?} {sum}: {error}");
                } else {
                    assert_eq!(printed.trim(), "4", "{args:?} {sum}");
                }
            }
        }
        Some(())
    }
}

impl Drop for Engine {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

const ON: &str = "check_overflow = true\n";
const OFF: &str = "check_overflow = false\n";

/// A debug build stops in every module, the library one for 0.6 here, and `false` turns nothing
/// off.
#[test]
fn a_debug_build_stops_in_a_library_too() {
    let engine = Engine::new("engine_debug");
    for backend in ["c", "cranelift"] {
        if backend == "cranelift" && tcc::no_linker() {
            return;
        }
        engine.says("", "");
        let Some(()) = engine.hold(&["--backend", backend], (true, true)) else { return };
        engine.says(OFF, OFF);
        engine.hold(&["--backend", backend], (true, true));
    }
}

/// In a release build a sum is checked where the program says so, which is for everything, or the
/// module whose code it is. Each is built over the last, which keeps the pieces that nothing
/// changed.
#[test]
fn a_release_build_stops_in_the_module_that_says_so() {
    let engine = Engine::new("engine_release");
    for (game, library, stops) in [
        ("", "", (false, false)),
        ("", ON, (false, true)),
        (OFF, ON, (false, true)),
        ("", "", (false, false)),
        (ON, "", (true, true)),
        (ON, OFF, (true, true)),
        (OFF, OFF, (false, false)),
    ] {
        engine.says(game, library);
        let Some(()) = engine.hold(&["--release"], stops) else { return };
    }
}

#[test]
fn a_debug_build_stops_at_a_sum_that_does_not_fit() {
    let dir = project("debug", "");
    let Some(program) = built(&dir, &[]) else { return };
    hold(&program, true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_debug_build_through_c_stops_there_too() {
    let dir = project("debug_c", "");
    let Some(program) = built(&dir, &["--backend", "c"]) else { return };
    hold(&program, true);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_release_build_wraps() {
    let dir = project("release", "");
    let Some(program) = built(&dir, &["--release"]) else { return };
    hold(&program, false);
    let c = std::fs::read_to_string(dir.join("build/c/overflow.c")).unwrap();
    let checked = ["dz_sum_", "dz_diff_", "dz_prod_", "dz_quot_", "dz_neg_"];
    assert!(checked.iter().all(|f| !c.contains(f)), "a release build's C has no check in it");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_release_build_stops_where_the_manifest_says_so() {
    let dir = project("release_checked", "check_overflow = true\n");
    let Some(program) = built(&dir, &["--release"]) else { return };
    hold(&program, true);
    let _ = std::fs::remove_dir_all(&dir);
}
