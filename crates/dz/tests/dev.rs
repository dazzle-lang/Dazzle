//! `dz dev`: a program runs, its source is changed, and the new code takes its place (T-1580).
//!
//! Each test runs the real `dz dev` on a copy of a project of `tests/dev`, whose every tick prints one
//! line, and asks for what it wants from a second process, as an agent does.

use std::collections::HashMap;
use std::io::{BufRead, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

mod tcc;

/// How long a line may take to come: the first has a whole build before it, on a busy machine.
const PATIENCE: Duration = Duration::from_secs(240);

struct Dev {
    dir: PathBuf,
    child: Child,
    said: Arc<Mutex<Vec<String>>>,
}

/// One tick's line: its words by name.
type Tick = HashMap<String, String>;

fn number(t: &Tick, name: &str) -> i64 {
    t[name].parse().unwrap_or_else(|_| panic!("{name} in {t:?}"))
}

fn copy(from: &Path, to: &Path) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap().flatten() {
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        if path.is_dir() {
            if entry.file_name() != "build" {
                copy(&path, &target);
            }
        } else {
            std::fs::copy(&path, &target).unwrap();
        }
    }
}

/// Whether these are `dev_cranelift.rs`'s, which has this file as a module of that name.
fn cranelift() -> bool {
    module_path!().ends_with("::cranelift")
}

fn no_compiler() -> bool {
    if cranelift() {
        return tcc::no_linker();
    }
    let runs = |cc: &str| matches!(Command::new(cc).arg("--version").output(), Ok(o) if o.status.success());
    let none = !["cc", "clang", "gcc"].into_iter().any(runs) && std::env::var_os("DZ_CC").is_none();
    if none {
        eprintln!("skipping: no C compiler available");
    }
    none
}

impl Dev {
    fn new(project: &str, name: &str, flags: &[&str]) -> Dev {
        Dev::start(project, name, &[Dev::backend(), flags].concat(), Stdio::null())
    }

