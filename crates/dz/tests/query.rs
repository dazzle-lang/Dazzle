//! `dz query` and `dz rename` (T-0063): a name followed to what it means, from a shell.

use std::path::{Path, PathBuf};
use std::process::Command;

fn dz(dir: &Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).args(args).current_dir(dir).output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    (out.status.success(), text.replace("\r\n", "\n"))
}

fn prints(dir: &Path, args: &[&str]) -> String {
    let (ok, text) = dz(dir, args);
    assert!(ok, "`dz {}` failed:\n{text}", args.join(" "));
    text
}

fn fails(dir: &Path, args: &[&str]) -> String {
    let (ok, text) = dz(dir, args);
    assert!(!ok, "`dz {}` was expected to fail:\n{text}", args.join(" "));
    text
}

/// Two types with a `health` each, a trait with two implementations, and a dependency the
/// rename has to reach into.
const MAIN: &str = "struct Player {
    pub health: i32 = 3

    pub fn hit(&mut self) {
        health -= 1
    }
}

struct Enemy {
    pub health: i32 = 9
}

trait Named {
    fn name(&self) -> &str in self@*
}

impl Named for Player {
    fn name(&self) -> &str in self {
        return \"player\"
    }
}

impl Named for Enemy {
    fn name(&self) -> &str in self {
        return \"enemy\"
    }
}

