//! `dz test` and `dz bench` for a program to read (T-0066): `--format=json` puts one
//! document on standard output, and the exit code says whether the project failed to build
//! (1) or what ran failed (2).

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn project(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-harness-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"sums\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

/// `dz` in a project, making every value of a test with parameters and looking for the smallest that fails
/// for as long as it takes, so that what it says does not depend on how busy the machine is.
fn command(dir: &Path) -> Command {
    let mut dz = Command::new(env!("CARGO_BIN_EXE_dz"));
    dz.current_dir(dir).env("DZ_TEST_PATIENT", "1");
    dz
}

/// The exit code, and standard output, which must be the document and nothing else.
fn dz(dir: &Path, args: &[&str]) -> (i32, Value) {
    let out = command(dir).args(args).output().unwrap();
    let stdout = String::from_utf8_lossy(&out.stdout);
    let document = serde_json::from_str(&stdout).unwrap_or_else(|e| {
        panic!(
            "`dz {}` did not print JSON ({e}):\n{stdout}{}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr)
        )
    });
    (out.status.code().unwrap_or(-1), document)
}

fn told_apart(name: &str, backend: &[&str]) {
    let dir = project(
        name,
        "fn add(a: i32, b: i32) -> i32 {\n    return a + b\n}\n\n\
         #[test]\nfn adds() {\n    println!(\"adding\")\n    assert(add(1, 2) == 3)\n}\n\n\
         #[test]\nfn wrong() {\n    assert(add(1, 1) == 3, \"one and one\")\n}\n\n\
         #[bench]\nfn adding() {\n    let _sum = add(1, 2)\n}\n\non start() {}\n",
    );
    let with = |args: &[&str]| -> Vec<String> {
        args.iter().chain(backend).map(|s| (*s).to_owned()).collect()
    };
    let run = |args: &[&str]| {
        let args = with(args);
        dz(&dir, &args.iter().map(String::as_str).collect::<Vec<_>>())
    };
    let (code, ran) = run(&["test", "--format=json"]);
    assert_eq!(code, 2, "{ran}");
    assert_eq!((ran["passed"].as_u64(), ran["failed"].as_u64()), (Some(1), Some(1)), "{ran}");
    let tests = ran["tests"].as_array().unwrap();
    let named = |n: &str| tests.iter().find(|t| t["name"].as_str().unwrap().ends_with(n)).unwrap();
    assert_eq!(named("adds")["ok"], Value::Bool(true));
    assert!(named("adds")["stdout"].as_str().unwrap().starts_with("adding"), "{ran}");
    assert_eq!(named("wrong")["ok"], Value::Bool(false));
    assert!(named("wrong")["stderr"].as_str().unwrap().contains("one and one"), "{ran}");

    // A filter that leaves only the passing one, and one that leaves nothing.
    let (code, ran) = run(&["test", "--format=json", ".", "adds"]);
    assert_eq!((code, ran["passed"].as_u64()), (0, Some(1)), "{ran}");
    let (code, ran) = run(&["test", "--format=json", ".", "nothing"]);
    assert_eq!((code, ran["tests"].as_array().map(Vec::len)), (0, Some(0)), "{ran}");

    let (code, ran) = run(&["bench", "--format=json", "--debug"]);
    assert_eq!(code, 0, "{ran}");
    assert!(ran["benchmarks"][0]["ns_per_iteration"].as_f64().is_some(), "{ran}");

    // Without the flag the codes are the same, for whoever reads only those.
    let human =
        Command::new(env!("CARGO_BIN_EXE_dz")).args(with(&["test"])).current_dir(&dir).output();
    assert_eq!(human.unwrap().status.code(), Some(2));

    std::fs::write(dir.join("src/main.dz"), "on start() {\n    let n: i32 = \"x\"\n}\n").unwrap();
    let (code, broken) = run(&["test", "--format=json"]);
    assert_eq!(code, 1, "{broken}");
    assert_eq!(broken["diagnostics"][0]["code"].as_str(), Some("DZ0501"), "{broken}");
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn a_failing_test_is_told_from_a_project_that_does_not_build() {
    told_apart("tests", &[]);
}

/// The tests of the project are its root's and those of the modules it reaches by `path` inside
/// its folder (spec §17.3, T-0940). A library's, fetched with git or beside the project, run
/// where it is: they read files of its own, and in its user's folder they failed.
#[test]
fn a_librarys_tests_are_not_the_projects() {
    let dir = std::env::temp_dir().join(format!("dz-harness-whose-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let module = |at: &Path, name: &str, deps: &str, called: &str| {
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             std = {{ open = true }}\n{deps}\n[build]\noutput = \"executable\"\n"
        );
        std::fs::write(at.join("dazzle.toml"), manifest).unwrap();
        let text = format!(
            "pub fn f_{name}() {{}}\n\n#[test]\nfn t_{name}() {{\n    assert({called})\n}}\n\n\
             #[bench]\nfn b_{name}() {{}}\n"
        );
        std::fs::write(at.join("src/lib.dz"), text).unwrap();
    };
    let git = |args: &[&str]| {
        Command::new("git")
            .arg("-C")
            .arg(dir.join("far"))
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(args)
            .output()
            .is_ok_and(|o| o.status.success())
    };
    module(&dir.join("beside"), "beside", "", "false");
    module(&dir.join("far"), "far", "", "false");
    let mut deps = "near = { path = \"near\" }\nbeside = { path = \"../beside\" }\n".to_owned();
    let fetched = git(&["init", "-q"])
        && git(&["add", "-A"])
        && git(&["commit", "-q", "-m", "release"])
        && git(&["tag", "-a", "v1.0.0", "-m", "v1.0.0"]);
    if fetched {
        let url = dir.join("far").to_string_lossy().replace('\\', "/");
        deps += &format!("far = {{ git = \"{url}\", version = \"1.0.0\" }}\n");
    }
    let app = dir.join("app");
    module(&app, "app", &deps, "true");
    module(&app.join("near"), "near", "", "true");
    let mut main = std::fs::read_to_string(app.join("src/lib.dz")).unwrap();
    main += "\non start() {}\n";
    std::fs::write(app.join("src/lib.dz"), main).unwrap();

    let names = |ran: &Value, key: &str| {
        let mut names: Vec<String> = (ran[key].as_array().unwrap().iter())
            .map(|t| t["name"].as_str().unwrap().to_owned())
            .collect();
        names.sort();
        names
    };
    let (code, ran) = dz(&app, &["test", "--format=json"]);
    assert_eq!((code, names(&ran, "tests")), (0, vec!["app::t_app".into(), "near::t_near".into()]));
    let (_, ran) = dz(&app, &["bench", "--format=json", "--debug"]);
    assert_eq!(names(&ran, "benchmarks"), ["app::b_app", "near::b_near"]);
    // The library's own, where it is.
    let (code, ran) = dz(&dir.join("beside"), &["test", "--format=json"]);
    assert_eq!((code, names(&ran, "tests")), (2, vec!["beside::t_beside".into()]));
    let _ = std::fs::remove_dir_all(&dir);
}

/// The one test of a project with parameters, run: how it went, as JSON says it.
fn of_values(name: &str, source: &str, args: &[&str]) -> Value {
    let dir = project(&format!("values-{name}"), &format!("{source}\non start() {{}}\n"));
    let args: Vec<&str> = ["test", "--format=json"].iter().chain(args).copied().collect();
    let (code, ran) = dz(&dir, &args);
    let tests = ran["tests"].as_array().unwrap_or_else(|| panic!("{ran}"));
    assert_eq!(tests.len(), 1, "{ran}");
    assert_eq!(code, if tests[0]["ok"] == true { 0 } else { 2 }, "{ran}");
    let _ = std::fs::remove_dir_all(dir);
    tests[0].clone()
}

/// A test with parameters is run with many values of each, and the smallest it fails with are said as a
/// program writes them (spec §17.3, T-1636).
#[test]
fn a_test_with_parameters_says_the_values_it_fails_with() {
    let ran = of_values(
        "player",
        "pub struct Player {
    pub hp:    u32 = 100
    pub armor: u32 = 0

    pub fn take_damage(&mut self, amount: u32) {
        if amount > armor {
            hp -= amount - armor
        }
    }
}

#[test]
fn damage(mut player: Player, amount: u32) {
    player.take_damage(amount)
}
",
        &[],
    );
    assert_eq!(ran["name"], "sums::damage");
    assert_eq!(ran["values"], "player = Player{ hp: 0, armor: 0 }, amount = 1", "{ran}");
    let said = ran["stderr"].as_str().unwrap();
    assert!(said.starts_with("panic: 0 - 1 does not fit in `u32`\n"), "{said}");
    // What `dz` wrote for it is not the program's, and the lines of what is are as they were.
    assert!(said.contains("main.dz:7") && !said.contains("dz_"), "{said}");
}

/// What each test of `source` that fails was given, and what is said of it, by the test's name.
fn failing(name: &str, source: &str) -> std::collections::BTreeMap<String, (String, String)> {
    let dir = project(&format!("values-{name}"), &format!("{source}\non start() {{}}\n"));
    let (_, ran) = dz(&dir, &["test", "--format=json"]);
    let tests = ran["tests"].as_array().unwrap_or_else(|| panic!("{ran}"));
    let text = |t: &Value, key: &str| t[key].as_str().unwrap_or("").to_owned();
    let failed = tests.iter().filter(|t| t["ok"] == false);
    let of = failed.map(|t| {
        let name = text(t, "name").trim_start_matches("sums::").to_owned();
        (name, (text(t, "values"), text(t, "note") + &text(t, "stderr")))
    });
    let of = of.collect();
    let _ = std::fs::remove_dir_all(dir);
    of
}

/// Every type it makes, each in a test of its own that one sort of value fails: the smallest of those, as
/// a program writes it.
#[test]
fn each_type_of_value_is_made_and_made_small() {
    let types = "enum Kind { Near = 3, Far }

#[flags]
enum Keys : u32 { Up = 1, Down = 2 }

struct Spot { pub x: i32, pub y: i32 }

union Event {
    Quit {}
    Key { code: u8, held: bool }
    Spot
}

struct Base { pub id: u8 }

/// `m_secret` is not the test's to write, so it is left to its default.
struct Unit : Base {
    pub name: String
    m_secret: i32 = 7

    pub(module) fn secret(&self) -> i32 { return m_secret }
}

struct Range {
    pub low:  i32
    pub high: i32

    pub(module) Range(low: i32, size: u8) {
        self.low = low / 2
        self.high = self.low + size as i32
    }
}

struct Two<T> {
    pub a: T
    pub b: const &str
}

struct Tree { pub kids: List<Tree> }

fn deep(t: &Tree) -> usize {
    return if t.kids.len() == 0 { 1 } else { 1 + deep(t.kids[0]) }
}
";
    let tests = [
        ("k: Kind", "k != .Far", "k = Kind::Far"),
        ("k: Keys", "!k.has(.Down)", "k = .{ .Down }"),
        ("k: &Unit", "k.secret() != 7 || k.id < 3", r#"k = Unit{ id: 3, name: "" }"#),
        ("k: Unit", "k.name.len() < 2", r#"k = Unit{ id: 0, name: "aa" }"#),
        ("k: Range", "k.low >= 0 || k.high - k.low < 2", "k = Range(-2, 2)"),
        ("k: Two<i32?>", "k.a == none", r#"k = Two<i32?>{ a: 0, b: "a" }"#),
        ("k: Two<Spot>", "k.b.len() > 0", r#"k = Two<Spot>{ a: Spot{ x: 0, y: 0 }, b: "" }"#),
        ("k: Tree", "deep(&k) < 3", "k = Tree{ kids: [Tree{ kids: [Tree{ kids: [] }] }] }"),
        ("k: &mut []i16", "k.len() < 2 || k[1] >= 0", "k = [0, -1]"),
        ("k: &[]List<bool>", "k.len() == 0 || k[0].len() < 2", "k = [[false, false]]"),
        ("k: &str, n: u8", "k.len() < 3 || n <= 9", r#"k = "aaa", n = 10"#),
        ("k: char", "k as u32 < 1000", "k = '€'"),
        ("k: char", r"k != '\n'", r"k = '\n'"),
        ("k: (bool, f32)", "!k.0 || k.1 <= 2.0", "k = (true, 3)"),
        ("k: [3]Kind", "k[2] == .Near", "k = [Kind::Near, Kind::Near, Kind::Far]"),
        (
            "mut k: Spot?, s: &mut Spot",
            "k == none || s.y < 5",
            "k = Spot{ x: 0, y: 0 }, s = Spot{ x: 0, y: 5 }",
        ),
        ("a: u64, b: u8", "a <= b as u64 || a < 300", "a = 300, b = 0"),
        ("a: u8, b: u8", "a != b || a == 0", "a = 1, b = 1"),
    ];
    let mut source = types.to_owned();
    for (i, (params, holds, _)) in tests.iter().enumerate() {
        source += &format!("\n#[test]\nfn t{i}({params}) {{\n    assert({holds})\n}}\n");
    }
    for (e, at) in [("Key(k)", "!k.held"), ("Spot(s)", "s.x != s.x"), ("Quit", "true")] {
        let name = e.split('(').next().unwrap();
        source += &format!(
            "\n#[test]\nfn {}(e: Event) {{\n    switch e {{ case {e} {{ assert({at}) }} default {{}} }}\n}}\n",
            name.to_lowercase()
        );
    }
    let ran = failing("types", &source);
    for (i, (params, holds, smallest)) in tests.iter().enumerate() {
        let of = ran.get(&format!("t{i}")).map(|(values, _)| values.as_str());
        assert_eq!(of, Some(*smallest), "fn t{i}({params}) holds {holds}");
    }
    assert_eq!(ran["key"].0, "e = Event::Key{ code: 0, held: true }");
    assert_eq!(ran["spot"].0, "e = Event::Spot(Spot{ x: 0, y: 0 })");
    assert!(!ran.contains_key("quit"), "{ran:?}");
}

/// The biggest and the smallest of each type of number are tried together, and so are made as they are.
#[test]
fn the_ends_of_each_number_are_tried() {
    let mut source = String::new();
    for t in ["i8", "i16", "i32", "i64", "isize", "u8", "u16", "u32", "u64", "usize"] {
        source += &format!(
            "#[test]\nfn of_{t}(a: {t}, b: {t}) {{\n    assert(a != {t}::MAX || b != {t}::MIN)\n}}\n"
        );
    }
    source += "#[test]\nfn of_f32(a: f32, b: f64) {\n    assert(a > -3.4e38 || b < 1.7e308)\n}\n";
    source += "#[test]\nfn no_nan(a: f32, b: f64) {\n    assert(a == a && b == b && a - a == 0 && b - b == 0)\n}\n";
    let ran = failing("ends", &source);
    for (t, a, b) in [
        ("i8", "127", "-128"),
        ("i16", "32767", "-32768"),
        ("i32", "2147483647", "-2147483648"),
        ("i64", "9223372036854775807", "-9223372036854775808"),
        ("isize", "9223372036854775807", "-9223372036854775808"),
        ("u8", "255", "0"),
        ("u16", "65535", "0"),
        ("u32", "4294967295", "0"),
        ("u64", "18446744073709551615", "0"),
        ("usize", "18446744073709551615", "0"),
    ] {
        assert_eq!(ran[&format!("of_{t}")].0, format!("a = {a}, b = {b}"));
    }
    assert!(ran.contains_key("of_f32"), "{ran:?}");
    assert!(!ran.contains_key("no_nan"), "{ran:?}");
}

/// What is said where a test did not simply fail: of a constructor that stopped, of a test that fails for
/// what an earlier run left in a static, and of one that does not end, which is stopped.
#[test]
fn a_test_with_parameters_says_why_else_it_failed() {
    let ran = failing(
        "why",
        "struct Range {
    pub low:  i32
    pub high: i32

    pub(module) Range(low: i32, high: i32) {
        assert(low <= high, \"from low to high\")
        self.low = low
        self.high = high
    }
}

static RUNS: i32 = 0

#[test]
fn built(r: Range) { assert(r.low <= r.high) }

#[test]
fn kept(n: u8) {
    RUNS += 1
    assert(RUNS < 20 || n == 200)
}

#[test]
fn endless(n: u32) { while n == 1 {} }
",
    );
    assert_eq!(ran["built"].0, "r = Range(0, -1)");
    assert!(ran["built"].1.contains("a constructor stopped"), "{ran:?}");
    assert!(ran["built"].1.contains("from low to high"), "{ran:?}");
    assert!(ran["kept"].1.contains("only after the runs before it"), "{ran:?}");
    assert_eq!(ran["endless"].0, "n = 1");
    assert!(ran["endless"].1.contains("still running"), "{ran:?}");
}

/// The values are the same in every run, `--seed` gives others, and a test that returns before its end for
/// some is told of those.
#[test]
fn the_values_are_the_same_every_time_but_for_the_seed() {
    let source = "#[test]
fn rolls(a: u32, b: i64) {
    println!(\"{} {}\", a, b)
    if a % 2 == 0 { return }
    assert(a % 2 == 1)
}
";
    let dir = project("values-seed", &format!("{source}\non start() {{}}\n"));
    let run = |args: &[&str]| {
        let args: Vec<&str> = ["test", "--format=json"].iter().chain(args).copied().collect();
        let (code, ran) = dz(&dir, &args);
        assert_eq!(code, 0, "{ran}");
        ran["tests"][0].clone()
    };
    let first = run(&[]);
    let (runs, early) =
        (first["runs"].as_u64().unwrap(), first["returned_early"].as_u64().unwrap());
    // Each of three edges with each of five, and a thousand others.
    assert_eq!(runs, 1015);
    assert!(early > 300 && early < 700, "{early}");
    assert_eq!(first["stdout"].as_str().unwrap().lines().count() as u64, runs);
    assert_eq!(run(&[])["stdout"], first["stdout"]);
    assert_eq!(run(&["--seed", "0"])["stdout"], first["stdout"]);
    assert_ne!(run(&["--seed", "7"])["stdout"], first["stdout"]);

    let out = command(&dir).arg("test").output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(
        said.contains(&format!("sums::rolls  (1015 values, {early} returned early)")),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(dir);
}