    fn backend() -> &'static [&'static str] {
        if cranelift() {
            &["--backend", "cranelift"]
        } else {
            &["--backend", "c"]
        }
    }

    /// One whose keyboard is the test's.
    fn reading(project: &str, name: &str) -> Dev {
        Dev::start(project, name, Dev::backend(), Stdio::piped())
    }

    fn start(project: &str, name: &str, flags: &[&str], typed: Stdio) -> Dev {
        // A letter that is not English's: a user's own folder may have any.
        let dir = std::env::temp_dir().join(format!("dz_dév_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        copy(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/dev").join(project), &dir);
        let mut child = Command::new(env!("CARGO_BIN_EXE_dz"))
            .arg("dev")
            .arg(&dir)
            .args(flags)
            .stdin(typed)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("dz dev starts");
        let said = Arc::new(Mutex::new(Vec::new()));
        let out = child.stdout.take().unwrap();
        let err = child.stderr.take().unwrap();
        fn read(from: impl std::io::Read + Send + 'static, to: Arc<Mutex<Vec<String>>>) {
            std::thread::spawn(move || {
                for line in std::io::BufReader::new(from).lines().map_while(Result::ok) {
                    to.lock().unwrap().push(line);
                }
            });
        }
        read(out, said.clone());
        read(err, said.clone());
        Dev { dir, child, said }
    }

    fn edit(&self, changes: &[(&str, &str)]) {
        let path = self.dir.join("src/main.dz");
        let mut text = std::fs::read_to_string(&path).unwrap().replace("\r\n", "\n");
        for (from, to) in changes {
            assert!(text.contains(from), "`{from}` is not in the program");
            text = text.replace(from, to);
        }
        std::fs::write(&path, text).unwrap();
    }

    /// Asks from another process: whether that is good news, and what it answers.
    fn ask(&self, what: &str) -> (bool, String) {
        let out = Command::new(env!("CARGO_BIN_EXE_dz"))
            .args(["dev", what])
            .arg(&self.dir)
            .output()
            .expect("dz dev answers");
        let text = [out.stdout, out.stderr].concat();
        (out.status.success(), String::from_utf8_lossy(&text).into_owned())
    }

    fn all(&self) -> String {
        let said = self.said.lock().unwrap();
        said[said.len().saturating_sub(40)..].join("\n")
    }

    /// Waits for a line `good` takes, and gives the first.
    fn wait(&self, what: &str, good: impl Fn(&str) -> bool) -> String {
        let since = Instant::now();
        while since.elapsed() < PATIENCE {
            if let Some(l) = self.said.lock().unwrap().iter().find(|l| good(l)) {
                return l.clone();
            }
            // Nothing more comes then.
            if self.said.lock().unwrap().last().is_some_and(|l| l == "the program was not started")
            {
                break;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("never saw {what}; the last of what there is:\n{}", self.all());
    }

    /// The first tick of the code whose lines start with `version`.
    fn first(&self, version: &str) -> Tick {
        let line = self.wait(version, |l| {
            l.strip_prefix(version).is_some_and(|l| l.starts_with(" n=")) && l.contains(" greet=")
        });
        line.split(' ')
            .filter_map(|w| w.split_once('='))
            .map(|(a, b)| (a.to_owned(), b.to_owned()))
            .collect()
    }

    /// Asks for the new code, and checks that it says it is swapped.
    fn swap(&self) -> String {
        let (good, said) = self.ask("reload");
        assert!(good && said.contains("swapped in"), "{said}\n{}", self.all());
        said
    }

    /// Asks for code the state does not fit, and checks that it says so by `why`.
    fn again(&self, why: &str) {
        let (good, said) = self.ask("reload");
        assert!(good && said.contains("has started again") && said.contains(why), "{said}");
    }
}

impl Drop for Dev {
    fn drop(&mut self) {
        let _ = self.ask("stop");
        let _ = self.child.kill();
        let _ = self.child.wait();
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// What holds in every tick, whichever code it is of.
fn whole(t: &Tick) {
    let n = number(t, "n");
    assert_eq!(number(t, "ticks"), n, "a static: {t:?}");
    assert_eq!(number(t, "mine"), 100 + n, "a thread's own static: {t:?}");
    assert_eq!(number(t, "packet"), n, "a large one: {t:?}");
    assert_eq!(number(t, "items"), n, "a list: {t:?}");
    assert_eq!(number(t, "names"), 1, "a static `start` filled: {t:?}");
    assert_eq!(number(t, "sum"), 4950, "a `parallel for`: {t:?}");
    assert_eq!(number(t, "hp"), 77, "a `TypeMap`'s value by its type: {t:?}");
    assert_eq!(number(t, "opened"), 1, "the C library, opened once: {t:?}");
    assert_eq!(number(t, "level"), 1 + n, "a variable of the C library: {t:?}");
    assert_eq!(t["same"], "true", "a function in the state and by its name: {t:?}");
    assert_eq!(t["greet"], "made-by-v1", "text of the first code: {t:?}");
    let (got, beats) = (number(t, "got"), number(t, "beats"));
    assert!((beats - got).abs() < 100, "a thread's channel, and its static: {t:?}");
}

#[test]
fn new_code_takes_the_place_of_the_old_and_the_state_stays() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("swap", "swap", &[]);
    let one = dev.first("v1");
    whole(&one);
    assert_eq!((&*one["op"], &*one["area"], &*one["step"]), ("2", "9", "2001"));

    // A saved function, a virtual one, a function C was given, and a type before the others in
    // the type table.
    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("return x * 2", "return x * 40"),
        ("return self.side * self.side", "return self.side + 100"),
        ("return n + 1", "return n + 6"),
        ("struct Health {", "struct Fresh {\n    pub x: i32 = 5\n}\n\nstruct Health {"),
        (
            "    let mut parts = TypeMap()\n",
            "    let mut other = TypeMap()\n    other.insert(Fresh{})\n    let mut parts = TypeMap()\n",
        ),
    ]);
    dev.swap();
    let two = dev.first("v2");
    whole(&two);
    let n = number(&two, "n");
    assert!(n > 1, "it went on where it was: {two:?}");
    assert_eq!((&*two["op"], &*two["area"]), ("40", "103"), "{two:?}");
    assert_eq!(number(&two, "step"), 7000 + n, "{two:?}");

    // A C function not called before, a static more, and another first value of one there is.
    dev.edit(&[
        ("v2 n=", "v3 n="),
        ("c::device_step(1)", "c::device_later(c::device_step(1))"),
        ("static TICKS: i32 = 0", "static TICKS: i32 = 900\nstatic BY: i32 = 1"),
        ("TICKS += 1", "TICKS += BY"),
    ]);
    dev.swap();
    let three = dev.first("v3");
    whole(&three);
    let n = number(&three, "n");
    assert_eq!(number(&three, "step"), 7000 + n + n, "{three:?}");

    let (good, said) = dev.ask("reload");
    assert!(good && said.contains("nothing has changed"), "{said}");

    let (good, said) = dev.ask("stop");
    assert!(good && said.contains("stopped"), "{said}");
    dev.wait("the state's drop", |l| l == "dropped");
}

/// With no backend named it is Cranelift's, until the program is one that Cranelift cannot build: C
/// builds it from then on, and what runs goes on (T-1606).
#[test]
fn code_cranelift_refuses_is_built_through_c() {
    // Cranelift is what nobody names, where there is something to link it and no C compiler is named.
    let chosen =
        std::env::var_os("DZ_CC").is_none() && (cfg!(not(windows)) || tcc::tcc().is_some());
    if !cranelift() || !chosen {
        return;
    }
    let dev = Dev::start("swap", "refused", &[], Stdio::null());
    whole(&dev.first("v1"));
    assert!(dev.dir.join("build/dev/clif").is_dir(), "built by Cranelift");
    // Far more than any stack, in a function that is never called.
    let never = "fn never() -> i32 {\n    let mut many: [1500000000]u8\n    many[7] = 7\n    \
                 return many[7] as i32\n}\n\n";
    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("static TICKS: i32 = 0", &format!("{never}static TICKS: i32 = 0")),
        ("    TICKS += 1", "    if TICKS < 0 {\n        TICKS = never()\n    }\n    TICKS += 1"),
    ]);
    let (good, said) = dev.ask("reload");
    assert!(good, "{said}\n{}", dev.all());
    assert_eq!(said.matches("note: built through C").count(), 1, "{said}");
    assert!(said.contains("started again: it is built through C from here on"), "{said}");
    whole(&dev.first("v2"));
    dev.edit(&[("v2 n=", "v3 n=")]);
    dev.swap();
    whole(&dev.first("v3"));
}

