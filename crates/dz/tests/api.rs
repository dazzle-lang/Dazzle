//! `dz api` (T-0061): the signatures an agent or a person would otherwise guess, for `std`,
//! a project's own modules, its Dazzle dependencies and an imported C header.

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

/// An empty folder, so `dz api` there has no project to read.
fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-api-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn project(name: &str, files: &[(&str, &str)]) -> PathBuf {
    let dir = scratch(name);
    for (path, text) in files {
        let path = dir.join(path);
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    dir
}

#[test]
fn std_is_answered_from_anywhere() {
    let dir = scratch("std");
    let index = prints(&dir, &["api"]);
    assert!(index.starts_with("std "), "only std, not the stand-in project: {index}");

    let file = prints(&dir, &["api", "File"]);
    assert!(file.starts_with("std::File "), "{file}");
    assert!(file.contains("\npub struct File\n"), "{file}");
    assert!(file.contains("    pub fn read_text(path: &Path) !-> String\n"), "{file}");
    assert!(!file.contains("m_handle"), "a private field: {file}");
    assert!(!file.contains("fn drop("), "never written as a call: {file}");

    let one = prints(&dir, &["api", "File::read_text"]);
    assert!(one.contains("pub fn read_text(path: &Path) !-> String\n"), "{one}");
    assert!(one.contains("/// The whole file as text"), "{one}");
    assert_eq!(prints(&dir, &["api", "std::File::read_text"]), one);

    // A module inside it, by its own name or its path (D-0283).
    let io = prints(&dir, &["api", "io"]);
    assert!(io.starts_with("std::io: "), "{io}");
    assert!(io.contains("\npub fn read_line() -> String?  // The next line"), "{io}");
    assert!(!io.contains("input_read"), "a private function: {io}");
    assert_eq!(prints(&dir, &["api", "std::io"]), io);
    let line = prints(&dir, &["api", "io::read_line"]);
    assert!(line.starts_with("std::io::read_line "), "{line}");

    // A built-in type's methods are written in `impl`s and trait defaults.
    let text = prints(&dir, &["api", "str"]);
    assert!(text.contains("fn split_whitespace(&self) -> SplitWhitespace"), "{text}");
    // So are a method's own, asked for alone.
    let found = prints(&dir, &["api", "split_whitespace"]);
    assert!(found.contains("std::str::split_whitespace\n"), "{found}");

    let list = prints(&dir, &["api", "std"]);
    assert!(list.contains("\npub struct List<view T>  // "), "{list}");

    let search = prints(&dir, &["api", "search", "read", "text"]);
    assert!(search.starts_with("std::File::read_text\n"), "a name first: {search}");

    // What a built-in type gets from a trait the language gives it, with no `impl` written
    // (T-0414): `f32`'s `sin` is `Float`'s, `i32`'s `cmp` is `Ord`'s.
    let f32 = prints(&dir, &["api", "f32"]);
    // `Mul`: `std` implements `Mul<Vec2>` and the others for `f32`, `2.0 * v` (T-0753).
    assert!(
        f32.contains("\nimplements Eq, Float, FloatBits, Format, Mul, Number, Ord, Serialize\n"),
        "{f32}"
    );
    assert!(f32.contains("    fn sin(&self) -> Self\n"), "{f32}");
    assert!(f32.contains("    fn clamp(&self, lo: Self, hi: Self) -> Self\n"), "{f32}");
    assert!(!f32.contains("fn add("), "an operator is written as one: {f32}");
    let i32 = prints(&dir, &["api", "i32"]);
    assert!(i32.contains("    fn cmp(&self, rhs: &Self) -> Ordering\n"), "{i32}");
    assert!(!i32.contains("fn sin("), "{i32}");
    // And a word its comment says, not its name.
    let tangent = prints(&dir, &["api", "search", "tangent"]);
    assert!(tangent.starts_with("std::Float::tan\n"), "{tangent}");

    // Nothing has every word: the most of them first, then fewer, and `seconds` finds
    // `secs` (T-0415).
    let partly = prints(&dir, &["api", "search", "seconds", "since", "instant"]);
    assert!(partly.starts_with("nothing says all 3 of those words; these say 2"), "{partly}");
    let since = partly.find("std::Instant::since\n").expect(&partly);
    let secs = partly.find("std::Duration::as_secs_f32\n").expect(&partly);
    assert!(since < secs, "two words before one: {partly}");
    let none = prints(&dir, &["api", "search", "zzzzqqqq"]);
    assert!(none.starts_with("nothing says any of those words"), "{none}");

    let (ok, missing) = dz(&dir, &["api", "NoSuchThing"]);
    assert!(!ok && missing.contains("dz api search NoSuchThing"), "{missing}");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn a_projects_own_modules_dependencies_and_c_header() {
    let dir = project(
        "project",
        &[
            (
                "dazzle.toml",
                "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n\
                 [dependencies]\nshapes = { path = \"shapes\" }\nc = { cpp = \"mini\" }\n\
                 std = { open = true }\n\n\
                 [cpp.libs.mini]\nimport = [\"mini.h\"]\ninclude_dirs = [\"vendor\"]\n\n\
                 [build]\noutput = \"executable\"\n",
            ),
            (
                "src/main.dz",
                "struct Player {\n    health: i32 = 3\n\n    /// Take a hit.\n    \
                 fn hit(&mut self) {\n        health -= 1\n    }\n}\n\non start() {}\n",
            ),
            (
                "vendor/mini.h",
                "typedef struct { int x; int y; } Point;\n\
                 /** @brief The distance. */\nint manhattan(Point a, Point b);\n\
                 #define LIMIT 10\n\
                 float lerp(float a, float b, float t);\n\
                 #define SINGLE_STEP 1\n",
            ),
            ("shapes/dazzle.toml", "[module]\nname = \"shapes\"\nsources = [\"*.dz\"]\n"),
            (
                "shapes/lib.dz",
                "pub struct Square {\n    pub side: f32\n    id: i32\n\n    \
                 pub fn area(&self) -> f32 {\n        return side * side\n    }\n\n    \
                 fn hidden(&self) {}\n}\n\nfn internal() {}\n\n\
                 pub union Shape {\n    Dot\n    Round{ r: f32 }\n\n    \
                 pub fn covers(&self) -> bool {\n        return true\n    }\n\n    \
                 fn secret(&self) {}\n}\n",
            ),
        ],
    );
    // The project's own declarations are all listed, private or not.
    let player = prints(&dir, &["api", "Player"]);
    assert!(player.starts_with("game::Player   (src/main.dz:1)\n"), "{player}");
    assert!(player.contains("    health: i32 = 3\n"), "{player}");
    assert!(player.contains("    fn hit(&mut self)\n        // Take a hit.\n"), "{player}");

    // A dependency's private ones are not.
    let square = prints(&dir, &["api", "shapes::Square"]);
    assert!(square.contains("    pub side: f32\n"), "{square}");
    assert!(square.contains("    pub fn area(&self) -> f32\n"), "{square}");
    assert!(!square.contains("hidden") && !square.contains("id: i32"), "{square}");
    assert!(!prints(&dir, &["api", "shapes"]).contains("internal"));
    // A union's variants and its methods, which are among them (T-0857).
    let shape = prints(&dir, &["api", "shapes::Shape"]);
    assert!(shape.contains("Round{ r: f32 }"), "{shape}");
    assert!(shape.contains("    pub fn covers(&self) -> bool\n"), "{shape}");
    assert!(!shape.contains("secret"), "{shape}");

    let c = prints(&dir, &["api", "c"]);
    assert!(c.contains("fn manhattan(a: Point, b: Point) -> i32  // The distance.\n"), "{c}");
    assert!(c.contains("struct Point { x: i32, y: i32 }\n"), "{c}");
    assert!(c.contains("\nconst LIMIT\n"), "{c}");

    // `std` before a header when they fit as well, and a whole name before part of one:
    // a header's `lerp` after `Float::lerp`, and `SINGLE_STEP` after `sin` (T-0414).
    let lerp = prints(&dir, &["api", "search", "lerp"]);
    assert!(lerp.starts_with("std::Float::lerp\n"), "{lerp}");
    assert!(lerp.contains("\nc::lerp\n"), "{lerp}");
    let sin = prints(&dir, &["api", "search", "sin"]);
    assert!(sin.starts_with("std::Float::sin\n"), "{sin}");

    let json = prints(&dir, &["api", "--format=json", "Player::hit"]);
    assert!(json.contains("\"path\":\"game::Player::hit\""), "{json}");
    assert!(json.contains("\"signature\":\"fn hit(&mut self)\""), "{json}");
    assert!(json.contains("\"file\":\"src/main.dz\"") && json.contains("\"line\":5"), "{json}");

    // From outside the project, by its path.
    let outside = scratch("outside");
    let path = dir.to_str().unwrap();
    assert_eq!(prints(&outside, &["api", "--path", path, "Player"]), player);
    std::fs::remove_dir_all(outside).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
}

/// A header's declaration that the import left out is named with its reason, wherever a
/// program or a person meets its absence (T-0015): its error says why and offers no "did you
/// mean", and `dz api` lists it after what was brought. One of each kind: a static data
/// member that is not constant, a field and a method of a type its class keeps private,
/// functions taking and returning standard library types, whose help is the shim to write
/// (D-0147), and a variadic that is not printf's kind. And one that is brought: an operator,
/// whose trait asks for `unsafe` as any method of a recipe without `keeps` does (T-0358).
#[test]
fn what_a_header_left_out_is_named_with_its_reason() {
    let dir = project(
        "left-out",
        &[
            (
                "dazzle.toml",
                "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n\
                 [dependencies]\nlib = { cpp = \"lo\" }\nstd = { open = true }\n\n\
                 [cpp.libs.lo]\nimport = [\"lo.hpp\"]\ninclude_dirs = [\"vendor\"]\n",
            ),
            (
                "src/main.dz",
                "fn poke(b: &mut lib::lo::Box) {\n    let made = lib::lo::Box::made\n    \
                 let inner = b.inner()\n    let last = b.last\n    let r = lib::lo::ramp(3)\n    \
                 lib::lo::greet(\"ada\")\n    lib::lo::logv(1, 2)\n    let both = b + b\n}\n\non start() {}\n",
            ),
            (
                // `std::vector` and `std::string` declared rather than included, so the test
                // reads no host's standard library.
                "vendor/lo.hpp",
                "namespace std {\n\
                 template <class T> class vector;\n\
                 template <class C> class basic_string;\n\
                 using string = basic_string<char>;\n\
                 }\n\
                 namespace lo {\n\
                 class Box {\n    struct Inner { int a; };\npublic:\n    static int made;\n    \
                 Box operator+(const Box& other) const;\n    Inner inner() const;\n    \
                 int size;\n    Inner last;\n};\n\
                 std::vector<float> ramp(int n);\n\
                 int greet(const std::string& who, Box* box);\n\
                 void logv(int level, ...);\n\
                 }\n",
            ),
        ],
    );
    let (ok, errors) = dz(&dir, &["check", "."]);
    assert!(!ok);
    insta::assert_snapshot!("left_out_errors", errors);

    let module = prints(&dir, &["api", "lib"]);
    let section = module.split_once("left out of the import:\n").map(|(_, s)| s).unwrap_or("");
    insta::assert_snapshot!("left_out_api", section);

    let class = prints(&dir, &["api", "lib::Box"]);
    assert!(class.contains("\n    made  // a static data member"), "{class}");
    assert!(!class.contains("ramp"), "a free function is not the class's: {class}");
    std::fs::remove_dir_all(dir).unwrap();
}

/// `[cpp.instantiate]` refuses a template of C++'s standard library, on the manifest's line
/// (D-0147, spec §15.4): its types do not cross into Dazzle.
#[test]
fn a_standard_library_template_is_not_instantiated() {
    let dir = project(
        "instantiate-std",
        &[
            (
                "dazzle.toml",
                "[module]\nname = \"game\"\nsources = [\"src/*.dz\"]\n\n\
                 [dependencies]\nlib = { cpp = \"lo\" }\n\n\
                 [cpp.libs.lo]\nimport = [\"lo.hpp\"]\ninclude_dirs = [\"vendor\"]\n\n\
                 [cpp.instantiate]\n\"std::vector<float>\" = \"Floats\"\n\
                 \"::std::string\" = \"Text\"\n",
            ),
            ("src/main.dz", "on start() {}\n"),
            ("vendor/lo.hpp", "int twice(int x);\n"),
        ],
    );
    let (ok, errors) = dz(&dir, &["check", "."]);
    assert!(!ok);
    assert_eq!(errors.matches("error[DZ0009]").count(), 2, "{errors}");
    assert!(errors.contains("dazzle.toml:13:1"), "on the key's line: {errors}");
    std::fs::remove_dir_all(dir).unwrap();
}