on start() {
    let mut p = Player {}
    let e = Enemy {}
    p.hit()
    let total = p.health + e.health
    println!(\"{} {} {}\", p.name(), e.name(), twice(total))
}
";

const LIB: &str = "/// Twice `n`.\npub fn twice(n: i32) -> i32 {\n    return n * 2\n}\n";

fn project(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-query-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    for (path, text) in [
        (
            "dazzle.toml",
            "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             math = { path = \"math\", open = true }\nstd = { open = true }\n\n\
             [build]\noutput = \"executable\"\n",
        ),
        ("src/main.dz", MAIN),
        ("math/dazzle.toml", "[module]\nname = \"math\"\nsources = [\"*.dz\"]\n"),
        ("math/lib.dz", LIB),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

fn read(dir: &Path, path: &str) -> String {
    std::fs::read_to_string(dir.join(path)).unwrap()
}

#[test]
fn a_name_or_a_place_says_what_it_is_and_where_it_is_used() {
    let dir = project("ask");
    let what = prints(&dir, &["query", "twice"]);
    assert!(what.starts_with("declared at math/lib.dz:2:8\n"), "{what}");
    assert!(what.contains("pub fn twice(n: i32) -> i32") && what.contains("Twice `n`."));

    // One `health`, not the other's: what a text search cannot do.
    let uses = prints(&dir, &["query", "references", "Player::health"]);
    assert!(uses.contains("src/main.dz:2:9  (declaration)\n"), "{uses}");
    assert!(uses.contains("src/main.dz:5:9  in game::Player::hit\n    health -= 1\n"), "{uses}");
    assert!(uses.contains("src/main.dz:33:19  in game::on start\n"), "{uses}");
    assert!(uses.ends_with("3 places\n"), "{uses}");

    // A local has no path, only a place, by column or by what the line says.
    let local = prints(&dir, &["query", "src/main.dz:33:total"]);
    assert!(local.contains("let total: i32"), "{local}");
    assert_eq!(prints(&dir, &["query", "src/main.dz:33:9"]), local);

    let both = fails(&dir, &["query", "health"]);
    assert!(both.contains("game::Player::health") && both.contains("game::Enemy::health"));
    assert!(fails(&dir, &["query", "no_such_thing"]).contains("dz api search no_such_thing"));

    let outline = prints(&dir, &["query", "outline", "src/main.dz"]);
    assert!(
        outline.starts_with("    1  struct Player\n    2      pub health: i32 = 3\n"),
        "{outline}"
    );

    let json = prints(&dir, &["query", "--format=json", "references", "twice"]);
    assert!(json.contains("\"in\":\"game::on start\"") && json.contains("\"declaration\":true"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn rename_changes_what_means_the_same_and_nothing_else() {
    let dir = project("rename");
    let would = prints(&dir, &["rename", "--dry-run", "Player::health", "hp"]);
    assert!(would.ends_with("would change 3 places in 1 file\n"), "{would}");
    assert_eq!(read(&dir, "src/main.dz"), MAIN, "a dry run writes nothing");

    prints(&dir, &["rename", "Player::health", "hp"]);
    let main = read(&dir, "src/main.dz");
    assert!(main.contains("pub hp: i32 = 3") && main.contains("hp -= 1"), "{main}");
    assert!(main.contains("p.hp + e.health"), "the enemy's is left alone: {main}");

    // A trait's method with its implementations, and into the dependency.
    prints(&dir, &["rename", "Named::name", "title"]);
    let main = read(&dir, "src/main.dz");
    assert_eq!(main.matches("fn title(&self)").count(), 3, "{main}");
    assert!(main.contains("p.title(), e.title()"), "{main}");
    let done = prints(&dir, &["rename", "twice", "doubled"]);
    assert!(done.ends_with("changed 2 places in 2 files\n"), "{done}");
    assert!(read(&dir, "math/lib.dz").contains("pub fn doubled("));
    prints(&dir, &["check"]);
    std::fs::remove_dir_all(dir).unwrap();
}

/// T-0830: a name in an inner block hides one outside it with no error, so a rename that
/// makes one hide another is refused, whichever of the two is renamed, and says where.
#[test]
fn a_rename_that_would_change_what_a_name_means_writes_nothing() {
    let dir = project("hides");
    let text = "struct Pair {\n    pub left: i32\n    pub right: i32\n\n    pub fn sum(&self, \
                more: i32) -> i32 {\n        return left + right + more\n    }\n}\n\non start() {\n    \
                let outer = 1\n    if outer > 0 {\n        let inner = 2\n        \
                println!(\"{} {}\", outer, inner)\n    }\n    let p = Pair{ left: 1, right: 2 }\n    \
                println!(\"{}\", p.sum(3))\n}\n";
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
    for (what, new, at) in [
        ("src/main.dz:13:inner", "outer", "src/main.dz:14:27"),
        ("src/main.dz:11:outer", "inner", "src/main.dz:14:27"),
        ("Pair::left", "more", "src/main.dz:6:16"),
    ] {
        let why = fails(&dir, &["rename", what, new]);
        assert!(why.contains("nothing changed") && why.contains(at), "{what} to {new}: {why}");
        assert_eq!(read(&dir, "src/main.dz"), text);
    }
    prints(&dir, &["rename", "src/main.dz:13:inner", "outermost"]);
    let now = read(&dir, "src/main.dz");
    assert_eq!(now, text.replace("inner", "outermost"));
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_rename_that_would_not_check_writes_nothing() {
    let dir = project("refused");
    let taken = fails(&dir, &["rename", "Player", "Enemy"]);
    assert!(taken.contains("nothing changed"), "{taken}");
    assert_eq!(read(&dir, "src/main.dz"), MAIN);
    // `std`'s names are not the project's to change, and a keyword is no name.
    let std = fails(&dir, &["rename", "List::len", "size"]);
    assert!(std.contains("cannot be edited"), "{std}");
    assert!(fails(&dir, &["rename", "twice", "struct"]).contains("is a keyword"));
    assert_eq!(read(&dir, "math/lib.dz"), LIB);
    std::fs::remove_dir_all(dir).unwrap();
}

/// T-1652: a project reached through a link is shown by the paths it was given, its C headers' too,
/// which libclang names by where they really are.
#[test]
fn a_header_is_shown_from_the_project_however_it_was_reached() {
    let dir = project("linked");
    for (path, text) in [
        (
            "real/dazzle.toml",
            "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             snd = { cpp = \"snd\" }\n\n[build]\noutput = \"executable\"\n\n\
             [cpp.libs.snd]\nroot = \"snd\"\ninclude_dirs = [\".\"]\nimport = [\"snd.h\"]\n",
        ),
        ("real/src/main.dz", "on start() {\n    println!(\"{}\", snd::loudness(2))\n}\n"),
        ("real/snd/snd.h", "int loudness(int n);\n"),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    let (real, link) = (dir.join("real"), dir.join("link"));
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &link).unwrap();
    // A junction, which needs no right that a link of Windows' other kind does.
    #[cfg(windows)]
    assert!(Command::new("cmd")
        .args(["/c", "mklink", "/J"])
        .args([&link, &real])
        .output()
        .unwrap()
        .status
        .success());
    let said = prints(&dir, &["query", "snd::loudness", "--path", "link"]);
    assert!(said.starts_with("declared at snd/snd.h:1:5\n"), "{said}");
    let _ = std::fs::remove_dir(&link).or_else(|_| std::fs::remove_file(&link));
    std::fs::remove_dir_all(dir).unwrap();
}

/// T-1638: a name as the program writes it, by what its manifest calls the dependency: a binding
/// whose types are in a core of its own, and a C library.
#[test]
fn a_name_is_asked_about_as_the_program_writes_it() {
    let dir = project("written");
    for (path, text) in [
        (
            "dazzle.toml",
            "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             rl = { path = \"paint\" }\nsnd = { cpp = \"snd\" }\nstd = { open = true }\n\n\
             [build]\noutput = \"executable\"\n\n\
             [cpp.libs.snd]\nroot = \"snd\"\ninclude_dirs = [\".\"]\nsources = [\"snd.c\"]\n\
             import = [\"snd.h\"]\n",
        ),
        (
            "src/main.dz",
            "struct Game {\n    pub window: rl::Window\n}\n\non start() {\n    \
             let game = Game{ window: rl::Window::open(3) }\n    \
             println!(\"{} {}\", game.window.width, snd::loudness(2))\n}\n",
        ),
        (
            "paint/dazzle.toml",
            "[module]\nname = \"paint\"\nsources = [\"*.dz\"]\n\n[dependencies]\n\
             core = { path = \"core\", export = [\"Window\"] }\n",
        ),
        ("paint/paint.dz", "pub fn red() -> i32 {\n    return 1\n}\n"),
        ("paint/core/dazzle.toml", "[module]\nname = \"paint_core\"\nsources = [\"*.dz\"]\n"),
        (
            "paint/core/window.dz",
            "pub struct Window {\n    pub width: i32\n\n    pub fn open(width: i32) -> Window \
             {\n        return .{ width: width }\n    }\n}\n",
        ),
        ("snd/snd.h", "/* How loud. */\nint loudness(int n);\nint mute(void);\n"),
        ("snd/snd.c", "int loudness(int n) { return n; }\nint mute(void) { return 0; }\n"),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    prints(&dir, &["check"]);

    let uses = prints(&dir, &["query", "references", "rl::Window"]);
    assert!(uses.contains("paint/core/window.dz:1:12  (declaration)\n"), "{uses}");
    assert!(uses.contains("src/main.dz:2:21  in game::Game::window\n"), "{uses}");
    assert!(uses.contains("src/main.dz:6:34  in game::on start\n"), "{uses}");
    let open = prints(&dir, &["query", "rl::Window::open"]);
    assert!(open.contains("pub fn open(width: i32) -> Window"), "{open}");
    assert_eq!(prints(&dir, &["query", "Window::open"]), open);

    // What a C header declares, used and not.
    let c = prints(&dir, &["query", "references", "snd::loudness"]);
    assert!(c.contains("snd/snd.h:2:5  (declaration)\n"), "{c}");
    assert!(c.contains("src/main.dz:7:47  in game::on start\n"), "{c}");
    assert!(c.ends_with("2 places\n"), "{c}");
    let c = prints(&dir, &["query", "snd::mute"]);
    assert!(c.starts_with("declared at snd/snd.h:3:5\n") && c.contains("mute"), "{c}");

    // The dependency itself, in the project's own files.
    let what = prints(&dir, &["query", "rl"]);
    assert!(what.contains("dependency") && what.contains("module `paint`"), "{what}");
    let uses = prints(&dir, &["query", "references", "rl"]);
    assert!(uses.contains("dazzle.toml:6:1  (declaration)\n"), "{uses}");
    assert!(uses.contains("src/main.dz:2:17  in game::Game::window\n"), "{uses}");
    assert!(uses.ends_with("3 places\n"), "{uses}");

    let key = fails(&dir, &["rename", "rl", "paint"]);
    assert!(key.contains("its key in `dazzle.toml`"), "{key}");
    for name in ["snd::loudness", "snd::mute"] {
        let c = fails(&dir, &["rename", name, "volume"]);
        assert!(c.contains("snd.h`, which is not Dazzle's to change"), "{c}");
    }
    prints(&dir, &["rename", "rl::Window::open", "create"]);
    assert!(read(&dir, "src/main.dz").contains("rl::Window::create(3)"));
    std::fs::remove_dir_all(dir).unwrap();
}

/// What a game touches outside itself is listed by kind, each at the line that reaches it: through
/// `std`'s own code and through a library's exports, and C code is said to do anything.
#[test]
fn uses_says_what_a_project_touches_and_where() {
    let dir = std::env::temp_dir().join(format!("dz-query-uses-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let main = "struct Unit {
    pub hp: i32 = 5

    pub fn hit(&mut self) {
        hp -= Random::range(1, 3)
    }
}

fn save_score(score: i32) !-> void {
    let text = format!(\"{}\", score)
    File::write_text(&Path(\"score.txt\"), text.as_str()) or return
    let store = st::Store(\"b.txt\")
    store.save(text.as_str()) or return
}

fn wait_a_bit() {
    Time::sleep(Duration::from_millis(1))
}

on start() !-> void {
    let mut units = List<Unit>()
    units.push(Unit{})
    parallel for &mut u in units {
        u.hit()
    }
    for &u in units {
        println!(\"{}\", u.hp)
    }
    save_score(3) or return
    let _ = snd::loudness(2)
    let mut t = spawn(wait_a_bit)
    t.join()
    Process(Process::env(\"SHELL\") or String(\"sh\")).arg(\"-c\").run() or return
    let mut rng = Rng(42)
    println!(\"{} {}\", io::read_line() or String(), rng.range(1, 6))
}
";
    for (path, text) in [
        (
            "dazzle.toml",
            "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
             st = { path = \"st\" }\nsnd = { cpp = \"snd\" }\nstd = { open = true }\n\n\
             [build]\noutput = \"executable\"\n\n[cpp.libs.snd]\nimport = [\"snd.h\"]\n\
             include_dirs = [\"snd\"]\nsources = [\"snd/snd.c\"]\n",
        ),
        ("src/main.dz", main),
        // What `st` exports is another module's, which is its own business.
        (
            "st/dazzle.toml",
            "[module]\nname = \"store\"\nsources = [\"*.dz\"]\n\n[dependencies]\n\
             core = { path = \"core\", export = [\"Store\"] }\n",
        ),
        ("st/st.dz", "pub fn version() -> i32 {\n    return 1\n}\n"),
        (
            "st/core/dazzle.toml",
            "[module]\nname = \"store_core\"\nsources = [\"*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\n",
        ),
        (
            "st/core/core.dz",
            "pub struct Store {\n    pub path: String\n\n    pub Store(path: &str) {\n        \
             self.path = String(path)\n    }\n\n    pub fn save(&self, text: &str) !-> void {\n        \
             File::write_text(&Path(path.as_str()), text) or return\n    }\n}\n",
        ),
        ("snd/snd.h", "/* How loud. */\nint loudness(int n);\n"),
        ("snd/snd.c", "int loudness(int n) { return n; }\n"),
    ] {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    prints(&dir, &["check"]);

    // `println!`, a seeded `Rng` and a list's own work are nothing outside the program.
    let uses = prints(&dir, &["query", "uses"]);
    assert_eq!(
        uses,
        "files
    src/main.dz:11:5  File::write_text  in game::save_score

other programs
    src/main.dz:33:5  Process::run  in game::on start

the environment
    src/main.dz:33:13  Process::env  in game::on start

the input
    src/main.dz:35:23  io::read_line  in game::on start

threads
    src/main.dz:23:5   parallel      in game::on start
    src/main.dz:31:17  spawn         in game::on start
    src/main.dz:32:5   Thread::join  in game::on start

the time
    src/main.dz:17:5  Time::sleep  in game::wait_a_bit

randomness
    src/main.dz:5:15  Random::range  in game::Unit::hit

C code, which may do anything
    src/main.dz:30:13  snd::loudness  in game::on start

libraries
    st  2 places  touches files
"
    );
    let json = prints(&dir, &["query", "uses", "--format=json"]);
    let json: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(json["places"].as_array().unwrap().len(), 10, "{json}");
    assert_eq!(json["places"][9]["touches"], "c", "{json}");
    assert_eq!(json["libraries"][0]["touches"][0], "files", "{json}");

    let of = "st::Store
    src/main.dz:12:21  in game::save_score
st::Store::save
    src/main.dz:13:11  in game::save_score
2 places
";
    assert_eq!(prints(&dir, &["query", "uses", "st"]), of);
    let c = prints(&dir, &["query", "uses", "snd"]);
    assert_eq!(c, "snd::loudness\n    src/main.dz:30:18  in game::on start\n1 place\n");
    let none = fails(&dir, &["query", "uses", "save_score"]);
    assert!(none.contains("has `snd`, `st`"), "{none}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_program_that_touches_nothing_says_so() {
    let dir = std::env::temp_dir().join(format!("dz-query-nothing-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"game\"\nsources = [\"*.dz\"]\n\n[dependencies]\nstd = { open = true }\n\n\
         [build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("main.dz"), "on start() {\n    println!(\"hello\")\n}\n").unwrap();
    let uses = prints(&dir, &["query", "uses"]);
    assert_eq!(uses, "nothing outside the program, and no library\n");
    std::fs::remove_dir_all(dir).unwrap();
}