#[test]
fn a_state_the_new_code_cannot_use_starts_again_and_says_why() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("swap", "types", &[]);
    whole(&dev.first("v1"));
    let from_the_start = |version: &str| {
        let t = dev.first(version);
        whole(&t);
        assert_eq!(number(&t, "n"), 1, "{t:?}");
    };

    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("    Calm\n    Angry", "    Angry\n    Quiet"),
        (".Calm", ".Quiet"),
    ]);
    dev.again("`Mood` no longer has `Calm`");
    from_the_start("v2");

    dev.edit(&[("v2 n=", "v3 n="), ("pub hp: i32 = 77", "pub hp: i64 = 77")]);
    dev.again("`Health` had `hp: i32`, which is now `hp: i64`");
    from_the_start("v3");

    dev.edit(&[
        ("v3 n=", "v4 n="),
        ("struct Square : Shape {", "struct Square : Shape {\n    pub more: i32 = 0\n"),
    ]);
    dev.again("`Square` now has `more: i32`");
    from_the_start("v4");

    // A change to the C library's source is one to what stays.
    let c = dev.dir.join("vendor/device.c");
    let text = std::fs::read_to_string(&c).unwrap();
    std::fs::write(&c, text.replace("* 1000 + steps", "* 3000 + steps")).unwrap();
    dev.again("C library");
}

/// The state's types change as it runs (T-1583): each value of one keeps the fields that are still there,
/// wherever it is.
#[test]
fn a_state_whose_types_changed_is_kept_field_by_field() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("kept", "kept", &[]);
    // `start` lets go of three more.
    let (units, early) = (36, 3);
    // And whether a function that is kept is the newest.
    let checks = units + 1;
    let right = |version: &str| {
        let t = dev.first(version);
        assert_eq!((number(&t, "good"), number(&t, "all")), (checks, checks), "{t:?}");
        let rest = (&*t["nobody"], &*t["pair"], &*t["shared"], &*t["greet"]);
        assert_eq!(rest, ("true", "9", "shared", "made-by-v1"), "{t:?}");
        (number(&t, "n"), t["more"].clone())
    };
    let gone = |n: usize| {
        let said = dev.said.lock().unwrap();
        assert_eq!(said.iter().filter(|l| l.starts_with("loud ")).count(), n);
    };
    right("v1");

    // In another place, with two fields more; an enum's variants in another order, and one more.
    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("    Calm\n    Angry\n    Lost", "    Lost\n    Tired\n    Angry\n    Calm"),
        (
            "    pub name:   String\n",
            "    pub speed: f64 = 1.5\n    pub notes: List<String> = [String(\"new\")]\n",
        ),
        ("    pub hp:     i32 = 1\n", "    pub hp:     i32 = 1\n    pub name:   String\n"),
        ("let more = boxed.hp", "let more = format!(\"{}{}\", s.pair.1.speed, boxed.notes[0])"),
    ]);
    let said = dev.swap();
    assert!(said.contains("`Unit.speed` is new and starts at its default"), "{said}");
    let (n, more) = right("v2");
    assert!(n > 1, "it went on where it was");
    assert_eq!(more, "1.5new");
    gone(early);

    // A field gone, which is dropped in each; a union's variants, and what one holds, in another order.
    dev.edit(&[
        ("v2 n=", "v3 n="),
        ("    pub gone:   Loud\n", ""),
        ("        gone: Loud{ id: id },\n", ""),
        (
            "    Fists {}\n    Bow { arrows: i32 }\n    Sword { name: String, edge: i64 }",
            "    Sword { edge: i64, name: String }\n    Spear { long: bool }\n    Fists {}\n    Bow { arrows: i32 }",
        ),
        ("        case Fists { false }", "        case Fists { false }\n        case Spear { false }"),
    ]);
    let said = dev.swap();
    assert!(said.contains("`Unit.gone` is gone"), "{said}");
    let (three, more) = right("v3");
    assert!(three > n);
    assert_eq!(more, "1.5new");
    gone(early + units as usize);

    // The state itself, and a field of another type, which starts again.
    dev.edit(&[
        ("v3 n=", "v4 n="),
        (
            "    pub greet:   String\n",
            "    pub moves:   List<i32> = [4, 5]\n    pub greet:   String\n",
        ),
        ("pub speed: f64 = 1.5", "pub speed: i32 = 8"),
        ("s.pair.1.speed, boxed.notes[0]", "s.pair.1.speed, s.moves[0]"),
        ("    s.acted += 1\n", "    s.acted += 1\n    s.moves[0] = 7\n"),
    ]);
    let said = dev.swap();
    assert!(
        said.contains("`Unit.speed` was `f64` and is `i32`, so it starts at its default"),
        "{said}"
    );
    assert!(said.contains("`State.moves` is new"), "{said}");
    let (four, more) = right("v4");
    assert!(four > three);
    assert_eq!(more, "87");

    // One with nothing to start at.
    dev.edit(&[
        ("v4 n=", "v5 n="),
        ("    pub speed: i32 = 8\n", "    pub speed: i32 = 8\n    pub team: i32\n"),
        ("return Unit{\n", "return Unit{\n        team: 3,\n"),
    ]);
    dev.again("`Unit` now has `team: i32`, which has no default to start at");
    assert_eq!(right("v5").0, 1);

    dev.ask("stop");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!dev.said.lock().unwrap().iter().any(|l| l.contains("leak")), "{}", dev.all());
}

