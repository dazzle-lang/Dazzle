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

    let (ok, missing) = dz(&dir, &["api", "Nothing"]);
    assert!(!ok && missing.contains("dz api search Nothing"), "{missing}");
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
                 fn hit(&mut self) {\n        health -= 1\n    }\n}\n\nfn main() {}\n",
            ),
            (
                "vendor/mini.h",
                "typedef struct { int x; int y; } Point;\n\
                 /** @brief The distance. */\nint manhattan(Point a, Point b);\n\
                 #define LIMIT 10\n",
            ),
            ("shapes/dazzle.toml", "[module]\nname = \"shapes\"\nsources = [\"*.dz\"]\n"),
            (
                "shapes/lib.dz",
                "pub struct Square {\n    pub side: f32\n    id: i32\n\n    \
                 pub fn area(&self) -> f32 {\n        return side * side\n    }\n\n    \
                 fn hidden(&self) {}\n}\n\nfn internal() {}\n",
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

    let c = prints(&dir, &["api", "c"]);
    assert!(c.contains("fn manhattan(a: Point, b: Point) -> i32  // The distance.\n"), "{c}");
    assert!(c.contains("struct Point { x: i32, y: i32 }\n"), "{c}");
    assert!(c.contains("\nconst LIMIT\n"), "{c}");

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
