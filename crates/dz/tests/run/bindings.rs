//! `dz bind`: a recipe drafted from a header, and kept up with it.

use super::*;

/// D-0173, T-0679: `dz bind` writes a binding for a C library from its header. What the types
/// show is safe is a plain call, and runs; the rest is set apart under `#[review]`, listed
/// when the binding is checked and refused where a program calls it.
#[test]
fn a_binding_is_generated_from_a_header() {
    let header = "#pragma once\n#include <stdarg.h>\n\
                  typedef struct Vec2 { float x; float y; } Vec2;\n\
                  typedef struct Shade { unsigned char r; unsigned char g; unsigned char b; \
                  unsigned char a; } Shade;\n\
                  typedef struct Buffer { int len; int *data; } Buffer;\n\
                  typedef void (*LogFn)(int level, const char *text, va_list args);\n\
                  #define RED (Shade){ 230, 41, 55, 255 }   // A red\n\
                  int add(int a, int b);   // Adds two numbers\n\
                  Vec2 scale(Vec2 v, float by);\n\
                  int brightness(Shade s);\n\
                  int text_len(const char *text);\n\
                  void set_title(const char *title);\n\
                  Buffer make_buffer(int len);\n\
                  void free_buffer(Buffer b);\n\
                  void fill(int *data, int count);\n\
                  void set_log(LogFn f);\n\
                  long ticks(void);\n\
                  void wait_for(long ms);\n\
                  typedef struct Event { int type; int view; } Event;\n\
                  int first_type(Event e);\n\
                  int Tick(void);\n\
                  int tick(void);\n\
                  void vlog(const char *fmt, va_list args);\n\
                  void each(const char *(*name_of)(int i));\n";
    let source = "#include \"lib.h\"\n#include <stdlib.h>\n#include <string.h>\n\
                  static const char *title;\n\
                  int add(int a, int b) { return a + b; }\n\
                  Vec2 scale(Vec2 v, float by) { Vec2 r = { v.x * by, v.y * by }; return r; }\n\
                  int brightness(Shade s) { return s.r + s.g + s.b; }\n\
                  int text_len(const char *text) { return (int)strlen(text); }\n\
                  void set_title(const char *t) { title = t; }\n\
                  Buffer make_buffer(int len) { Buffer b = { len, calloc(len, sizeof(int)) }; \
                  return b; }\n\
                  void free_buffer(Buffer b) { free(b.data); }\n\
                  void fill(int *data, int count) { for (int i = 0; i < count; i++) data[i] = i; }\n\
                  void set_log(LogFn f) { (void)f; (void)title; }\n\
                  long ticks(void) { return 7; }\n\
                  void wait_for(long ms) { (void)ms; }\n\
                  int first_type(Event e) { return e.type; }\n\
                  int Tick(void) { return 1; }\n\
                  int tick(void) { return 2; }\n\
                  void vlog(const char *fmt, va_list args) { (void)fmt; (void)args; }\n\
                  void each(const char *(*name_of)(int i)) { (void)name_of; }\n";
    let dir = scratch(
        "dz_bind_header",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = [\"set_title\"]\n",
        "on start() {\n    println!(\"{}\", lib::add(1, 2))\n}\n",
    );
    std::fs::write(dir.join("lib.h"), header).unwrap();
    std::fs::write(dir.join("lib.c"), source).unwrap();
    let out =
        Command::new(dz()).args(["bind", "lib", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success(), "{said}");
    // Into another project's folder, or its own, it writes nothing (T-0847).
    let other = dir.join("other");
    std::fs::create_dir_all(&other).unwrap();
    std::fs::write(other.join("dazzle.toml"), "[module]\nname = \"other\"\n").unwrap();
    for (at, kept) in [(&other, "name = \"other\""), (&dir, "name = \"app\"")] {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .args(["--out", at.to_str().unwrap()])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert!(!out.status.success() && said.contains("another project"), "{said}");
        assert!(std::fs::read_to_string(at.join("dazzle.toml")).unwrap().contains(kept));
        assert!(!at.join("src/lib.dz").exists());
    }
    let binding = dir.join("bindings/lib");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    let text = std::fs::read_to_string(binding.join("src/lib.dz")).unwrap();
    // A struct of numbers is the binding's own; one holding a pointer is the library's; one
    // that is only a vector is std's, converted at each call (T-0751).
    assert!(text.contains("pub struct Shade {"), "{text}");
    assert!(!text.contains("pub struct Vec2 {"), "{text}");
    assert!(text.contains("pub fn scale(v: Vec2, by: f32) -> Vec2 {"), "{text}");
    assert!(manifest.contains("\"Buffer\""), "{manifest}");
    // A callback type taking a `va_list` is left out, read as the header writes it, whose
    // canonical type differs on each system (T-0709).
    assert!(!manifest.contains("\"LogFn\"") && !text.contains("LogFn"), "{manifest}\n{text}");
    // The library's paths lead back to it from the binding.
    assert!(manifest.contains("root         = \"../..\""), "{manifest}");
    assert!(text.contains("/// A red\npub const RED: Shade = Shade{"), "{text}");
    assert!(text.contains("/// Adds two numbers"), "{text}");
    assert!(text.contains("pub fn add(a: i32, b: i32) -> i32 {"), "{text}");
    assert!(text.contains("pub fn set_title(title: const &cstr) {"), "{text}");
    // A C `long` is 32 bits on Windows and the web, 64 elsewhere: a result is widened to
    // `i64`, which holds either, and an argument is set apart.
    assert!(text.contains("pub fn ticks() -> i64 {\n    return native::ticks() as i64"), "{text}");
    // A field named as a word Dazzle keeps, or one that begins a member, takes a `_`.
    assert!(text.contains("pub type_: i32") && text.contains("pub view_: i32"), "{text}");
    // Two C names Dazzle would spell alike: the second keeps its C name.
    assert!(
        text.contains("pub fn tick() -> i32 {") && text.contains("pub fn Tick() -> i32 {")
            || text.contains("pub fn Tick() -> i32 {") && text.contains("pub fn tick() -> i32 {"),
        "{text}"
    );
    assert!(text.contains("Named as C names it: `tick` is also `Tick`."), "{text}");
    // A `va_list` is nothing Dazzle can make: not bound, and said so.
    assert!(text.contains("// Not bound: `set_log`, `vlog`, which take a `va_list`"), "{text}");
    assert!(!text.contains("pub fn vlog(") && !text.contains("pub fn set_log("), "{text}");
    // A callback the header gives no name, returning a pointer, held as an address.
    assert!(text.contains("pub fn each(name_of: ^void) {"), "{text}");
    for apart in ["make_buffer", "free_buffer", "fill", "wait_for", "each"] {
        let at = text.find(&format!("pub fn {apart}(")).unwrap();
        assert!(text[..at].trim_end().lines().last().unwrap().starts_with("#[review("), "{apart}");
    }
    assert!(text.contains("take a slice, `[]mut i32`, and pass its length"), "{text}");
    assert!(text.contains("it is that type's `drop`"), "{text}");
    // A second run, the header as it was, keeps what the first wrote and adds nothing.
    let out =
        Command::new(dz()).args(["bind", "lib", "--path", dir.to_str().unwrap()]).output().unwrap();
    assert!(String::from_utf8_lossy(&out.stdout).contains("added 0 functions"), "{out:?}");
    assert_eq!(std::fs::read_to_string(binding.join("src/lib.dz")).unwrap(), text);
    assert!(!binding.join("src/added.dz").exists());
    // Checking the binding is the list of what awaits review, and nothing else.
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(checked.matches("warning[DZ0328]").count(), 5, "{checked}");
    assert_eq!(checked.matches("warning[").count() + checked.matches("error[").count(), 5);
    // A program on the binding: what is plain runs, warning-clean C included.
    let app = |main: &str| {
        std::fs::write(
            dir.join("dazzle.toml"),
            "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nlib = { path = \"bindings/lib\" }\n",
        )
        .unwrap();
        std::fs::write(dir.join("src/main.dz"), main).unwrap();
        Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap()
    };
    let out = app("on start() {\n    lib::set_title(\"t\")\n    \
                   let v = lib::scale(Vec2{ x: 1, y: 2 }, 3)\n    \
                   println!(\"{} {} {} {} {}\", lib::add(1, 2), v.y, lib::brightness(lib::RED), \
                   lib::text_len(\"four\"), lib::ticks())\n    \
                   println!(\"{} {} {}\", lib::Tick(), lib::tick(), \
                   lib::first_type(lib::Event{ type_: 9, view_: 0 }))\n}\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "3 6 326 4 7\n1 2 9");
    assert!(!stderr.contains("warning"), "{stderr}");
    let out = app("on start() {\n    lib::wait_for(3)\n}\n");
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(stderr.contains("error[DZ0327]: `wait_for` has not been reviewed yet"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz bind` drafts `std`'s vector for a library struct that is only one (spec §15.2,
/// D-0173 point 6, T-0751): two to four fields of one type, `f32` or `i32`, named `x, y`,
/// `x, y, z` or `x, y, z, w`, and a quaternion by its name. Each crosses converted field by
/// field, so the values come back right; a pointer to one is set apart, since many go to C
/// uncopied only where a test holds the layouts alike. A struct of any other shape stays
/// the binding's own, and a rerun adds nothing.
#[test]
fn a_binding_drafts_std_s_vectors() {
    let dir = scratch(
        "dz_bind_vectors",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = []\n",
        "on start() {\n}\n",
    );
    std::fs::write(
        dir.join("lib.h"),
        "typedef struct V2 { float x, y; } V2;\n\
         typedef struct P2 { int x, y; } P2;\n\
         typedef struct V3 { float x, y, z; } V3;\n\
         typedef struct V4 { float x, y, z, w; } V4;\n\
         typedef struct Quaternion { float x, y, z, w; } Quaternion;\n\
         typedef struct I4 { int x, y, z, w; } I4;\n\
         typedef struct Mixed { float x; int y; } Mixed;\n\
         typedef struct Size { float w, h; } Size;\n\
         typedef struct Yx { float y, x; } Yx;\n\
         typedef struct D2 { double x, y; } D2;\n\
         typedef struct Bits { int x : 4; int y : 4; } Bits;\n\
         typedef struct Seg { V2 a; V2 b; } Seg;\n\
         V2 v2_add(V2 a, V2 b);\n\
         P2 p2_flip(P2 p);\n\
         V3 v3_scale(V3 v, float k);\n\
         float v4_sum(V4 v);\n\
         Quaternion q_conj(Quaternion q);\n\
         Seg seg_swap(Seg s);\n\
         int i4_sum(I4 v);\n\
         float size_area(Size s);\n\
         float yx_first(Yx v);\n\
         double d2_sum(D2 v);\n\
         int bits_sum(Bits b);\n\
         float mixed_sum(Mixed m);\n\
         float first_x(const V2 *ps, int n);\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("lib.c"),
        "#include \"lib.h\"\n\
         V2 v2_add(V2 a, V2 b) { V2 r = { a.x + b.x, a.y + b.y }; return r; }\n\
         P2 p2_flip(P2 p) { P2 r = { p.y, p.x }; return r; }\n\
         V3 v3_scale(V3 v, float k) { V3 r = { v.x * k, v.y * k, v.z * k }; return r; }\n\
         float v4_sum(V4 v) { return v.x + v.y + v.z + v.w; }\n\
         Quaternion q_conj(Quaternion q) { Quaternion r = { -q.x, -q.y, -q.z, q.w }; return r; }\n\
         Seg seg_swap(Seg s) { Seg r = { s.b, s.a }; return r; }\n\
         int i4_sum(I4 v) { return v.x + v.y + v.z + v.w; }\n\
         float size_area(Size s) { return s.w * s.h; }\n\
         float yx_first(Yx v) { return v.y; }\n\
         double d2_sum(D2 v) { return v.x + v.y; }\n\
         int bits_sum(Bits b) { return b.x + b.y; }\n\
         float mixed_sum(Mixed m) { return m.x + (float)m.y; }\n\
         float first_x(const V2 *ps, int n) { return n > 0 ? ps[0].x : 0; }\n",
    )
    .unwrap();
    let bind = || {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .output()
            .unwrap();
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr)
    };
    let said = bind();
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    let binding = dir.join("bindings/lib");
    let text = std::fs::read_to_string(binding.join("src/lib.dz")).unwrap();
    for (c, dz) in [
        ("pub fn v2_add(a: Vec2, b: Vec2) -> Vec2 {", "V2"),
        ("pub fn p2_flip(p: Vec2i) -> Vec2i {", "P2"),
        ("pub fn v3_scale(v: Vec3, k: f32) -> Vec3 {", "V3"),
        ("pub fn v4_sum(v: Vec4) -> f32 {", "V4"),
        ("pub fn q_conj(q: Quat) -> Quat {", "Quaternion"),
    ] {
        assert!(text.contains(c), "{c}\n{text}");
        assert!(!text.contains(&format!("pub struct {dz} {{")), "{dz}\n{text}");
    }
    // A struct holding vectors is the binding's own, its fields std's.
    assert!(text.contains("pub struct Seg {\n    pub a: Vec2\n    pub b: Vec2\n}"), "{text}");
    // Not a vector: four `i32`s (std has no `Vec4i`), two types, other names, another order,
    // `double`s, bit-fields.
    for own in ["I4", "Mixed", "Size", "Yx", "D2"] {
        assert!(text.contains(&format!("pub struct {own} {{")), "{own}\n{text}");
    }
    assert!(!text.contains("bits_sum(b: Vec2i)"), "{text}");
    // A pointer to many is the review's: uncopied only once a test holds the layouts alike.
    let at = text.find("pub fn first_x(").unwrap();
    assert!(text[..at].contains("Many `Vec2` go to C uncopied only once a test"), "{text}");
    // A rerun adds nothing.
    let again = bind();
    assert!(again.contains("added 0 functions"), "{again}");
    assert_eq!(std::fs::read_to_string(binding.join("src/lib.dz")).unwrap(), text);
    // A program on the draft: each value crosses and comes back right, in warning-clean C.
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { path = \"bindings/lib\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        "on start() {\n    \
         let v = lib::v2_add(Vec2{ x: 1, y: 2 }, Vec2{ x: 10, y: 20 })\n    \
         let p = lib::p2_flip(Vec2i{ x: 3, y: 4 })\n    \
         let w = lib::v3_scale(Vec3{ x: 1, y: 2, z: 3 }, 2)\n    \
         let q = lib::q_conj(Quat{ x: 1, y: 2, z: 3, w: 4 })\n    \
         let s = lib::seg_swap(lib::Seg{ a: Vec2{ x: 1, y: 2 }, b: Vec2{ x: 5, y: 6 } })\n    \
         println!(\"{} {} {} {} {} {}\", v.x, v.y, p.x, p.y, w.z, lib::v4_sum(Vec4{ x: 1, y: 2, z: 3, w: 4 }))\n    \
         println!(\"{} {} {} {} {} {}\", q.x, q.w, s.a.x, s.b.y, lib::i4_sum(lib::I4{ x: 1, y: 2, z: 3, w: 4 }), lib::size_area(lib::Size{ w: 2, h: 3 }))\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("warning"), "{stderr}");
    assert_eq!(normalise(&stdout), "11 22 4 3 6 10\n-1 4 5 2 10 6");
}

/// `dz bind` on a binding that exists (T-0682, D-0173 point 7): what a person wrote is
/// kept, what the header adds is written in a file of its own, and a function the header
/// changed or took away is marked for review, so no program calls it until it is looked at.
#[test]
fn a_binding_follows_its_header() {
    let header = |extra: &str| {
        format!(
            "#include <stdarg.h>\n\
             typedef struct Vec2 {{ float x, y; }} Vec2;\n\
             int add(int a, int b);\n\
             int twice(int a);\n\
             int keep(int a);\n\
             typedef struct Buf {{ int *data; }} Buf;\n\
             typedef struct rlData {{ int *p; }} rlData;\n\
             typedef struct rlPair {{ int a, b; }} rlPair;\n\
             void init_gl(void);\n\
             void vsay(const char *f, va_list a);\n\
             typedef void (*LogFn)(const char *f, va_list a);\n\
             void set_log(LogFn f);\n\
             void gone(int a);\n{extra}"
        )
    };
    let dir = scratch(
        "dz_bind_again",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
         sources = [\"lib.c\"]\ninclude_dirs = [\".\"]\nimport = [\"lib.h\"]\n\
         thread_safe = true\nkeeps = []\n",
        "on start() {\n    println!(\"{}\", lib::add(1, 2))\n}\n",
    );
    std::fs::write(dir.join("lib.h"), header("")).unwrap();
    std::fs::write(
        dir.join("lib.c"),
        "#include \"lib.h\"\nint add(int a, int b) { return a + b; }\n",
    )
    .unwrap();
    let bind = || {
        let out = Command::new(dz())
            .args(["bind", "lib", "--path", dir.to_str().unwrap()])
            .output()
            .unwrap();
        (
            out.status.success(),
            String::from_utf8_lossy(&out.stdout).into_owned()
                + &String::from_utf8_lossy(&out.stderr),
        )
    };
    let (ok, said) = bind();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(ok, "{said}");
    let source = dir.join("bindings/lib/src/lib.dz");
    let first = std::fs::read_to_string(&source).unwrap();
    // Each function records the declaration it was written from.
    assert!(first.contains("/// The library's `add`: `int add(int a, int b)`."), "{first}");
    // A review: `add` renamed and given a body of its own, `keep` made `unsafe`, and `Buf`,
    // which the draft exported as it is, taken out of the export list for a type of the
    // binding's own that holds one (T-0703).
    // It also leaves `init_gl` out on purpose, saying why, and holds `rlData`, a type named
    // in lowercase, as `native::rlData` (T-0714).
    assert!(first.contains("// Not bound: `set_log`, `vsay`, which take a `va_list`."), "{first}");
    let lines: Vec<&str> = first.lines().collect();
    let doc = lines.iter().position(|l| l.contains("The library's `init_gl`")).unwrap();
    let top = (0..=doc).rev().take_while(|&i| lines[i].starts_with("///")).last().unwrap();
    let end = (doc..lines.len()).find(|&i| lines[i] == "}").unwrap();
    let left_out = [
        &lines[..top],
        &["// Not bound: `init_gl`: the library calls it itself, and twice frees its tables."],
        &lines[end + 1..],
    ]
    .concat()
    .join("\n");
    // `rlPair` copied under a name of the binding's own, which keeps the draft's doc line; a
    // function bound by hand, `set_log`, which the import cannot read; and a doc line that
    // writes a call, not a name: none is lost or gone when the binding is run again.
    let lines: Vec<&str> = left_out.lines().collect();
    let pair = lines.iter().position(|l| l.starts_with("/// The library's `rlPair`")).unwrap();
    let end = (pair..lines.len()).find(|&i| lines[i] == "}").unwrap();
    let left_out = [&lines[..pair], &lines[end + 1..]].concat().join("\n")
        + "\n/// The library's `rlPair`, as the binding holds it.\npub struct Pair {\n    \
           pub a: i32\n    pub b: i32\n}\n\n/// The library's `set_log`, through C of the binding's \
           own.\npub fn log_to() {}\n\n/// The library's `add(1, 2)`, written out.\npub fn \
           three() -> i32 {\n    return 3\n}\n";
    let reviewed = left_out
        .replace("pub fn add(a: i32, b: i32) -> i32 {", "pub fn sum(a: i32, b: i32) -> i32 {")
        .replace("pub fn keep(a: i32) -> i32 {", "pub unsafe fn keep(a: i32) -> i32 {")
        + "\npub struct Buffer {\n    m: native::Buf\n}\n\npub struct Data {\n    m: native::rlData\n}\n";
    assert!(reviewed.contains("pub unsafe fn keep("), "{first}");
    assert!(!reviewed.contains("fn init_gl("), "{reviewed}");
    std::fs::write(&source, &reviewed).unwrap();
    let manifest = dir.join("bindings/lib/dazzle.toml");
    let exports = std::fs::read_to_string(&manifest).unwrap();
    let kept = exports.replace("\"Buf\",", "").replace("\"rlData\",", "");
    assert!(!kept.contains("rlData"), "{exports}");
    std::fs::write(&manifest, &kept).unwrap();
    // The library's next version: `twice` takes a second argument, `gone` is gone, and
    // `scale` and `Vec3` are new.
    std::fs::write(
        dir.join("lib.h"),
        header("Vec2 scale(Vec2 v, float by);\ntypedef struct Vec3 { float x, y, z; } Vec3;\n")
            .replace("int twice(int a);", "int twice(int a, int b);")
            .replace("void gone(int a);\n", ""),
    )
    .unwrap();
    let (ok, said) = bind();
    assert!(ok, "{said}");
    assert!(said.contains("added 1 function ("), "{said}");
    assert!(said.contains("marked 1 the library changed and 1 it no longer has"), "{said}");
    let again = std::fs::read_to_string(&source).unwrap();
    // Kept as the person left it.
    assert!(again.contains("pub fn sum(a: i32, b: i32) -> i32 {"), "{again}");
    // Changed: marked, with what it was and is, and the doc comment says what it is now.
    assert!(
        again.contains("#[review(\"the library changed `twice`: it was `int twice(int a)`, it is now `int twice(int a, int b)`\")]"),
        "{again}"
    );
    assert!(again.contains("/// The library's `twice`: `int twice(int a, int b)`."), "{again}");
    assert!(again.contains("#[review(\"the library no longer has `gone`"), "{again}");
    // New: in a file of its own, and the new type, only a vector, std's with its
    // conversions (T-0751).
    let added = std::fs::read_to_string(dir.join("bindings/lib/src/added.dz")).unwrap();
    assert!(added.contains("pub fn scale(v: Vec2, by: f32) -> Vec2 {"), "{added}");
    assert!(added.contains("fn vec3_to_c(v: Vec3) -> native::Vec3 {"), "{added}");
    assert!(!added.contains("pub struct Vec3 {"), "{added}");
    assert!(!added.contains("pub struct Vec2 {"), "{added}");
    assert!(!added.contains("fn add("), "{added}");
    assert!(!added.contains("fn keep("), "{added}");
    // What the binding says it leaves out is not added back, the draft's `va_list` form nor
    // the review's own (T-0714).
    assert!(!added.contains("init_gl") && !added.contains("vsay"), "{added}");
    assert!(!added.contains("set_log"), "{added}");
    assert!(!added.contains("rlPair"), "{added}");
    // What the review took out of the export list stays out, whatever its case.
    let exports = std::fs::read_to_string(&manifest).unwrap();
    assert!(!exports.contains("\"Buf\"") && !exports.contains("rlData"), "{exports}");
    // Checking it: the two marked, nothing else, so a program cannot call either.
    let out = Command::new(dz())
        .args(["check", dir.join("bindings/lib").to_str().unwrap()])
        .output()
        .unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert_eq!(checked.matches("warning[DZ0328]").count(), 2, "{checked}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz bind` on a C++ header (T-0683, T-0688): a function in a namespace is called through
/// it, an overloaded name is bound once, a struct only a constructor builds is copied through
/// the one that takes its fields, a class with methods stays the library's, and a reference
/// result is set apart. A type in a namespace is exported by its path, `"ui::Mode"`, which a
/// program reaches by it, `b::ui::Mode`, and nothing else of the namespace (D-0174). The
/// draft checks with nothing but what awaits review.
#[test]
fn a_binding_is_generated_from_a_cpp_header() {
    let header = "#pragma once\n\
                  struct V2 { float x, y; V2(float x, float y) : x(x), y(y) {} };\n\
                  namespace ui {\n\
                  int area(int w, int h);\n\
                  float length(V2 v);\n\
                  void show(const V2 *v);\n\
                  void show(const V2 &v);\n\
                  int &counter();\n\
                  enum class Mode { Fast, Slow };\n\
                  Mode mode_of(int n);\n\
                  struct Vec3 { float x, y, z; float length() const; };\n\
                  float len3(Vec3 v);\n\
                  }\n";
    let dir = scratch(
        "dz_bind_cpp",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nui = { cpp = \"ui\" }\n\n[cpp.libs.ui]\n\
         sources = [\"ui.cpp\"]\ninclude_dirs = [\".\"]\nimport = [\"ui.hpp\"]\n\
         thread_safe = true\nkeeps = []\n",
        "on start() {\n    println!(\"{}\", ui::ui::area(2, 3))\n}\n",
    );
    std::fs::write(dir.join("ui.hpp"), header).unwrap();
    std::fs::write(dir.join("ui.cpp"), "#include \"ui.hpp\"\n").unwrap();
    let out =
        Command::new(dz()).args(["bind", "ui", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success(), "{said}");
    let binding = dir.join("bindings/ui");
    let text = std::fs::read_to_string(binding.join("src/ui.dz")).unwrap();
    assert!(text.contains("return native::ui::area(w, h)"), "{text}");
    assert!(text.contains("return native::V2(v.x, v.y)"), "{text}");
    assert!(text.contains("return native::ui::length(v2_to_c(v))"), "{text}");
    assert_eq!(text.matches("pub fn show(").count(), 1, "{text}");
    let at = text.find("pub fn counter(").unwrap();
    assert!(text[..at].contains("a reference to `i32`: into what, and for how long?"), "{text}");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(manifest.contains("\"ui::Mode\"") && manifest.contains("\"ui::Vec3\""), "{manifest}");
    assert!(text.contains("pub fn mode_of(n: i32) -> ui::Mode {"), "{text}");
    // `Vec3` has a method, so it is not copied into a struct of the binding's.
    assert!(!text.contains("pub struct Vec3"), "{text}");
    assert!(text.contains("`ui::Vec3` is a C++ class with methods, crossing by value"), "{text}");
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    let apart = checked.matches("warning[DZ0328]").count();
    assert!(apart >= 2, "{checked}");
    assert_eq!(checked.matches("warning[").count() + checked.matches("error[").count(), apart);
    // A program on the binding reaches the type by its path; the namespace's other
    // declarations, never exported, are not there.
    let program = |name: &str, body: &str| {
        let app = scratch(
            name,
            "[module]\nname = \"user\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nb = { path = \"../dz_bind_cpp/bindings/ui\" }\n",
            body,
        );
        let out = Command::new(dz()).args(["check", app.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&app);
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let typed = program(
        "dz_bind_cpp_user",
        "on start() {\n    let m: b::ui::Mode = b::mode_of(1)\n    if m == b::ui::Mode::Slow {\n        \
         println!(\"{}\", b::area(2, 3))\n    }\n}\n",
    );
    assert!(!typed.contains("error[") && !typed.contains("warning["), "{typed}");
    let refused = program(
        "dz_bind_cpp_user_bad",
        "on start() {\n    println!(\"{}\", b::ui::area(2, 3))\n}\n",
    );
    assert_eq!(refused.matches("error[").count(), 1, "{refused}");
    assert!(refused.contains("has no `area`"), "{refused}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a header calls by a word Dazzle keeps cannot be written in a binding, so the draft leaves
/// it out and says so, and checks as it is (T-0971): it was written, and did not parse. A field
/// so called keeps its struct the library's, and a parameter is renamed. A callback type in a
/// namespace is named by its path.
#[test]
fn a_binding_renames_what_dazzle_cannot_name() {
    let header = "#pragma once\n\
                  struct impl { int x; };\n\
                  struct Plain { int x; };\n\
                  struct Odd { int in; int x; };\n\
                  int match(int a);\n\
                  struct stat { int size; };\n\
                  int stat(int a, struct stat *out);\n\
                  int takes(impl v);\n\
                  int odd(Odd v);\n\
                  int plain(Plain mut, int defer);\n\
                  using Fn = int (*)(int);\n\
                  int with(Fn f);\n\
                  namespace n { using Inner = void (*)(int, float); int call(Inner f); int as(int a); }\n";
    let dir = scratch(
        "dz_bind_keywords",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nk = { cpp = \"k\" }\n\n[cpp.libs.k]\n\
         include_dirs = [\".\"]\nimport = [\"k.hpp\"]\nthread_safe = true\nkeeps = []\n",
        "on start() {}\n",
    );
    std::fs::write(dir.join("k.hpp"), header).unwrap();
    let out =
        Command::new(dz()).args(["bind", "k", "--path", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    // No libclang on this machine: there is no header to read.
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(out.status.success() && !said.contains("syntax errors"), "{said}");
    let binding = dir.join("bindings/k");
    let text = std::fs::read_to_string(binding.join("src/k.dz")).unwrap();
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(!text.contains("// Not bound"), "{text}");
    for name in [
        "stat = \"stat_\"",
        "impl = \"impl_\"",
        "\"Odd.in\" = \"in_\"",
        "match = \"match_\"",
        "\"n::as\" = \"as_\"",
    ] {
        assert!(manifest.contains(name), "{name}: {manifest}");
    }
    assert!(text.contains("pub fn takes(v: impl_) -> i32 {"), "{text}");
    assert!(text.contains("pub struct Odd {") && text.contains("native::match_(a)"), "{text}");
    assert!(text.contains("pub fn plain(mut_: Plain, defer_: i32) -> i32 {"), "{text}");
    assert!(text.contains("(f: n::Inner)") && text.contains("(f: Fn)"), "{text}");
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!checked.contains("error["), "{checked}\n{text}");
    // Run again, the names it has are the binding's own, and the library still has them.
    let out =
        Command::new(dz()).args(["bind", "k", "--path", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(binding.join("src/k.dz")).unwrap(), text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A binding over another binding's types (T-0693): `top.h` includes `base.h`, whose binding
/// the project depends on. `dz bind top` leaves `base.h`'s functions to that binding, takes
/// its copy of `Box` as `base::Box`, converting it here, sets apart a function taking a
/// struct of it that holds a pointer, builds `top` against `base`'s recipe through `uses` (spec §15.1), and
/// drops the prefix `--strip-prefix` names. The program on it runs.
#[test]
fn a_binding_is_written_over_another_bindings_types() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("dz_bind_over_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let write = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    write(
        "base/base.h",
        "#pragma once\ntypedef struct Box { int w; int h; } Box;\n\
         typedef struct Pic { int *pixels; } Pic;\nint base_area(Box b);\n",
    );
    write("base/base.c", "#include \"base.h\"\nint base_area(Box b) { return b.w * b.h; }\n");
    // The first project makes `base`'s binding, as `dz bind` writes it.
    write(
        "base/dazzle.toml",
        "[module]\nname = \"maker\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nbase = { cpp = \"base\" }\n\n[cpp.libs.base]\n\
         sources = [\"base.c\"]\ninclude_dirs = [\".\"]\nimport = [\"base.h\"]\nkeeps = []\n",
    );
    write("base/src/main.dz", "on start() {}\n");
    let bind = |args: &[&str]| {
        let out = Command::new(dz()).arg("bind").args(args).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        (out.status.success(), said)
    };
    let (ok, said) = bind(&["base", "--path", dir.join("base").to_str().unwrap()]);
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    assert!(ok, "{said}");
    // The second imports `top.h`, which includes `base.h`, beside `base`'s binding.
    write(
        "top/top.h",
        "#pragma once\n#include \"base.h\"\nint top_sum(Box b, int k);\nvoid top_show(Pic p);\n\
         void top_fill(int *out, int n);\n",
    );
    write("top/top.c", "#include \"top.h\"\nint top_sum(Box b, int k) { return base_area(b) + k; }\nvoid top_show(Pic p) { (void)p; }\n\
         void top_fill(int *out, int n) { for (int i = 0; i < n; i++) out[i] = i; }\n");
    write(
        "top/dazzle.toml",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nbase = { path = \"../base/bindings/base\" }\n\
         top = { cpp = \"top\" }\n\n[cpp.libs.top]\nsources = [\"top.c\"]\n\
         include_dirs = [\".\"]\nimport = [\"top.h\"]\nuses = [\"base\"]\nkeeps = []\n\
         spans = [\"top_fill(out, n)\"]\n",
    );
    write("top/src/main.dz", "on start() {}\n");
    let top = dir.join("top");
    let (ok, said) = bind(&["top", "--path", top.to_str().unwrap(), "--strip-prefix", "top_"]);
    assert!(ok, "{said}");
    let binding = top.join("bindings/top");
    let text = std::fs::read_to_string(binding.join("src/top.dz")).unwrap();
    assert!(text.contains("pub fn sum(b: base::Box, k: i32) -> i32 {"), "{text}");
    assert!(text.contains("return native::top_sum(box_to_c(b), k)"), "{text}");
    assert!(text.contains("fn box_to_c(v: base::Box) -> native::Box {"), "{text}");
    // A pointer `spans` pairs with its length is a slice, passed as it is.
    assert!(text.contains("pub fn fill(out: &mut []i32) {"), "{text}");
    // `base.h`'s own are `base`'s: neither its function nor a copy of `Box` is here.
    assert!(!text.contains("base_area") && !text.contains("pub struct Box"), "{text}");
    let manifest = std::fs::read_to_string(binding.join("dazzle.toml")).unwrap();
    assert!(
        manifest.contains("base = { path = \"../../../base/bindings/base\", pub = true }"),
        "{manifest}"
    );
    let out = Command::new(dz()).args(["check", binding.to_str().unwrap()]).output().unwrap();
    let checked = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!checked.contains("error["), "{checked}");
    assert_eq!(checked.matches("warning[DZ0328]").count(), 1, "{checked}");
    // A program on both bindings: `base::Box` goes to `top` as it is.
    write(
        "user/dazzle.toml",
        "[module]\nname = \"user\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\ntop = { path = \"../top/bindings/top\" }\n",
    );
    write(
        "user/src/main.dz",
        "on start() {\n    println!(\"{}\", top::sum(top::base::Box{ w: 3, h: 4 }, 2))\n}\n",
    );
    let out =
        Command::new(dz()).args(["run", dir.join("user").to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "14");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A header type two imports both define, the inner binding's own and the outer one's by
/// `#include`, is the inner binding's, whose recipe imports the header and whose `native`
/// is public (T-0754): raygui's
/// header includes raylib's, and raylib's binding's `pub fn matrix_to_c(v: Mat4) ->
/// native::Matrix` was refused as exposing raygui's private dependency, since the outer
/// import, first in module order, had been made the type's owner.
#[test]
fn a_header_type_is_the_binding_s_whose_header_it_is() {
    let dir = std::env::temp_dir().join("dz_shared_header_owner");
    let _ = std::fs::remove_dir_all(&dir);
    let file = |path: &str, text: &str| {
        let p = dir.join(path);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    };
    file(
        "inner/dazzle.toml",
        "[module]\nname = \"inner\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nnative = { cpp = \"inner\", pub = true }\n\n[build]\noutput = \"static-lib\"\n\n\
         [cpp.libs.inner]\nroot = \".\"\ninclude_dirs = [\"include\"]\nimport = [\"inner.h\"]\n\
         keeps = []\n",
    );
    file("inner/include/inner.h", "typedef struct { float x; float y; } Thing;\n");
    file(
        "inner/src/lib.dz",
        "pub fn thing(x: f32) -> native::Thing {\n    return native::Thing{ x: x, y: 0.0 }\n}\n",
    );
    file(
        "outer/dazzle.toml",
        "[module]\nname = \"outer\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\ninner = { path = \"../inner\", pub = true }\n\
         native = { cpp = \"outer\" }\n\n[build]\noutput = \"static-lib\"\n\n\
         [cpp.libs.outer]\nroot = \".\"\ninclude_dirs = [\"include\"]\nuses = [\"inner\"]\n\
         import = [\"outer.h\"]\nkeeps = []\n",
    );
    file("outer/include/outer.h", "#include \"inner.h\"\nfloat thing_x(Thing t);\n");
    file(
        "outer/src/lib.dz",
        "#[main_thread]\npub fn x_of(x: f32) -> f32 {\n    return native::thing_x(inner::thing(x))\n}\n",
    );
    let out =
        Command::new(dz()).args(["check", dir.join("outer").to_str().unwrap()]).output().unwrap();
    let said =
        String::from_utf8_lossy(&out.stdout).into_owned() + &String::from_utf8_lossy(&out.stderr);
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    assert!(out.status.success() && !said.contains("DZ0311"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}