/// A type that changes where an `Rc` shares its values, a ring of them, and where a static holds one
/// (T-1588): each value is moved once, and all who share it still do.
#[test]
fn what_is_shared_or_a_static_s_is_kept_where_its_type_changed() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("shared", "shared", &[]);
    let right = |version: &str| {
        let t = dev.first(version);
        let rest = (number(&t, "good"), number(&t, "shares"), &*t["greet"]);
        assert_eq!(rest, (26, 42, "made-by-v1"), "{t:?}");
        (number(&t, "n"), t["more"].clone())
    };
    let gone = || -> Vec<String> {
        let said = dev.said.lock().unwrap();
        let mut gone: Vec<String> =
            said.iter().filter(|l| l.starts_with("loud ")).cloned().collect();
        gone.sort();
        gone
    };
    right("v1");
    assert_eq!(gone(), ["loud 9 goes"]);

    // A static that is all constants has something to drop from now on, and is not made again.
    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("    pub gone: Loud\n", "    pub wide: f64 = 2.5\n    pub gone: Loud\n"),
        ("pub score: i32 = 5", "pub by: String = String(\"me\")\n    pub score: i32 = 5"),
        ("March { steps: i32 }", "March { steps: i32, fast: bool }"),
        (
            "s.n, good, shares, LOBBY.seen",
            "s.n, good, shares, format!(\"{}{}\", LOBBY.wide, BEST.by)",
        ),
    ]);
    let said = dev.swap();
    assert!(said.contains("`Room.wide` is new and starts at its default"), "{said}");
    let (n, more) = right("v2");
    assert!(n > 1);
    assert_eq!(more, "2.5me");
    assert_eq!(gone(), ["loud 9 goes"]);

    // What is gone goes once for each, however many share it; the static is all constants again.
    dev.edit(&[
        ("v2 n=", "v3 n="),
        ("    pub gone: Loud\n", ""),
        (", gone: Loud{ id: 100 }", ""),
        (", gone: Loud{ id: id }", ""),
        (", gone: Loud{ id: 50 }", ""),
        ("pub by: String = String(\"me\")\n", "\n"),
        ("LOBBY.wide, BEST.by", "LOBBY.wide, BEST.score > 5"),
    ]);
    dev.swap();
    let (three, more) = right("v3");
    assert!(three > n);
    assert_eq!(more, "2.5true");
    let all = ["loud 0 goes", "loud 1 goes", "loud 100 goes", "loud 2 goes", "loud 3 goes"];
    assert_eq!(gone(), [&all[..], &["loud 4 goes", "loud 50 goes", "loud 9 goes"]].concat());

    // And something to drop once more.
    dev.edit(&[
        ("v3 n=", "v4 n="),
        ("pub score: i32 = 5", "pub by: String = String(\"us\")\n    pub score: i32 = 5"),
        ("LOBBY.wide, BEST.score > 5", "LOBBY.wide, BEST.by"),
    ]);
    dev.swap();
    let (four, more) = right("v4");
    assert!(four > three);
    assert_eq!(more, "2.5us");

    // A variant that something is.
    dev.edit(&[
        ("v4 n=", "v5 n="),
        ("Go { to: Rc<Room> }", "Go { to: Rc<Room>, fast: bool }"),
        (".Go{ to:", ".Go{ fast: true, to:"),
    ]);
    dev.again("`Order.Go` now has `fast: bool`, which has no default to start at");
    assert_eq!(right("v5").0, 1);

    dev.ask("stop");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!dev.said.lock().unwrap().iter().any(|l| l.contains("leak")), "{}", dev.all());
}

/// What is shared with something `dz dev` does not find, and a static that something from before may use.
#[test]
fn what_cannot_be_moved_starts_the_program_again() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("held", "held", &[]);
    let mut version = 1;
    let mut sum = 5 + 4 + 3 + 1 + 2;
    let mut change = |changes: &[(&str, &str)], why: Option<&str>, more: i64| {
        let (was, now) = (format!("v{version} n="), format!("v{} n=", version + 1));
        dev.edit(&[&[(&*was, &*now)], changes].concat());
        match why {
            Some(why) => dev.again(why),
            None => drop(dev.swap()),
        }
        version += 1;
        sum += more;
        let t = dev.first(&format!("v{version}"));
        assert_eq!(number(&t, "sum"), sum, "{t:?}");
        assert_eq!(number(&t, "n") == 1, why.is_some(), "{t:?}");
    };
    dev.first("v1");
    let name = "    pub name: String = String(\"a\")\n";
    let add = |field: &str| format!("{name}    pub a: i32 = {field}\n");

    change(
        &[("    pub a: i32 = 1\n", &add("1"))],
        Some("an `Rc` shares one with what `dz dev` cannot find"),
        0,
    );
    change(
        &[("    pub a: i32 = 2\n", &add("2"))],
        Some("an `Rc` shares one as the `Room` that another type is based on"),
        0,
    );
    change(
        &[("    pub a: i32 = 3\n", &add("3"))],
        Some("the static `LOCKED` holds one, which other threads may be using"),
        0,
    );
    change(
        &[("    pub a: i32 = 4\n", &add("4"))],
        Some("the static `OWN` holds one for each thread"),
        0,
    );
    // The static alone is moved, and the function kept in the state reads it where it is now.
    change(
        &[("    pub a: i32 = 5\n", &add("5")), ("return SCORE.a\n", "return SCORE.a + 10\n")],
        None,
        10,
    );
    // The state keeps `first`, which is a value no more.
    change(
        &[("act: first,", "act: second,"), (&add("5"), "    pub a: i32 = 5\n    pub b: i32 = 0\n")],
        Some("the static `SCORE` holds one, which a function that was a value and is one no more may use"),
        -9,
    );
    // Away for a version, in which the state has its type changed, and back.
    change(
        &[
            ("static SCORE: Score = Score{}\n", ""),
            ("    pub b: i32 = 0\n", "    pub b: i32 = 0\n    pub c: i64 = 0\n"),
            ("#[main_thread]\nfn", "fn"),
            ("return SCORE.a + 10\n", "return 5\n"),
            ("return SCORE.a + 1\n", "return 6\n"),
        ],
        None,
        0,
    );
    change(
        &[
            ("static LOCKED", "static SCORE: Score = Score{}\nstatic LOCKED"),
            (
                "fn second() -> i32 {\n    return 6\n",
                "#[main_thread]\nfn second() -> i32 {\n    return SCORE.a + 1\n",
            ),
        ],
        Some("the static `SCORE` is back, and what it holds has changed"),
        0,
    );
    dev.ask("stop");
    std::thread::sleep(Duration::from_millis(300));
    assert!(!dev.said.lock().unwrap().iter().any(|l| l.contains("leak")), "{}", dev.all());
}

/// Memory made as one type and used as another, each of which happened: the new code was held
/// to the one before it alone, and to what the state reaches.
#[test]
fn what_an_earlier_version_or_a_thread_still_has_is_never_taken_for_another_type() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("types", "others", &[]);
    let right = |version: &str, area: i64| {
        let t = dev.first(version);
        assert_eq!((number(&t, "area"), number(&t, "found")), (area, 50), "{t:?}");
        assert_eq!(number(&t, "broken"), 0, "the thread's own value: {t:?}");
        number(&t, "n")
    };
    right("v1", 40);

    // The thread's type alone: nothing of the state's, so it is swapped, and the thread goes on
    // with its own code.
    dev.edit(&[
        ("v1 n=", "v2 n="),
        ("pub side: i32 = 7", "pub name: String = String(\"own\")\n    pub side: i32 = 7"),
        ("return self.side\n", "return self.side + self.name.len() as i32 - 3\n"),
    ]);
    dev.swap();
    assert!(right("v2", 40) > 1);
    std::thread::sleep(Duration::from_millis(100));

    // A type the state holds a value of is gone from the source, then back with a field more.
    let path = dev.dir.join("src/main.dz");
    let text = std::fs::read_to_string(&path).unwrap();
    let (from, to) = (text.find("// SQUARE").unwrap(), text.find("// END").unwrap());
    let square = text[from..to].to_owned();
    dev.edit(&[
        (&square, "// SQUARE\n"),
        ("v2 n=", "v3 n="),
        ("shape: Box<Square>(Square{}), ", ""),
    ]);
    dev.swap();
    assert!(right("v3", 40) > 1);
    let more = square.replace("pub side", "pub name: String = String(\"a\")\n    pub side");
    dev.edit(&[
        ("// SQUARE\n", &more),
        ("v3 n=", "v4 n="),
        (", ids: ids", ", shape: Box<Square>(Square{}), ids: ids"),
    ]);
    dev.again("`Square` now has `name: String`");
    assert_eq!(right("v4", 40), 1);

    // Where a map put its keys.
    dev.edit(&[("v4 n=", "v5 n="), ("return self.v.hash()", "return (self.v + 1).hash()")]);
    dev.again("`Id` has changed: its hash or order");
    right("v5", 40);
}

#[test]
fn what_goes_wrong_is_told_and_leaves_dz_dev_running() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("swap", "wrong", &[]);
    dev.first("v1");

    dev.edit(&[("v1 n=", "v2 n="), ("return x * 2", "return y * 2")]);
    let (good, said) = dev.ask("reload");
    assert!(!good && said.contains("DZ0301"), "{said}");
    assert!(said.contains("runs on as it was"), "{said}");
    assert!(dev.ask("status").1.contains("the program is running"));

    dev.edit(&[("return y * 2", "return x * 2"), ("    TICKS += 1", "    panic!(\"on purpose\")")]);
    dev.ask("reload");
    dev.wait("the panic", |l| l.contains("on purpose"));
    let since = Instant::now();
    while !dev.ask("status").1.contains("not running") {
        assert!(since.elapsed() < PATIENCE, "the program ended: {}", dev.all());
    }

    dev.edit(&[
        ("v2 n=", "v3 n="),
        ("    panic!(\"on purpose\")", "    TICKS += 1"),
        (
            "    let (tx, rx)",
            "    if true {\n        panic!(\"no start\")\n    }\n    let (tx, rx)",
        ),
    ]);
    let (good, said) = dev.ask("restart");
    assert!(!good && said.contains("ended with"), "a start that fails is not a start: {said}");

    // A start that takes longer than a tick may is waited for: it may be about to fail.
    dev.edit(&[("    if true {", "    Time::sleep(Duration::from_secs(6))\n    if false {")]);
    let (good, said) = dev.ask("reload");
    assert!(good && said.contains("has started"), "{said}");
    dev.first("v3");
}

#[test]
fn a_save_is_enough_where_it_is_asked_to_watch() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("swap", "watch", &["--watch"]);
    dev.first("v1");
    dev.edit(&[("v1 n=", "v2 n=")]);
    whole(&dev.first("v2"));
}

/// Each of these built, and then failed to link or to be found, and said so in the linker's words.
#[test]
fn what_cannot_be_swapped_is_refused_before_it_is_built() {
    let dir = std::env::temp_dir().join(format!("dz_dev_refused_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {\n}\n").unwrap();
    let refused = |output: &str, flags: &[&str], what: &str| {
        let toml = format!("[module]\nname = \"refused\"\nsources = [\"src/**/*.dz\"]\n{output}");
        std::fs::write(dir.join("dazzle.toml"), toml).unwrap();
        let mut dz = Command::new(env!("CARGO_BIN_EXE_dz"));
        dz.arg("dev").arg(&dir).args(flags).stdin(Stdio::null());
        let mut child = dz.stdout(Stdio::null()).stderr(Stdio::piped()).spawn().unwrap();
        // One that is not refused runs until it is asked to stop.
        let since = Instant::now();
        while child.try_wait().unwrap().is_none() {
            if since.elapsed() > PATIENCE {
                let _ = child.kill();
                panic!("{flags:?}: it was not refused");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let out = child.wait_with_output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success() && said.contains(what), "{flags:?}: {said}");
        assert!(!dir.join("build").exists(), "{flags:?} built something");
    };
    refused("", &["--target", "web"], "does not run a web page");
    refused("", &["--profile"], "does not run a program that is profiled");
    refused("[build]\noutput = \"shared-lib\"\n", &[], "does not run a library");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A texture is no source, so a new one is no new code: its type's `reload` reads it again all the
/// same, where a reload is asked for, and with `--watch` where one of the project's `files` is saved
/// (T-1605).
#[test]
fn a_file_the_program_reads_is_read_again_with_the_same_code() {
    if no_compiler() {
        return;
    }
    let tick = |line: String| -> i64 {
        let n = line.split(' ').find_map(|w| w.strip_prefix("n="));
        n.expect("a tick").parse().unwrap()
    };
    let dev = Dev::new("assets", "assets", &[]);
    let mut last = tick(dev.wait("the first", |l| l.contains("grass=green")));
    for colour in ["blue", "red"] {
        std::fs::write(dev.dir.join("art/grass.txt"), colour).unwrap();
        let (good, said) = dev.ask("reload");
        assert!(good && said.contains("every `reload` has run again"), "{said}");
        let now = tick(dev.wait(colour, |l| l.contains(&format!("grass={colour}"))));
        assert!(now > last, "it went on where it was: {now} after {last}");
        last = now;
    }
    drop(dev);

    let dev = Dev::new("assets", "watched", &["--watch"]);
    dev.wait("the first", |l| l.contains("grass=green"));
    std::fs::write(dev.dir.join("art/grass.txt"), "yellow").unwrap();
    dev.wait("the file of the new colour", |l| l.contains("grass=yellow"));
}

/// A program has the parts of `std` that it names (T-1614), so one named for the first time in new
/// code is new itself, and one no longer named is gone.
#[test]
fn new_code_may_name_another_part_of_std() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("parts", "parts", &[]);
    let body = |code: &str| format!("fn said(game: &Game) -> String {{\n    {code}\n}}");
    let plain = body("return game.name.clone()");
    let toml = "return toml::write(game) or String(\"none\")";
    let toml = format!("{}\n\nimpl Serialize for Game {{}}", body(toml));
    let json = toml.replace("toml::write(game) or String(\"none\")", "json::write(game)");
    let mut last = 0;
    let versions = [
        ("v1", &plain, "Ana"),
        ("v2", &toml, "n = "),
        ("v3", &json, "\"name\":\"Ana\"}"),
        ("v4", &plain, "Ana"),
        ("v5", &toml, "n = "),
    ];
    for (i, (version, code, shown)) in versions.iter().enumerate() {
        if i > 0 {
            let (was, before, _) = versions[i - 1];
            dev.edit(&[(before, code), (was, version)]);
            dev.swap();
        }
        let line = dev.wait(version, |l| l.starts_with(version));
        assert!(line.contains(shown), "{version}: {line}");
        let n: i32 = line.split(['=', ' ']).nth(2).unwrap().parse().unwrap();
        assert!(n > last, "the state stays: {n} after {last}");
        last = n;
    }
}

/// Killed, it cannot ask the program to end, which would run on with nobody to stop it.
#[test]
fn a_program_ends_where_its_dz_dev_is_killed() {
    if no_compiler() {
        return;
    }
    let mut dev = Dev::new("swap", "killed", &[]);
    dev.first("v1");
    dev.child.kill().unwrap();
    dev.wait("the end", |l| l.contains("`dz dev` has gone"));
    dev.wait("the state's drop", |l| l == "dropped");
}

/// A handler, one the library did without until now, and the library that calls them (T-1581).
#[test]
fn a_library_s_events_are_new_code_too() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("events", "events", &[]);
    let one = dev.first("v1");
    assert_eq!((&*one["sum"], &*one["tick"]), ("0", &*one["n"]), "{one:?}");

    dev.edit(&[
        ("v1 n=", "v2 n="),
        (
            "on pace::beat(",
            "on pace::left_out(s: &mut State, by: i32) {\n    s.sum += by\n}\n\non pace::beat(",
        ),
    ]);
    dev.swap();
    let two = dev.first("v2");
    assert!(number(&two, "n") > 1 && number(&two, "sum") >= 5, "{two:?}");
    assert_eq!((&*two["greet"], &*two["tick"]), ("made-by-v1", &*two["n"]), "{two:?}");

    let library = dev.dir.join("libs/pace/src/pace.dz");
    let text = std::fs::read_to_string(&library).unwrap();
    std::fs::write(&library, text.replace("TICKS * 1", "TICKS * 1000")).unwrap();
    dev.edit(&[("v2 n=", "v3 n=")]);
    dev.swap();
    let three = dev.first("v3");
    assert_eq!(number(&three, "tick"), number(&three, "n") * 1000, "{three:?}");
}

/// A library's step that ends only where `dz dev` has something for it, with the handlers on four threads
/// (T-1662): each reload ends the step it is in and no other, and the state, which has another layout after
/// it, is whole. The stop, and a `dz dev` that has gone, end it too.
#[test]
fn threads_that_serve_come_back_for_new_code() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("threads", "threads", &[]);
    let one = dev.first("v1");
    assert_eq!((&*one["n"], &*one["done"]), ("1", "0"), "{one:?}");
    // Each has one field more, before the others, which its handler reads and fills.
    for v in 2..8 {
        let (was, is) = (format!("v{} n=", v - 1), format!("v{v} n="));
        let field = format!(
            "struct State {{\n    pub more{v}: Mutex<List<i32>> = Mutex(List<i32>([{v}, 2, 3]))"
        );
        let uses = format!(
            "    let mut more{v} = s.more{v}.lock()\n    if more{v}.get()[0] != {v} {{\n        panic!(\"moved\")\n    }}\n    \
             more{v}.get_mut().push(by)\n    if more{v}.get().len() > 99 {{\n        more{v}.get_mut().truncate(1)\n    }}\n"
        );
        let head = "on crew::work(s: &State, by: i32) {\n";
        dev.edit(&[(&was, &is), ("struct State {", &field), (head, &format!("{head}{uses}"))]);
        std::thread::sleep(Duration::from_millis(50));
        let said = dev.swap();
        assert!(said.contains(&format!("more{v}")), "{said}");
        let t = dev.first(&format!("v{v}"));
        assert_eq!(number(&t, "n"), v, "the steps that ended: {t:?}");
        assert!(number(&t, "done") > 0, "{t:?}");
        assert_eq!(&*t["greet"], "made-by-v1", "{t:?}");
    }
    let (good, said) = dev.ask("stop");
    assert!(good && said.contains("stopped"), "{said}");
    dev.wait("the state's drop", |l| l == "dropped");

    let mut dev = Dev::new("threads", "threads_killed", &[]);
    dev.first("v1");
    dev.child.kill().unwrap();
    dev.wait("the end", |l| l.contains("`dz dev` has gone"));
    dev.wait("the state's drop", |l| l == "dropped");
}

/// The functions a C library was handed call the newest handlers, and it never stops calling
/// (T-1585); `dz dev stop` ends it, and the state is dropped.
#[test]
fn what_a_c_library_calls_is_new_code_too() {
    if no_compiler() {
        return;
    }
    let dev = Dev::new("callbacks", "callbacks", &[]);
    let one = dev.first("v1");
    assert_eq!(&*one["keys"], "0", "{one:?}");
    dev.edit(&[
        ("v1 n=", "v2 n="),
        (
            "on ring::step(",
            "on ring::key(s: &mut State, _key: char) -> Flow {\n    s.keys += 1\n    return .Continue\n}\n\non ring::step(",
        ),
    ]);
    dev.swap();
    let two = dev.first("v2");
    assert!(number(&two, "n") > 1 && number(&two, "keys") >= 1, "{two:?}");
    assert_eq!(&*two["greet"], "made-by-v1", "{two:?}");
    let (good, said) = dev.ask("stop");
    assert!(good, "{said}");
    dev.wait("its end", |l| l.starts_with("ended n="));
}

/// What is typed is the program's, all of it: `dz dev` kept `r`, `s` and `q` for itself, and a
/// program that asked its user a question never got those answers (spec §17.6, D-0282).
#[test]
fn what_is_typed_is_the_programs() {
    if no_compiler() {
        return;
    }
    let mut dev = Dev::reading("console", "console");
    let mut typed = dev.child.stdin.take().unwrap();
    dev.wait("the question", |l| l == "ready");
    let mut say = |line: &str| {
        typed.write_all(format!("{line}\n").as_bytes()).unwrap();
        typed.flush().unwrap();
    };
    for (i, line) in ["r", "s", "q", "reload"].into_iter().enumerate() {
        say(line);
        let heard = format!("v1 {} {line}", i + 1);
        dev.wait(&heard, |l| l == heard);
    }
    // Its tick waits for a line, so the new code goes in once one has come.
    dev.edit(&[("v1 {}", "v2 {}")]);
    std::thread::scope(|s| {
        let asked = s.spawn(|| dev.ask("reload"));
        while !asked.is_finished() {
            say("more");
            std::thread::sleep(Duration::from_millis(100));
        }
        let (good, said) = asked.join().unwrap();
        assert!(good && said.contains("swapped in"), "{said}\n{}", dev.all());
    });
    say("r");
    dev.wait("the new code", |l| l.starts_with("v2 ") && l.ends_with(" r"));
}

/// The lines `reload` printed since the `skip`th there is, once new code has made its first tick.
fn reloaded(dev: &Dev, version: &str, skip: usize) -> Vec<String> {
    dev.first(version);
    let said = dev.said.lock().unwrap();
    said.iter().filter(|l| l.starts_with("reload ")).skip(skip).cloned().collect()
}

/// `Reload` runs once for each value that has one, wherever it is kept: the statics' and then the
/// state's, a value's parts before it, and before the next tick (spec §17.6, T-1582).
#[test]
fn each_reload_runs_once_and_what_is_held_goes_first() {
    if no_compiler() {
        return;
    }
    let order = |times: i32, by: &str, text: &str| -> Vec<String> {
        let part = |name: &str| format!("reload {name} {times} by {by}");
        let mut all: Vec<String> =
            ["a static", "in a static list", "behind a lock", "left", "right"].map(part).into();
        all.push(format!("reload pair {times} {times} {text}"));
        let held = ["one", "two", "queued", "mapped", "of a shape", "of a square"];
        all.extend(held.map(part));
        all.push(format!("reload square {times}"));
        let held = ["an optional", "a tuple", "first of two", "second of two", "a", "b", "shared"];
        all.extend(held.map(part));
        all.push("reload a generic one".to_owned());
        all
    };
    let split = |mut lines: Vec<String>| {
        let last = lines.pop().unwrap_or_default();
        (lines, last)
    };
    let dev = Dev::new("reload", "reload", &[]);
    dev.first("v1");
    assert_eq!(reloaded(&dev, "v1", 0), Vec::<String>::new(), "a start reloads nothing");

    dev.edit(&[("v1 n=", "v2 n="), ("by v1", "by v2")]);
    dev.swap();
    let (held, game) = split(reloaded(&dev, "v2", 0));
    assert_eq!(held, order(1, "v2", "+"));
    // Between two ticks: the last the old code made is the one it says.
    let tick: i64 =
        game.strip_prefix("reload game, tick ").expect("the state last").parse().unwrap();
    assert_eq!(number(&dev.first("v2"), "n"), tick + 1);
    let so_far = held.len() + 1;

    // One more, which only the new code has, and another that is gone.
    dev.edit(&[
        ("v2 n=", "v3 n="),
        ("by v2", "by v3"),
        (
            "impl<T> Reload for Of<T> {",
            "impl Reload for Holder {\n    fn reload(&mut self) {\n        println!(\"reload holder\")\n    \
             }\n}\n\nimpl<T> Other for Of<T> {",
        ),
        ("struct Of<T> {", "trait Other {\n    fn reload(&mut self)\n}\n\nstruct Of<T> {"),
    ]);
    dev.swap();
    let (held, _) = split(reloaded(&dev, "v3", so_far));
    let mut now = order(2, "v3", "++");
    now.pop();
    for part in ["one", "two"] {
        let at = now.iter().position(|l| l.starts_with(&format!("reload {part} "))).unwrap();
        now.insert(at + 1, "reload holder".to_owned());
    }
    assert_eq!(held, now);
}
