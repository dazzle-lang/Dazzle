//! What crosses to C and C++, and what is refused there.

use super::*;

/// A C++ exception that reaches Dazzle is a panic at the call (D-0149): `tests/run/cppthrow`
/// panics on a `std::exception` by itself, and here, built with `ODD`, on one that is not,
/// which has no `what()` to show.
#[test]
fn a_cpp_exception_that_is_not_a_std_exception_is_a_panic() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let dir = copy_fixture("cppthrow", "dz_cpp_odd_throw");
    let out = Command::new(dz())
        .args(["run", dir.to_str().unwrap(), "--flag", "ODD"])
        .output()
        .expect("failed to run dz");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "expected a panic\n{stderr}");
    assert_eq!(normalise(&String::from_utf8_lossy(&out.stdout)), "");
    assert!(
        stderr.contains("panic: C++ exception from `thrower::odd_throw`, not a std::exception"),
        "{stderr}"
    );
    assert!(stderr.contains("src/main.dz:6"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0369: `tests/run/cpphazards` ends at an exception from `operator+`; each of its flags
/// ends it at another panic at the C++ boundary instead, every one a Dazzle panic at the
/// Dazzle call (D-0149): a callback that panics while C++ calls it, an exception thrown once
/// a callback returned, one from `operator==`, one from a default constructor called, one
/// from a destructor (T-0385), one from a default constructor run for a declaration with
/// no value (T-0368), and an enum value none of its variants has, reaching a `switch`
/// (T-0379).
#[test]
fn cpp_hazards_panic_where_each_flag_says() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    // A destructor or a default constructor the C runs where no call is written has no
    // location to give (T-0385, T-0368).
    let cases = [
        ("CALLBACK_PANICS", "panic: callback refused 2", Some("src/main.dz:53")),
        (
            "THROWS_AFTER_CALLBACK",
            "panic: C++ exception from `hz::call_throwing_after`: after the callback returned 2",
            Some("src/main.dz:297"),
        ),
        (
            "THROWS_IN_EQ",
            "panic: C++ exception from `hz::ThrowsOps::operator==`: a negative compared",
            Some("src/main.dz:301"),
        ),
        (
            "THROWS_IN_DEFAULT",
            "panic: C++ exception from `hz::ThrowsDefault`: no default today",
            Some("src/main.dz:304"),
        ),
        (
            "THROWS_IN_DTOR",
            "panic: C++ exception from `hz::ThrowsInDtor::~ThrowsInDtor`: from a destructor",
            None,
        ),
        (
            "THROWS_IN_DEFAULT_LET",
            "panic: C++ exception from `hz::ThrowsDefault`: no default today",
            None,
        ),
        // T-0379: a value none of the enum's variants has panics at the `switch`, where it
        // would fall through every case and leave the result unset.
        ("BAD_ENUM", "panic: `9` is none of `Color`'s variants", Some("src/main.dz:316")),
    ];
    let dir = copy_fixture("cpphazards", "dz_cpp_hazard_flags");
    for (flag, message, at) in cases {
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), "--flag", flag])
            .output()
            .expect("failed to run dz");
        let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "{flag}: expected a panic\n{stderr}");
        assert!(stdout.ends_with("destroyed 1"), "{flag}: the rest ran first\n{stdout}");
        assert!(stderr.contains(message), "{flag}: {stderr}");
        if let Some(at) = at {
            assert!(stderr.contains(at), "{flag}: {stderr}");
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_call_into_c_is_type_checked_like_any_other() {
    // spec §15.2, §18.37 — `int *` is a `^mut i32`, so a read-only pointer does not pass,
    // and there are no implicit numeric conversions across the boundary either.
    let dir = scratch(
        "dz_import_types",
        "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n",
        "on start() {\n    let xs: [2]i32 = [1, 2]\n    api::fill(xs.ptr, 2)\n    \
         let n: i64 = 3\n    api::fill(null, n)\n}\n",
    );
    std::fs::write(dir.join("api.h"), "#pragma once\nextern \"C\" void fill(int *out, int n);\n")
        .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0501").count(), 2, "expected two type mismatches:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §15.2, D-0094 point 6 (T-0135): a call that can hand C a pointer is `unsafe` until
/// the recipe vouches for the library with `keeps`, and a function `keeps` lists stays
/// `unsafe`. A function taking only values is safe either way. A name `keeps` lists must be
/// one the header declares.
#[test]
fn keeps_vouches_for_the_calls_that_take_a_pointer() {
    // `fill` takes a pointer and `scale` only a value: lines 3 and 4 of the program.
    let source = "on start() {\n    let mut xs: [2]i32\n    api::fill(xs.ptr, 2)\n    \
                  let _ = api::scale(2)\n}\n";
    let header = "#pragma once\nextern \"C\" void fill(int *out, int n);\n\
                  extern \"C\" int scale(int v);\n";
    // Each diagnostic's code, and its line in whichever file it is in.
    let found = |keeps: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_keeps",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 api = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.h\"]\n{keeps}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .collect();
        // DZ0703: this machine has no libclang, so nothing here can be imported.
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unvouched) = found("") else { return };
    assert_eq!(unvouched, [("DZ0528".to_owned(), 3)], "only the pointer call is refused");
    assert_eq!(found("keeps = []").unwrap(), [], "vouched for, both calls are safe");
    assert_eq!(
        found("keeps = [\"scale\"]").unwrap(),
        [("DZ0528".to_owned(), 4)],
        "a function `keeps` lists is unsafe, and the rest are vouched for"
    );
    // The recipe's `keeps` is on line 11 of the manifest.
    assert_eq!(found("keeps = [\"scael\"]").unwrap(), [("DZ0004".to_owned(), 11)]);
}

/// Spec §6.3, §15.1 (T-0616): an `own` field takes the result of a C function only when the
/// recipe lists it in `owns`. A getter's result is its library's, and stored as an owner it
/// would be freed twice, so it needs `unsafe`, listed or not. An `owns` entry must name a
/// function the header declares, returning a pointer.
#[test]
fn an_own_field_takes_what_owns_lists() {
    // Line 9 stores a creator's result, line 10 a getter's.
    let source = "struct Person {\n    pub h: own ^mut api::Person = null\n}\n\n\
                  impl Drop for Person {\n    fn drop(&mut self) {}\n}\n\
                  on start() {\n    let a = Person{ h: api::make_person() }\n    \
                  let b = Person{ h: api::partner(a.h) }\n}\n";
    let header = "#pragma once\ntypedef struct Person Person;\n\
                  extern \"C\" Person *make_person(void);\n\
                  extern \"C\" Person *partner(Person *p);\n\
                  extern \"C\" void free_person(Person *p);\n";
    let found = |owns: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_owns",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.h\"]\nkeeps = []\nthread_safe = true\n{owns}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .filter(|(c, _)| c != "DZ0406")
            .collect();
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unlisted) = found("") else { return };
    let at = |code: &str, lines: &[u32]| -> Vec<(String, u32)> {
        lines.iter().map(|l| (code.to_owned(), *l)).collect()
    };
    assert_eq!(unlisted, at("DZ0528", &[9, 10]), "nothing in `owns`: both stores refused");
    assert_eq!(
        found("owns = [\"make_person\"]").unwrap(),
        at("DZ0528", &[10]),
        "the creator's result is taken, and the getter's still refused"
    );
    // The recipe's `owns` is on line 14 of the manifest.
    assert_eq!(
        found("owns = [\"free_person\"]").unwrap(),
        at("DZ0004", &[14]),
        "returns no pointer"
    );
    assert_eq!(found("owns = [\"make_persn\"]").unwrap(), at("DZ0004", &[14]), "not in the header");
}

/// Spec §15.1 (D-0217, T-1036): a recipe's `rename` names something its header has, a C++ one's
/// namespaces, methods and enumerators too, and gives a name the header does not have beside it.
#[test]
fn a_recipes_rename_is_checked_against_the_header() {
    let header = "#pragma once\n#include <new>\nnamespace mut {\nstruct impl {\n    int in;\n    \
                  int defer(int by) const { return in * by; }\n    static int trait(int n) { return n + 1; }\n};\n\
                  enum class Kind { match = 3, Other };\ninline int use(Kind k) { return (int)k; }\n\
                  struct both { int b; int get() const { return b; } };\n\
                  inline int both(int n) { struct both v = { n }; return v.get() + 1; }\n}\n\
                  inline int plain(int n) { return n; }\ninline int other(int n) { return n; }\n";
    let source = "on start() {\n    let v = api::m::Impl{ in_: 4 }\n    \
                  println!(\"{} {} {} {}\", v.later(5), api::m::Impl::kind(6), api::m::use_it(api::m::Kind::Match), api::plain(1))\n    \
                  println!(\"{} {}\", api::m::Both{ b: 8 }.get(), api::m::both(8))\n}\n";
    let project = |rename: &str| {
        let dir = scratch(
            "dz_import_rename",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.hpp\"]\nkeeps = []\nthread_safe = true\nrename = {{ {rename} }}\n\
                 [build]\noutput = \"executable\"\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.hpp"), header).unwrap();
        dir
    };
    // Each by the header's own names, whatever the others give.
    let all = "mut = \"m\", \"mut::impl\" = \"Impl\", \"mut::impl.in\" = \"in_\", \"mut::impl::defer\" = \"later\", \
               \"mut::impl::trait\" = \"kind\", \"mut::Kind::match\" = \"Match\", \"mut::use\" = \"use_it\", \
               \"struct mut::both\" = \"Both\"";
    let dir = project(all);
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr).into_owned();
    if said.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return;
    }
    let stdout = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(stdout, "20 7 3 1\n8 9\n", "{said}");
    for (more, what) in [
        ("plian = \"x\"", "`rename` names `plian`, which"),
        ("\"mut::impl.out\" = \"x\"", "`rename` names `mut::impl.out`, which"),
        ("\"union mut::both\" = \"x\"", "`rename` names `union mut::both`, which"),
        ("\"struct plain\" = \"x\"", "`rename` names `struct plain`, which"),
        ("plain = \"other\"", "the header has a `other` already"),
        ("plain = \"p\", other = \"p\"", "the header has a `p` already"),
    ] {
        let dir = project(&format!("{all}, {more}"));
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let said = String::from_utf8_lossy(&out.stderr).into_owned();
        assert_eq!(said.matches("error[DZ0004]").count(), 1, "{more}: {said}");
        assert!(said.contains(what), "{more}: {said}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Spec §15.2 (T-0615): a C string is a pointer C may keep, so text from a `String` given to
/// a library no recipe vouches for, or to a function `keeps` lists, is `unsafe`, checked
/// argument by argument. A literal lives as long as the program and is safe to give either.
/// A struct passed by value with a C string inside counts as a pointer as a whole.
#[test]
fn text_from_a_string_is_a_pointer_c_may_keep() {
    // Lines 3 to 6: a literal, then a `String` to each function, then a struct holding text.
    let source =
        "on start() {\n    let name = String(\"Ada\")\n    api::remember(\"literal\")\n    \
                  api::remember(name)\n    let _ = api::len(name)\n    \
                  api::show(api::Label{ t: \"x\" })\n}\n";
    let header = "#pragma once\nextern \"C\" void remember(const char *t);\n\
                  extern \"C\" int len(const char *t);\n\
                  typedef struct Label { const char *t; } Label;\n\
                  extern \"C\" void show(Label l);\n";
    let found = |keeps: &str| -> Option<Vec<(String, u32)>> {
        let dir = scratch(
            "dz_import_text",
            &format!(
                "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\n\
                 include_dirs = [\".\"]\nimport = [\"api.h\"]\nthread_safe = true\n{keeps}\n"
            ),
            source,
        );
        std::fs::write(dir.join("api.h"), header).unwrap();
        let out = Command::new(dz())
            .args(["check", "--format=json", dir.to_str().unwrap()])
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let json = String::from_utf8_lossy(&out.stdout).into_owned();
        let field = |line: &str, key: &str| {
            let rest = &line[line.find(key)? + key.len()..];
            Some(rest.trim_start_matches([' ', '"']).split(['"', ',']).next()?.to_owned())
        };
        let found: Vec<(String, u32)> = json
            .lines()
            .filter_map(|l| Some((field(l, "\"code\":")?, field(l, "\"line\":")?.parse().ok()?)))
            .filter(|(c, _)| c != "DZ0406")
            .collect();
        (!found.iter().any(|(c, _)| c == "DZ0703")).then_some(found)
    };
    let Some(unvouched) = found("") else { return };
    let unsafe_at = |lines: &[u32]| -> Vec<(String, u32)> {
        lines.iter().map(|l| ("DZ0528".to_owned(), *l)).collect()
    };
    assert_eq!(unvouched, unsafe_at(&[4, 5, 6]), "a `String`'s text and the struct are refused");
    assert_eq!(found("keeps = []").unwrap(), [], "vouched for, every call is safe");
    assert_eq!(
        found("keeps = [\"remember\"]").unwrap(),
        unsafe_at(&[4]),
        "a function `keeps` lists takes a literal, and refuses a `String`'s text"
    );
}

/// Spec §15.2 (T-0678): a C handle passed through the program's own function to one that
/// kills through it is not followed, and the help names the binding that makes it safe, a
/// struct that owns the handle. That binding, with its C calls in methods and the handle
/// passed by `&mut`, checks clean with no `unsafe` but where it takes ownership.
#[test]
fn a_c_handle_passed_on_is_told_to_live_in_a_binding() {
    let header = "#pragma once\nextern \"C\" void *make_handle(void);\n\
                  extern \"C\" void use_handle(void *h);\nextern \"C\" void free_handle(void *h);\n";
    let check = |source: &str| -> Option<String> {
        let dir = scratch(
            "dz_c_handle_binding",
            "[module]\nname = \"k\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nlib = { cpp = \"lib\" }\n\n[cpp.libs.lib]\n\
             include_dirs = [\".\"]\nimport = [\"lib.h\"]\nthread_safe = true\nkeeps = []\n",
            source,
        );
        std::fs::write(dir.join("lib.h"), header).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let stderr = String::from_utf8_lossy(&out.stderr).into_owned();
        // No libclang on this machine: nothing is imported, so nothing can be checked.
        (!stderr.contains("DZ0703")).then_some(stderr)
    };
    let raw = "fn start(h: ^mut void) kills h {\n    lib::use_handle(h)\n}\n\n\
               on start() {\n    let h = lib::make_handle()\n    start(h)\n    \
               lib::free_handle(h)\n}\n";
    let Some(raw) = check(raw) else { return };
    assert_eq!(raw.matches("error[").count(), 1, "{raw}");
    assert!(raw.contains("error[DZ0436]") && raw.contains("main.dz:7:"), "{raw}");
    assert!(raw.contains("a struct that owns it") && raw.contains("spec §15.2"), "{raw}");
    let binding = "pub struct Handle {\n    h: own ^mut void = null\n}\n\n\
                   impl Handle {\n    pub fn new() -> Handle {\n        \
                   return Handle{ h: unsafe { lib::make_handle() } }\n    }\n\n    \
                   pub fn use(&mut self) {\n        lib::use_handle(self.h)\n    }\n}\n\n\
                   impl Drop for Handle {\n    fn drop(&mut self) {\n        \
                   lib::free_handle(self.h)\n    }\n}\n\n\
                   fn start(handle: &mut Handle) {\n    handle.use()\n}\n\n\
                   on start() {\n    let mut handle = Handle::new()\n    start(&mut handle)\n    \
                   handle.use()\n}\n";
    let binding = check(binding).unwrap();
    assert!(!binding.contains("error"), "{binding}");
}

/// Spec §6.7, §7.7 (D-0094 point 7, T-0136): a clause names a static in another module as
/// an expression does, `world::SCORES`, and a caller that leaves its callee's kill out is
/// told to add it, spelt that way, which `dz fix` writes; the program then checks clean.
#[test]
fn a_clause_names_a_static_in_another_module() {
    let dir = scratch(
        "dz_static_clause",
        "[module]\nname = \"game\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nworld = { path = \"world\" }\n",
        "#[main_thread]\nfn named(v: i32) kills world::SCORES.list@items {\n    world::add(v)\n}\n\n\
         #[main_thread]\nfn unnamed(v: i32) {\n    world::add(v)\n}\n\n\
         on start() {\n    named(1)\n    unnamed(2)\n}\n",
    );
    std::fs::create_dir_all(dir.join("world/src")).unwrap();
    std::fs::write(
        dir.join("world/dazzle.toml"),
        "[module]\nname = \"world\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("world/src/lib.dz"),
        "pub struct Scores {\n    pub list: List<i32> = List<i32>()\n}\n\n\
         pub static SCORES: Scores = Scores{}\n\n\
         #[main_thread]\npub fn add(v: i32) kills SCORES.list@items {\n    SCORES.list.push(v)\n}\n",
    )
    .unwrap();
    let check = || {
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        String::from_utf8_lossy(&out.stderr).into_owned()
    };
    let before = check();
    assert_eq!(before.matches("DZ0415").count(), 1, "{before}");
    assert!(before.contains("main.dz:8:"), "the kill is `unnamed`'s call:\n{before}");
    let out = Command::new(dz()).args(["fix", dir.to_str().unwrap()]).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let main = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    assert!(main.contains("fn unnamed(v: i32) kills world::SCORES.list@items {"), "{main}");
    let after = check();
    assert!(!after.contains("error"), "{after}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn an_imported_handle_cannot_be_held_by_value() {
    // spec §15.2, §18.40 — the header declares `Handle` and never defines it, so nothing
    // here knows its size. Behind a pointer it is exactly what the library hands out.
    let dir = scratch(
        "dz_import_handle",
        "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "fn keep(h: ^api::Handle) -> ^api::Handle {\n    return h\n}\n\n\
         on start() {\n    let h = api::api_open()\n    let _ = keep(h)\n    \
         let bad: api::Handle\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef struct Handle Handle;\nextern \"C\" Handle *api_open(void);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(
        stderr.matches("DZ0704").count(),
        1,
        "expected one handle-by-value error:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_handle_is_named_by_another_handle_but_never_held_by_value() {
    // D-0150, spec §15.2 — `std::vector<std::string>*` is `^mut api::std::vector<api::std::string>`:
    // a handle's arguments only name types, so a handle is one. A `List` holds its elements,
    // so `List<api::std::string>` is still a handle by value.
    let dir = scratch(
        "dz_import_handle_args",
        "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\n",
        "on start() {\n    let names: ^mut api::std::vector<api::std::string> = api::names()\n    \
         let _ = names\n    let bad = List<api::std::string>()\n    let _ = bad\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\n#include <string>\n#include <vector>\nstd::vector<std::string>* names();\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 1, "expected one error:\n{stderr}");
    assert_eq!(stderr.matches("DZ0704").count(), 1, "expected a handle by value:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_c_union_literal_sets_one_member() {
    // spec §15.2, §18.41 — the members are the same memory, so setting two writes the same
    // bytes twice and only the last survives.
    let dir = scratch(
        "dz_import_union",
        "[module]\nname = \"u\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "on start() {\n    let one = api::Value{ as_int: 1 }\n    \
         let two = api::Value{ as_int: 1, as_float: 2.0 }\n    \
         println!(\"{} {}\", one.as_int, two.as_int)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef union Value { int as_int; float as_float; } Value;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0705").count(), 1, "expected one union-literal error:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_cpp_class_with_virtual_functions_is_not_built_with_a_literal() {
    // spec §15.2, T-0367 — a class with a virtual function is no C++ aggregate: a literal
    // would write its fields and leave its vtable out, and the virtual call would crash. The
    // default constructor C++ gives it is imported, and is what the help names; a plain
    // struct's literal is still how one is written.
    let dir = scratch(
        "dz_import_virtual_literal",
        "[module]\nname = \"v\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nlib = { cpp = \"api\", namespaces = [\"pr\"] }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\nkeeps = []\n",
        "on start() {\n    let mut p = pr::Poly{ x: 2 }\n    let mut q = pr::Poly()\n    \
         let plain = pr::Plain{ x: 1 }\n    \
         println!(\"{} {} {}\", pr::call(&mut p), pr::call(&mut q), plain.x)\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\nnamespace pr {\nclass Poly {\npublic:\n    virtual int f() { return 1; }\n    \
         int x = 0;\n};\nstruct Plain { int x; };\ninline int call(Poly& p) { return p.f(); }\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 1, "expected one error:\n{stderr}");
    assert_eq!(stderr.matches("DZ0710").count(), 1, "expected the literal refused:\n{stderr}");
    assert!(stderr.contains("`pr::Poly()`"), "the help names the constructor:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0369: the hazards at the C++ boundary that are refused at compile time, one program
/// each, each refused once with its code. The ones that are defined at run time are
/// `tests/run/cpphazards`.
#[test]
fn cpp_interop_hazards_are_refused() {
    const HEADER: &str = "#pragma once
namespace hz {
class Grower {
public:
    Grower();
    Grower(const Grower&) = delete;
    ~Grower();
    int& at(int i);
    const int& peek(int i) const;
    int* data_ptr();
    void grow();
    int& operator[](int i);
private:
    int* data;
    int n;
};
class Table {
public:
    Table();
    const int& operator[](int i) const;
private:
    int cells[4];
};
void refill(Grower& g, const int& value);
void fill_n(int* out, int n, int v);
const int& identity(const int& x);
const char* transient(int i);
class Abstract {
public:
    virtual ~Abstract() = default;
    virtual int g() const = 0;
};
class Base {
public:
    Base() {}
    virtual int f() const { return 7; }
};
class Derived : public Base {
public:
    Derived() {}
    int f() const override { return 9; }
};
class Kept {
public:
    explicit Kept(int v) : v(v) {}
    Kept(Kept&& o) : v(o.v) {}
    int v;
};
struct RefMember {
    int& r;
    int read() const { return r; }
};
struct ConstMember {
    const int k;
    int v;
};
struct Bits {
    int s : 3;
    unsigned u : 4;
};
#pragma pack(push, 1)
struct Packed {
    char c;
    int i;
};
struct Inner { int v; int get() const { return v; } };
struct Outer { char c; Inner nested; int xs[2]; };
#pragma pack(pop)
class PrivateInit {
public:
    int get() const { return secret; }
private:
    int secret = 42;
};
struct HoldsVirtual {
    Base inner;
    int n;
};
class Owner {
public:
    explicit Owner(int v);
    ~Owner();
private:
    int* p;
};
struct HoldsOwner {
    Owner o;
    int n;
};
}
";
    let cases: &[(&str, &str, &str)] = &[
        // An abstract class has no constructor to call, nor a literal (spec §15.2).
        ("abstract_ctor", "    let a = hz::Abstract()\n    println!(\"{}\", a.g())\n", "DZ0503"),
        ("abstract_literal", "    let a = hz::Abstract{}\n    println!(\"{}\", a.g())\n", "DZ0710"),
        // A reference a method returns into its object, held across a method that may free
        // what it points into: every C++ method may kill its object (D-0094).
        (
            "ref_across_method",
            "    let mut g = hz::Grower()\n    let r = g.at(0)\n    g.grow()\n    r = 5\n",
            "DZ0413",
        ),
        // A function killing through `T&` while reading through `const T&` into the same
        // object: refused, though `&mut x` and `&x` to one that kills nothing are not.
        (
            "kill_and_read_one_object",
            "    let mut g = hz::Grower()\n    hz::refill(&mut g, g.peek(0))\n",
            "DZ0413",
        ),
        // A `const` method ends nothing of its object, which it only reads (T-0966); one that
        // is not does, whatever else is called.
        (
            "const_methods_end_nothing",
            "    let mut g = hz::Grower()\n    let a = g.peek(0)\n    let b = g.peek(1)\n    \
             println!(\"{} {}\", a, b)\n    let r = g.at(0)\n    println!(\"{}\", g.peek(1))\n    r = 5\n",
            "",
        ),
        (
            "const_then_not",
            "    let mut g = hz::Grower()\n    let a = g.peek(0)\n    g.grow()\n    println!(\"{}\", a)\n",
            "DZ0413",
        ),
        // A raw pointer into the object is tied to it as a reference is.
        (
            "pointer_across_method",
            "    let mut g = hz::Grower()\n    let p = g.data_ptr()\n    g.grow()\n    \
             hz::fill_n(p, 4, 7)\n",
            "DZ0413",
        ),
        // A reference C++ hands back into an argument does not outlive the argument.
        (
            "ref_to_local_returned",
            "    println!(\"{}\", get(&1))\n}\n\n#[main_thread]\nfn get(y: &i32) -> &i32 in y {\n    \
             let x = 5\n    return hz::identity(&x)\n",
            "DZ0413",
        ),
        // A C string C++ returns is tied to nothing, so it does not become a reference.
        ("untied_c_string", "    let a = hz::transient(1) or \"none\"\n    println!(\"{}\", a)\n", "DZ0418"),
        // A derived class is not its base by value: no slicing.
        ("slice_to_base", "    let b: hz::Base = hz::Derived()\n    println!(\"{}\", b.f())\n", "DZ0501"),
        // A class kept on the heap with no default constructor has no default.
        ("heap_kept_no_default", "    let k: hz::Kept\n    println!(\"{}\", k.v)\n", "DZ0590"),
        // Nor has an abstract class, which C++ makes only as a part of another (T-0368).
        ("abstract_no_value", "    let a: hz::Abstract\n    println!(\"{}\", a.g())\n", "DZ0590"),
        // A reference member is bound by a constructor, which this class has none of (T-0376).
        ("reference_member_literal", "    let r = hz::RefMember{}\n    println!(\"{}\", r.read())\n", "DZ0710"),
        // A `const` member is set by a literal and never written after (T-0384).
        (
            "const_member_assigned",
            "    let mut k = hz::ConstMember{ k: 3, v: 1 }\n    k.k = 4\n    println!(\"{}\", k.v)\n",
            "DZ0711",
        ),
        (
            "const_member_mut_ref",
            "    let mut k = hz::ConstMember{ k: 3, v: 1 }\n    let r = &mut k.k\n    println!(\"{}\", r)\n",
            "DZ0711",
        ),
        // A constant that does not fit a bit-field, assigned or in a literal (T-0382).
        (
            "bitfield_constant_assigned",
            "    let mut b = hz::Bits{ s: 3 }\n    b.u = 20\n    println!(\"{}\", b.u)\n",
            "DZ0502",
        ),
        ("bitfield_constant_literal", "    let b = hz::Bits{ s: 7 }\n    println!(\"{}\", b.u)\n", "DZ0502"),
        // A member of a packed class may sit at any byte: no reference to it (T-0383).
        (
            "packed_member_address",
            "    let p = hz::Packed{ c: 1, i: 2 }\n    let r = &p.i\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        // Nor a method call on one, which is handed its address, nor a reference to a place
        // inside one: an element of an array member, or a member of a class member (T-0399).
        (
            "packed_member_method",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             println!(\"{}\", o.nested.get())\n",
            "DZ0706",
        ),
        (
            "packed_member_element_address",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             let r = &o.xs[1]\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        (
            "packed_member_member_address",
            "    let o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             let r = &o.nested.v\n    println!(\"{}\", r)\n",
            "DZ0706",
        ),
        // Read by value, each is fine: C reads a packed struct's members where they are, and
        // a format argument is copied first. A method is called on a copy.
        (
            "packed_member_read_by_value",
            "    let mut o = hz::Outer{ c: 1, nested: hz::Inner{ v: 2 }, xs: [3, 4] }\n    \
             o.xs[0] = 9\n    let inner = o.nested\n    let x = o.xs[1]\n    \
             println!(\"{} {} {} {}\", inner.get(), x, o.xs[0], o.nested.v)\n    \
             for e in o.xs {\n        println!(\"{}\", e)\n    }\n",
            "",
        ),
        // A private member, a member with a vtable, and a member with no default
        // constructor: each class is no aggregate a literal builds as C++ would (T-0375).
        ("private_member_literal", "    let p = hz::PrivateInit{}\n    println!(\"{}\", p.get())\n", "DZ0710"),
        ("virtual_member_literal", "    let h = hz::HoldsVirtual{ n: 1 }\n    println!(\"{}\", h.n)\n", "DZ0710"),
        ("no_default_member_literal", "    let h = hz::HoldsOwner{ n: 1 }\n    println!(\"{}\", h.n)\n", "DZ0710"),
        // Without `keeps`, a C++ constructor is `unsafe` to call: C++ hands it `this`, which it
        // could keep (spec §15.2). The recipe of this case alone leaves `keeps` out.
        ("unvouched_constructor", "    let k = hz::Kept(1)\n    println!(\"{}\", k.v)\n", "DZ0528"),
        // A non-`const` `operator[]` may grow its object, so a view into it dies at the next
        // `g[i]` (T-0374); one into another object does not, nor does a `const` one's.
        (
            "index_grows_its_object",
            "    let mut g = hz::Grower()\n    let r = &mut g[0]\n    g[100] = 1\n    r = 5\n",
            "DZ0413",
        ),
        (
            "index_into_another_object",
            "    let mut g = hz::Grower()\n    let mut h = hz::Grower()\n    let r = &mut h[0]\n    \
             g[100] = 1\n    r = 5\n",
            "",
        ),
        (
            "const_index_kills_nothing",
            "    let t = hz::Table()\n    let a = &t[0]\n    let b = t[1]\n    println!(\"{} {}\", a, b)\n",
            "",
        ),
    ];
    for (name, body, code) in cases {
        let keeps = if *name == "unvouched_constructor" { "" } else { "keeps = []\n" };
        let dir = scratch(
            &format!("dz_cpp_hazard_{name}"),
            &format!(
                "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\nlib = {{ cpp = \"api\", namespaces = [\"hz\"] }}\n\n\
                 [cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\n{keeps}"
            ),
            &format!("on start() {{\n{body}}}\n"),
        );
        std::fs::write(dir.join("api.hpp"), HEADER).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        if code.is_empty() {
            assert_eq!(stderr.matches("error[").count(), 0, "{name}: expected no error:\n{stderr}");
            continue;
        }
        assert_eq!(stderr.matches("error[").count(), 1, "{name}: expected one error:\n{stderr}");
        assert!(stderr.contains(&format!("error[{code}]")), "{name}: expected {code}:\n{stderr}");
    }
}

/// The C side of T-0369's probes: each program reached undefined behaviour under ASan or
/// UBSan, and is now refused with one error, or accepted where the case's code is empty.
/// A header has no place in `tests/errors/`, whose programs are single files, so the
/// refusals are here, as `cpp_interop_hazards_are_refused` holds C++'s.
#[test]
fn c_interop_hazards_are_refused() {
    const HEADER: &str = "#pragma once
#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>
typedef enum Mode { MODE_A, MODE_B } Mode;
typedef struct Pair { int code; bool down; } Pair;
typedef union Overlap { uint32_t n; bool b; Mode mode; const char* text; uintptr_t addr; Pair pair; float f[2]; } Overlap;
size_t name_len(const char* s);
typedef struct Config { int (*on_tick)(int); const char* name; int value; } Config;
int run_config(Config c);
typedef struct Person Person;
Person* make_person(const char* name);
void free_person(Person* p);
int* first_score(Person* p);
const char* person_name(Person* p);
void fill_n(int* out, size_t n, int v);
size_t nn_len(const char* s) __attribute__((nonnull(1)));
size_t nn_len2(const char* _Nonnull s);
#ifdef __cplusplus
int& score_ref(Person* p);
#endif
int run_cb(int (*cb)(int), int x);
int run_cb_here(int (*cb)(int), int x);
typedef struct Hooks { int (*on_main)(int); int (*anywhere)(int); } Hooks;
int run_hooks(Hooks h);
typedef int (*Tick)(int);
typedef struct Ticks { Tick ticks[2]; } Ticks;
Tick get_tick(void);
Ticks get_ticks(void);
int with_tick(int (*cb)(Tick));
extern Tick g_tick;
#define glTick g_tick
int twice(int n);
";
    let cases: &[(&str, &str, &str)] = &[
        // A union member with invalid bit patterns is read only in `unsafe` (T-0380).
        ("union_bool_read", "    let u = c::Overlap{ n: 2 }\n    println!(\"{}\", u.b)\n", "DZ0528"),
        ("union_pointer_read", "    println!(\"{}\", c::name_len(c::Overlap{ addr: 16 }.text))\n", "DZ0528"),
        ("union_enum_read", "    let u = c::Overlap{ n: 9 }\n    let m = u.mode\n", "DZ0528"),
        ("union_struct_read", "    let u = c::Overlap{ n: 9 }\n    let p = u.pair\n", "DZ0528"),
        ("union_struct_part_read", "    let u = c::Overlap{ n: 9 }\n    let d = u.pair.down\n", "DZ0528"),
        // A number is any bits, and so is a number inside a struct member; writing any
        // member is safe; `unsafe` vouches for the rest.
        (
            "union_number_read",
            "    let u = c::Overlap{ n: 2 }\n    println!(\"{} {} {}\", u.n, u.pair.code, u.f[1])\n",
            "",
        ),
        (
            "union_member_written",
            "    let mut u = c::Overlap{ n: 2 }\n    u.b = true\n    u.pair.down = false\n    \
             println!(\"{}\", u.n)\n",
            "",
        ),
        (
            "union_read_in_unsafe",
            "    let u = c::Overlap{ b: true }\n    println!(\"{}\", unsafe { u.b })\n",
            "",
        ),
        // A C function pointer may be null, so it is `fn(…)?`, called through `or` or
        // `if let` (T-0381).
        (
            "fn_pointer_called_unchecked",
            "    let cfg = c::Config{ value: 3 }\n    println!(\"{}\", (cfg.on_tick)(3))\n",
            "DZ0503",
        ),
        (
            "fn_pointer_through_or",
            "    let cfg = c::Config{ on_tick: tick, value: 3 }\n    let f = cfg.on_tick or return\n    \
             println!(\"{} {}\", unsafe { f(3) }, c::run_config(cfg))\n}\n\nfn tick(n: i32) -> i32 {\n    \
             return n + 1\n",
            "",
        ),
        // One C gave is called in `unsafe`, whatever it was reached through: a result, a
        // field, a global, a macro naming one, a callback's argument, a typedef's name, an
        // array's element (T-1130, D-0235).
        ("fn_from_a_result", "    println!(\"{}\", (c::get_tick() or return)(3))\n", "DZ0528"),
        (
            "fn_from_a_field",
            "    let f = c::Config{ on_tick: tick }.on_tick or return\n    println!(\"{}\", f(3))\n\
             }\n\nfn tick(n: i32) -> i32 {\n    return n + 1\n",
            "DZ0528",
        ),
        ("fn_from_a_global", "    println!(\"{}\", c::g_tick(3))\n", "DZ0528"),
        ("fn_from_a_macro", "    println!(\"{}\", c::glTick(3))\n", "DZ0528"),
        (
            "fn_from_an_array",
            "    for f in c::get_ticks().ticks {\n        println!(\"{}\", (f or return)(3))\n    }\n",
            "DZ0528",
        ),
        (
            "fn_by_its_typedef",
            "    let f: c::Tick = c::get_tick()\n    println!(\"{}\", (f or return)(3))\n",
            "DZ0528",
        ),
        (
            "fn_handed_to_a_callback",
            "    println!(\"{}\", c::with_tick(on_tick))\n}\n\nfn on_tick(f: (fn(i32) -> i32)?) -> i32 {\n    \
             return (f or return 0)(1)\n",
            "DZ0501",
        ),
        (
            "fn_handed_to_a_callback_and_called",
            "    println!(\"{}\", c::with_tick(on_tick))\n}\n\nfn on_tick(f: c::Tick) -> i32 {\n    \
             return (f or return 0)(1)\n",
            "DZ0528",
        ),
        (
            "fn_kept_as_a_safe_one",
            "    let f: (fn(i32) -> i32)? = c::get_tick()\n    println!(\"{}\", (f or return)(3))\n",
            "DZ0501",
        ),
        (
            "fn_from_c_in_unsafe",
            "    let f: c::Tick = c::get_tick()\n    unsafe {\n        println!(\"{} {} {}\", (f or \
             return)(3), c::g_tick(3), c::glTick(3))\n    }\n    println!(\"{}\", c::with_tick(on_tick))\n\
             }\n\nfn on_tick(f: c::Tick) -> i32 {\n    return unsafe { (f or return 0)(1) }\n",
            "",
        ),
        // A C function named as a value: what its call would be checked for, a pointer it
        // keeps or frees and one it reads without looking, its value's call cannot see. One
        // that takes numbers alone is a plain `fn`.
        (
            "fn_value_that_frees",
            "    let free = c::free_person\n    let p = c::make_person(\"a\")\n    free(p)\n",
            "DZ0528",
        ),
        ("fn_value_never_null", "    let len = c::nn_len\n    println!(\"{}\", len(null))\n", "DZ0528"),
        (
            "fn_value_of_numbers",
            "    let f: #[main_thread] fn(i32) -> i32 = c::twice\n    println!(\"{}\", f(3))\n",
            "",
        ),
        // A result tied to nothing but a raw pointer it was given has no tie: a handle may
        // be freed under it, so `or` and a reference result need `unsafe` (T-0378).
        (
            "untied_pointer_result",
            "    let p = c::make_person(\"a\")\n    let s = c::first_score(p) or return\n    \
             println!(\"{}\", s)\n",
            "DZ0418",
        ),
        (
            "untied_text_result",
            "    let p = c::make_person(\"a\")\n    let n = c::person_name(p) or return\n    \
             println!(\"{}\", c::name_len(n))\n",
            "DZ0418",
        ),
        (
            "untied_reference_result",
            "    let p = c::make_person(\"a\")\n    let r = c::score_ref(p)\n    println!(\"{}\", r)\n",
            "DZ0418",
        ),
        (
            "untied_results_in_unsafe",
            "    let p = c::make_person(\"a\")\n    let s = unsafe { c::first_score(p) or return }\n    \
             let r = unsafe { c::score_ref(p) }\n    println!(\"{} {}\", s, r)\n",
            "",
        ),
        // `nonnull` and `_Nonnull` refuse `null`; a pointer with neither takes it.
        ("null_to_nonnull_attribute", "    println!(\"{}\", c::nn_len(null))\n", "DZ0712"),
        ("null_to_nonnull_type", "    println!(\"{}\", c::nn_len2(null))\n", "DZ0712"),
        ("null_to_nullable", "    println!(\"{}\", c::name_len(null))\n", ""),
        // The recipe's `frees`: the handle is gone after the call.
        (
            "freed_handle_used",
            "    let p = c::make_person(\"a\")\n    c::free_person(p)\n    c::free_person(p)\n",
            "DZ0401",
        ),
        (
            "freed_handle_replaced",
            "    let mut p = c::make_person(\"a\")\n    c::free_person(p)\n    \
             p = c::make_person(\"b\")\n    c::free_person(p)\n",
            "",
        ),
        // The recipe's `spans`: a pointer and its length are one slice.
        (
            "span_given_a_slice",
            "    let mut xs = [0, 0, 0]\n    c::fill_n(&mut xs, 1)\n    println!(\"{}\", xs[2])\n",
            "",
        ),
        ("span_takes_no_length", "    let mut xs = [0, 0, 0]\n    c::fill_n(&mut xs, 3, 1)\n", "DZ0504"),
        // A callback may run on any thread, so a `#[main_thread]` function is none, unless
        // the recipe's `same_thread` names the function taking it or the field holding it
        // (T-0366, D-0151). `on_main` calls C, which needs the main thread.
        (
            "main_thread_callback_refused",
            "    println!(\"{}\", c::run_cb(on_main, 1))\n}\n\n#[main_thread]\n\
             fn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "DZ0594",
        ),
        (
            "main_thread_callback_in_a_field_refused",
            "    println!(\"{}\", c::run_hooks(c::Hooks{ anywhere: on_main }))\n}\n\n\
             #[main_thread]\nfn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "DZ0594",
        ),
        (
            "main_thread_callback_named_same_thread",
            "    println!(\"{} {}\", c::run_cb_here(on_main, 1), c::run_hooks(c::Hooks{ on_main: on_main }))\n\
             }\n\n#[main_thread]\nfn on_main(x: i32) -> i32 {\n    return x + c::name_len(\"a\") as i32\n",
            "",
        ),
        (
            "plain_callback_anywhere",
            "    println!(\"{}\", c::run_cb(plain, 1))\n}\n\nfn plain(x: i32) -> i32 {\n    return x + 1\n",
            "",
        ),
    ];
    for (name, body, code) in cases {
        let dir = scratch(
            &format!("dz_c_hazard_{name}"),
            "[module]\nname = \"h\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = { open = true }\nc = { cpp = \"api\" }\n\n\
             [cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n\
             frees = [\"free_person\"]\nspans = [\"fill_n(out, n)\"]\n\
             same_thread = [\"run_cb_here\", \"Hooks.on_main\"]\n",
            &format!("on start() {{\n{body}}}\n"),
        );
        std::fs::write(dir.join("api.h"), HEADER).unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        let _ = std::fs::remove_dir_all(&dir);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        if code.is_empty() {
            assert_eq!(stderr.matches("error[").count(), 0, "{name}: expected no error:\n{stderr}");
            continue;
        }
        assert_eq!(stderr.matches("error[").count(), 1, "{name}: expected one error:\n{stderr}");
        assert!(stderr.contains(&format!("error[{code}]")), "{name}: expected {code}:\n{stderr}");
    }
}

/// A recipe's `frees` and `spans` name what the header declares (spec §15.1, T-0378): a
/// function it does not, a parameter the function lacks, and a pair that is not a pointer
/// and a length are each one error.
#[test]
fn a_recipe_frees_and_spans_what_the_header_declares() {
    let dir = scratch(
        "dz_import_frees_spans",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nfrees = [\"free_nobody\", \"fill_n\"]\nspans = [\"fill_n(v, n)\", \"fill_n(out, count)\", \"fill_n(out, n)\"]\n",
        "on start() {\n    let mut xs = [1, 2]\n    api::fill_n(&mut xs, 0)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\n#include <stddef.h>\nvoid fill_n(int* out, size_t n, int v);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[").count(), 3, "expected three errors:\n{stderr}");
    assert_eq!(stderr.matches("error[DZ0004]").count(), 3, "{stderr}");
}

/// A C header's enum is the header's own type in the C output, not the integer holding it:
/// MSVC holds every C enum in an `int` and takes a pointer to one as a type of its own, so
/// SDL's `SDL_GetRenderDrawBlendMode(r, &mode)` failed `/WX` when `mode` was a `uint32_t`
/// (T-0745). Both spellings: a tagged enum, and one a typedef names.
#[test]
fn a_c_headers_enum_is_the_headers_own_type() {
    let dir = scratch(
        "dz_import_enum_type",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\n",
        "on start() {\n    let mut m = api::Mode::MODE_A\n    api::get_mode(&mut m)\n    let mut s = api::Side::SIDE_L\n    api::get_side(&mut s)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef enum Mode { MODE_A, MODE_B } Mode;\ntypedef enum { SIDE_L, SIDE_R } Side;\nvoid get_mode(Mode* out);\nvoid get_side(Side* out);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        let _ = std::fs::remove_dir_all(&dir);
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    let c = std::fs::read_to_string(dir.join("build/c/a.c")).unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    assert!(c.contains("typedef enum Mode c__api_Mode;"), "{c}");
    assert!(c.contains("typedef Side c__api_Side;"), "{c}");
}

/// A C++ class two imports read is one type, described by one of them, and what each recipe
/// says of its members holds (spec §15.1, §15.2, T-0747): `vec`'s recipe says `V`'s
/// constructor runs on any thread, and `user`'s header, which includes `vec.hpp`, says
/// nothing of it. Before T-0747 the type was described by whichever import came first,
/// here `user`, and calling the constructor off the main thread was DZ0592, as ImGui's
/// `ImVec2` was in a backend binding over the imgui binding.
#[test]
fn a_class_two_imports_read_keeps_each_recipe_s_word_on_it() {
    let dir = scratch(
        "dz_import_shared_class",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nuser = { cpp = \"user\" }\nvec = { cpp = \"vec\" }\n\n[cpp.libs.user]\ninclude_dirs = [\".\"]\nimport = [\"user.hpp\"]\nkeeps = []\n\n[cpp.libs.vec]\ninclude_dirs = [\".\"]\nimport = [\"vec.hpp\"]\nkeeps = []\nthread_safe = [\"V::V\"]\n",
        "fn sum() -> f32 {\n    let v = vec::V(1, 2)\n    return v.x + v.y\n}\n\non start() {\n    let _ = sum()\n}\n",
    );
    std::fs::write(
        dir.join("vec.hpp"),
        "#pragma once\nstruct V {\n    float x, y;\n    V(float x_, float y_) : x(x_), y(y_) {}\n};\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("user.hpp"),
        "#pragma once\n#include \"vec.hpp\"\nfloat length(V v);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    assert!(!stderr.contains("error["), "{stderr}");
}

/// A literal of a C header's struct gives an array member its value, whether a literal
/// array or any other, and the C compiles (spec §15.2, T-0744): the member is the C array
/// itself, so it is copied in after the rest, never initialised with Dazzle's own array
/// struct. Before T-0744 `dz check` passed SDL 2's `SDL_RendererInfo{ texture_formats: [0,
/// …] }` and gcc refused its C, "incompatible types when initializing type 'unsigned int'".
#[test]
fn a_c_struct_literal_gives_its_array_member_a_value() {
    let dir = scratch(
        "dz_c_array_member_literal",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nnative = { cpp = \"info\" }\n\n[cpp.libs.info]\ninclude_dirs = [\".\"]\nimport = [\"info.h\"]\nkeeps = []\n",
        "fn make(f: [4]u32, n: i32) -> native::Info {\n    return native::Info{ name: null, formats: f, count: n }\n}\n\non start() {\n    let a = native::Info{ name: null, formats: [1, 2, 3, 4], count: 0 }\n    let b = make([10, 20, 30, 40], 3)\n    let c = native::Info{ count: 5 }\n    println!(\"{} {} {} {}\", native::info_sum(a), native::info_sum(b), b.formats[2], native::info_sum(c))\n}\n",
    );
    std::fs::write(
        dir.join("info.h"),
        "#pragma once\ntypedef struct Info { const char *name; unsigned formats[4]; int count; } Info;\nstatic inline unsigned info_sum(Info i) {\n    unsigned s = (unsigned)i.count;\n    for (int k = 0; k < 4; k++) s += i.formats[k];\n    return s;\n}\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["run", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let stdout = String::from_utf8_lossy(&out.stdout).into_owned();
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(out.status.success(), "{stderr}");
    assert_eq!(normalise(&stdout), "10 103 30 5");
}

/// A recipe's `same_thread` names a function the header declares or a field holding a
/// callback (spec §15.1, D-0151): a misspelt one is an error, each.
#[test]
fn a_recipe_same_thread_names_what_the_header_declares() {
    let dir = scratch(
        "dz_import_same_thread",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nsame_thread = [\"run_cb\", \"run_cbs\", \"Hooks.on_main\", \"Hooks.count\", \"Hook.on_main\", \"g_cb\", \"g_cbs\", \"g_count\"]\n",
        "on start() {\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\nint run_cb(int (*cb)(int), int x);\n\
         typedef struct Hooks { int (*on_main)(int); int count; } Hooks;\n\
         extern int (*g_cb)(int);\nextern int (*g_cbs[2])(int);\nextern int g_count;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[DZ0004]").count(), 4, "expected four errors:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 4, "{stderr}");
}

/// A callback that needs the main thread is told of its recipe's `same_thread` where it lacks
/// the mark too (spec §15.1, §22.5, T-1104); a module with no C is not.
#[test]
fn a_callback_without_its_mark_is_told_of_same_thread() {
    let source = |last: &str| {
        format!(
            "static n: i32 = 0\n\n#[main_thread]\nfn tick() {{\n    n += 1\n}}\n\nfn on_event(x: i32) -> i32 \
             {{\n    unsafe {{\n        tick()\n    }}\n    return x\n}}\n\non start() {{\n    println!(\"{{}}\", \
             {last}(on_event, 1))\n}}\n"
        )
    };
    let said = |test: &str, recipe: &str, main: &str| {
        let manifest = format!(
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true \
             }}\n{recipe}"
        );
        let dir = scratch(test, &manifest, main);
        std::fs::write(dir.join("api.h"), "#pragma once\nint run_cb(int (*cb)(int), int x);\n")
            .unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        String::from_utf8_lossy(&out.stderr).to_string()
    };
    let recipe = "api = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = \
                  [\"api.h\"]\nkeeps = []\n";
    let c = said("dz_callback_unmarked", recipe, &source("api::run_cb"));
    if c.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(c.contains("DZ0592") && c.contains("`same_thread`"), "{c}");
    let own = format!(
        "{}\nfn run_cb(f: fn(i32) -> i32, x: i32) -> i32 {{\n    return f(x)\n}}\n",
        source("run_cb")
    );
    let own = said("dz_callback_unmarked_no_c", "", &own);
    assert!(own.contains("DZ0592") && !own.contains("`same_thread`"), "{own}");
}

/// A recipe may import a header for one target alone, and vouch there for what it declares, as
/// Emscripten's is the web's (spec §15.1, T-1098): the web's build holds each name to the header,
/// and the host's has no module by the recipe's key, and no error for want of one.
#[test]
fn a_recipe_vouches_for_one_targets_functions_in_its_table() {
    let manifest = |base: &str, web: &str| {
        format!(
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = \
             true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api.target.web]\nimport = [\"api.h\"]\n{web}\n\
             [cpp.libs.api]\ninclude_dirs = [\".\"]\n{base}\n"
        )
    };
    let guarded = "static n: i32 = 0\n\n#if OS_WEB {\n    #[main_thread]\n    fn frame(x: i32) -> i32 \
                   {\n        n += x\n        return n\n    }\n}\n\n#[main_thread]\non start() {\n    \
                   n += 1\n    #if OS_WEB {\n        println!(\"{}\", api::run_cb(frame, 1))\n    }\n}\n";
    let bare = "on start() {\n    println!(\"{}\", api::count())\n}\n";
    let whole = "keeps = []\nthread_safe = [\"count\"]\nsame_thread = [\"run_cb\"]";
    let said = |test: &str, manifest: &str, main: &str, web: bool| {
        let dir = scratch(&format!("dz_import_one_target_{test}"), manifest, main);
        std::fs::write(
            dir.join("api.h"),
            "#pragma once\nint run_cb(int (*cb)(int), int x);\nint count(void);\n",
        )
        .unwrap();
        let mut c = Command::new(dz());
        c.args(["check", dir.to_str().unwrap()]);
        if web {
            c.args(["--target", "web"]);
        }
        let stderr = String::from_utf8_lossy(&c.output().unwrap().stderr).to_string();
        let _ = std::fs::remove_dir_all(&dir);
        stderr
    };
    let ok = manifest("", whole);
    let web = said("web", &ok, guarded, true);
    if web.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(!web.contains("error["), "{web}");
    let host = said("host", &ok, guarded, false);
    assert!(!host.contains("error["), "{host}");
    // Outside an `#if`, the host is told which target has it.
    let host = said("host_bare", &ok, bare, false);
    assert!(host.matches("error[").count() == 1 && host.contains("`#if OS_WEB`"), "{host}");
    // Without the key the callback is refused, and a name is held to the header.
    let web = said("unsaid", &manifest("", "keeps = []"), guarded, true);
    assert!(web.matches("error[").count() == 1 && web.contains("DZ0594"), "{web}");
    let web =
        said("misspelt", &manifest("", "keeps = []\nowns = [\"cuont\"]"), "on start() {}\n", true);
    assert!(web.matches("error[").count() == 1 && web.contains("`cuont`"), "{web}");
    // A target's list adds to the base's, and its `false` answers a `true`, whichever is first.
    let calls = "fn off_the_main_thread() {\n    #if OS_WEB {\n        println!(\"{}\", api::count())\n    \
                 }\n}\n\non start() {\n    off_the_main_thread()\n}\n";
    let listed = manifest("thread_safe = [\"run_cb\"]", "keeps = []\nthread_safe = [\"count\"]");
    let web = said("listed", &listed, calls, true);
    assert!(!web.contains("error["), "{web}");
    let not = manifest("thread_safe = true", "keeps = []\nthread_safe = false");
    let web = said("not", &not, calls, true);
    assert!(web.matches("error[").count() == 1 && web.contains("DZ0592"), "{web}");
    // A recipe that imports nowhere is the mistake it was.
    let nowhere = said("nowhere", &ok.replace("import = [\"api.h\"]\n", ""), bare, false);
    assert!(nowhere.contains("DZ0003"), "{nowhere}");
}

/// A recipe's `static_text` names a function the header declares that returns C's text (spec
/// §15.1, T-0421): a misspelt one, and one returning a number, are an error each.
#[test]
fn a_recipe_static_text_names_a_function_returning_text() {
    let dir = scratch(
        "dz_import_static_text",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\nkeeps = []\nstatic_text = [\"api_name\", \"api_bytes\", \"api_nam\", \"api_count\"]\n",
        "on start() {\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\nconst char *api_name(void);\nconst unsigned char *api_bytes(void);\nint api_count(void);\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("error[DZ0004]").count(), 2, "expected two errors:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 2, "{stderr}");
}

#[test]
fn a_c_bit_field_has_no_address() {
    // spec §15.2 — a bit-field is a few bits inside another member, and C++ has no pointer
    // or reference to one. The ordinary field beside it is unaffected.
    let dir = scratch(
        "dz_import_bitfield",
        "[module]\nname = \"b\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "on start() {\n    let mut bits: api::Bits\n    let on = &mut bits.on\n    \
         let count = &mut bits.count\n    println!(\"{}\", bits.count)\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef struct Bits { unsigned int on : 1; int count; } Bits;\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0706").count(), 1, "expected one bit-field error:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_c_array_member_is_copied_unless_its_struct_is_packed() {
    // spec §15.2, D-0230: an array of plain data is a value, read and written whole. One in a
    // packed struct may sit at any byte, which the copy's type does not allow.
    let dir = scratch(
        "dz_import_carray",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "on start() {\n    let mut box: api::Box\n    let first = box.items[0]\n    \
         let n = box.items.len\n    let copied = box.items\n    box.items = [1, 2, 3, 4]\n    \
         println!(\"{} {} {}\", first, n, copied[0])\n    let tight: api::Tight\n    \
         let one = tight.items[1]\n    let whole = tight.items\n    \
         println!(\"{} {}\", one, whole[0])\n    let outer: api::Outer\n    \
         let inside = outer.boxes[1].items\n    println!(\"{}\", inside[0])\n}\n",
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\ntypedef struct Box { int items[4]; } Box;\n#pragma pack(push, 1)\n\
         typedef struct Tight { char c; int items[4]; } Tight;\n\
         typedef struct Outer { char c; Box boxes[2]; } Outer;\n#pragma pack(pop)\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0707").count(), 2, "expected two array-copy errors:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 2, "and nothing else:\n{stderr}");
    assert!(stderr.contains("whole = tight.items"), "the packed one's:\n{stderr}");
    assert!(stderr.contains("outer.boxes[1].items"), "one in a packed struct's:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0230: a `List` of an imported C++ class with no default constructor is a list like any
/// other (`tests/run/cppinterop` builds one), but `resize`, which builds elements at their
/// default, is refused where it is called (DZ0590), once.
#[test]
fn resize_of_a_class_with_no_default_is_refused() {
    let dir = scratch(
        "dz_import_no_default",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.hpp\"]\nkeeps = []\n",
        "on start() {\n    let mut xs = List<api::Pinned>()\n    xs.push(api::Pinned(1))\n    \
         xs.resize(3)\n    println!(\"{}\", xs.len())\n}\n",
    );
    std::fs::write(
        dir.join("api.hpp"),
        "#pragma once\nclass Pinned {\npublic:\n    explicit Pinned(int v) : value(v) {}\n    \
         int get() const { return value; }\nprivate:\n    int value;\n};\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0590").count(), 1, "expected one DZ0590:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "and nothing else:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// T-0021: an imported integer constant is untyped as a literal is, and checked as one: it
/// converts to a type its value fits (`SMALL` to `u8`, `SOME_BIG` to `i64`), and is
/// `DZ0502` where it does not (`SOME_BIG` to `u8`), once, at the use.
#[test]
fn an_imported_constant_is_range_checked_as_a_literal() {
    let dir = scratch(
        "dz_import_const_range",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        "on start() {\n    let b: u8 = api::SOME_BIG\n    let s: u8 = api::SMALL\n    \
         let w: i64 = api::SOME_BIG\n    println!(\"{} {} {}\", b, s, w)\n}\n",
    );
    std::fs::write(dir.join("api.h"), "#pragma once\n#define SOME_BIG 300\n#define SMALL 7\n")
        .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    assert_eq!(stderr.matches("DZ0502").count(), 1, "expected one DZ0502:\n{stderr}");
    assert_eq!(stderr.matches("error[").count(), 1, "and nothing else:\n{stderr}");
    assert!(stderr.contains(":2:"), "at the narrowing use, line 2:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// An imported integer constant is refused wherever a literal of its value would be (spec
/// §15.2, D-0038, T-0949): with nothing to type it, past an `i32`; as an operand, a label, an
/// element and an arm of a type that does not hold it; and twice in one `switch`.
/// `tests/run/foreign_numbers` has the uses that hold.
#[test]
fn an_imported_constant_that_does_not_fit_is_refused_as_a_literal() {
    let source = "fn take(n: u32) {}\n\
        on start() {\n\
        \x20   let a = c::MASK\n\
        \x20   println!(\"{}\", c::BIG)\n\
        \x20   take(c::BIG)\n\
        \x20   let i: i8 = -c::OVER\n\
        \x20   let s: i32 = 5\n\
        \x20   let t = s & c::MASK\n\
        \x20   let u = c::MASK > s\n\
        \x20   let k: u8 = 1\n\
        \x20   let p = if s > 3 { k } else { c::OVER2 }\n\
        \x20   let q: u8? = c::OVER2\n\
        \x20   switch s {\n\
        \x20       case c::ONE { }\n\
        \x20       case 1 { }\n\
        \x20       default { }\n\
        \x20   }\n\
        \x20   let z = s / c::NIL\n\
        }\n";
    let dir = scratch(
        "dz_import_const_refused",
        "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
        source,
    );
    std::fs::write(
        dir.join("api.h"),
        "#pragma once\n#define MASK 0xFFFFFFFF\n#define BIG 5000000000\n#define OVER 129\n\
         #define OVER2 300\n#define NIL 0\nenum E { ONE = 1 };\n",
    )
    .unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    if stderr.contains("DZ0703") {
        return; // no libclang here
    }
    for (code, line) in [
        ("DZ0502", 3),
        ("DZ0502", 4),
        ("DZ0502", 5),
        ("DZ0502", 6),
        ("DZ0502", 8),
        ("DZ0502", 9),
        ("DZ0502", 11),
        ("DZ0502", 12),
        ("DZ0548", 15),
        ("DZ0580", 18),
    ] {
        let at = format!("main.dz:{line}:");
        let found = stderr.split("error[").any(|d| d.starts_with(code) && d.contains(&at));
        assert!(found, "no {code} on line {line}:\n{stderr}");
    }
    assert_eq!(stderr.matches("error[").count(), 10, "and nothing else:\n{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A C header's name for a number is that number: another type is refused for it as it is for the
/// number, one `impl` is the other's, and a name the header has not is said to be missing (spec
/// §15.2, D-0239).
#[test]
fn a_c_number_s_name_is_the_number() {
    let cases = [
        ("alias", "    let e: c::Enum = 3\n    let n: u32 = e\n    println!(\"{}\", n + e)\n", ""),
        ("cast", "    println!(\"{}\", 3 as c::Wide as f64 as c::Real)\n", ""),
        (
            "other_type",
            "    let e: c::Enum = 3\n    let n: i32 = e\n    println!(\"{}\", n)\n",
            "DZ0501",
        ),
        ("too_big", "    let s: c::Small = 300\n    println!(\"{}\", s)\n", "DZ0502"),
        ("no_such_name", "    let s: c::Smal = 3\n    println!(\"{}\", s)\n", "DZ0301"),
        ("the_tag", "    let f: c::Flags = 3\n    println!(\"{}\", f as i32)\n", "DZ0501"),
        (
            "two_impls",
            "}\n\ntrait Go {\n    fn go(&self)\n}\n\nimpl Go for u32 {\n    fn go(&self) {}\n}\n\n\
             impl Go for c::Enum {\n    fn go(&self) {}\n",
            "DZ0540",
        ),
    ];
    for (name, body, code) in cases {
        let dir = scratch(
            &format!("dz_number_names_{name}"),
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\nc = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = [\"api.h\"]\n",
            &format!("on start() {{\n{body}}}\n"),
        );
        std::fs::write(
            dir.join("api.h"),
            "#pragma once\ntypedef unsigned int Enum;\ntypedef long Wide;\ntypedef float Real;\n\
             typedef unsigned char Small;\ntypedef int Flags;\nenum Flags { A = 1 };\n",
        )
        .unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        if stderr.contains("DZ0703") {
            return; // no libclang here
        }
        if code.is_empty() {
            assert!(out.status.success(), "`{name}`:\n{stderr}");
        } else {
            assert!(stderr.contains(&format!("error[{code}]")), "`{name}`, no {code}:\n{stderr}");
            assert_eq!(stderr.matches("error[").count(), 1, "`{name}`:\n{stderr}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// A recipe's `send` makes a handle over the library's type `Send` and nothing more (spec §15.1,
/// §22.2, D-0236): not `Share`, not a struct with something else that stays, not a pointer it does
/// not own. An entry that names no type of the library is an error at its line.
#[test]
fn a_recipes_send_reaches_its_own_types_alone() {
    let said = |test: &str, keys: &str, field: &str, on_drop: &str, bound: &str, web: bool| {
        let dir = scratch(
            &format!("dz_import_send_{test}"),
            &format!(
                "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = \
                 true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\n\
                 import = [\"api.h\"]\nkeeps = []\nthread_safe = {}\n{keys}\n",
                on_drop.is_empty()
            ),
            &format!(
                "struct Held {{\n    pub s: own ^mut api::Stream = null\n{field}}}\n\nimpl Drop for Held \
                 {{\n{on_drop}    fn drop(&mut self) {{\n        api::stream_close(s)\n    \
                 }}\n}}\n\nfn asks<T: {bound}>(_value: &T) {{\n}}\n\non start() {{\n    let h = \
                 Held{{}}\n    asks(&h)\n}}\n"
            ),
        );
        std::fs::write(
            dir.join("api.h"),
            "#pragma once\ntypedef struct Stream Stream;\ntypedef Stream Channel;\n\
             typedef enum Mode { MODE_A } Mode;\ntypedef int Rate;\nvoid stream_close(Stream *s);\n",
        )
        .unwrap();
        let mut c = Command::new(dz());
        c.args(["check", dir.to_str().unwrap()]);
        if web {
            c.args(["--target", "web"]);
        }
        let stderr = String::from_utf8_lossy(&c.output().unwrap().stderr).to_string();
        let _ = std::fs::remove_dir_all(&dir);
        stderr
    };
    let send = "send = [\"Stream\"]";
    let ok = said("ok", send, "", "", "Send", false);
    if ok.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(!ok.contains("error["), "{ok}");
    // By another name of the header's for it.
    let alias = said("alias", "send = [\"Channel\"]", "", "", "Send", false);
    assert!(!alias.contains("error["), "{alias}");
    let refused = |said: String, code: &str, what: &str| {
        assert_eq!(said.matches("error[").count(), 1, "{said}");
        assert!(said.contains(&format!("error[{code}]")) && said.contains(what), "{said}");
    };
    // Unsaid, it is refused, and told which key says it.
    refused(said("unsaid", "", "", "", "Send", false), "DZ0531", "send = [\"Stream\"]");
    refused(said("share", send, "", "", "Share", false), "DZ0531", "`Share`");
    refused(
        said("rc", send, "    pub count: Rc<i32> = Rc<i32>(1)\n", "", "Send", false),
        "DZ0531",
        "`count`",
    );
    refused(
        said("lent", send, "    pub other: ^mut api::Stream = null\n", "", "Send", false),
        "DZ0531",
        "`other`",
    );
    refused(said("drop", send, "", "    #[main_thread]\n", "Send", false), "DZ0531", "main thread");
    for name in ["Straem", "Mode", "Rate", "stream_close"] {
        let keys = format!("send = [\"Stream\", \"{name}\"]");
        refused(said(name, &keys, "", "", "Send", false), "DZ0004", &format!("`{name}`"));
    }
    // One target's table adds to the library's, as `keeps` does.
    let web = "[cpp.libs.api.target.web]\nsend = [\"Stream\"]";
    let there = said("web", web, "", "", "Send", true);
    assert!(!there.contains("error["), "{there}");
    refused(said("host", web, "", "", "Send", false), "DZ0531", "`Stream`");
}

/// A type a recipe's `send` names crosses in a struct that owns one, and held no other way: one
/// held by value may be a copy, whose pointers are the first one's too (T-1194).
#[test]
fn a_sent_c_type_held_by_value_stays() {
    let said = |test: &str, body: &str| {
        let dir = scratch(
            &format!("dz_import_sent_{test}"),
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = \
             true }\napi = { cpp = \"api\" }\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = \
             [\"api.h\"]\nkeeps = []\nthread_safe = true\nowns = [\"block_new\"]\nsend = \
             [\"Block\", \"Pair\"]\n",
            &format!(
                "struct Owner {{\n    pub p: own ^mut api::Block = null\n}}\n\nimpl Drop for Owner \
                 {{\n    fn drop(&mut self) {{\n        api::block_delete(p)\n    }}\n}}\n\nstruct \
                 Holder {{\n    pub b: api::Block\n}}\n\nunion Either {{\n    one {{\n        b: \
                 api::Block\n    }}\n    off {{}}\n}}\n\nfn asks<T: Send>(_value: &T) {{\n}}\n\nfn \
                 work(b: api::Block) {{\n    let _ = b\n}}\n\nfn bump(_b: &mut api::Block) {{\n}}\n\n\
                 on start() {{\n    let b = api::block_of(1)\n    {body}\n}}\n"
            ),
        );
        std::fs::write(
            dir.join("api.h"),
            "#pragma once\ntypedef struct Block { int *data; int n; } Block;\ntypedef struct Pair \
             { int a, b; } Pair;\nBlock block_of(int n);\nBlock *block_new(int n);\nvoid \
             block_delete(Block *b);\n",
        )
        .unwrap();
        let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        String::from_utf8_lossy(&out.stderr).to_string()
    };
    let ok =
        "let _ = b\n    asks(&Owner{ p: api::block_new(1) })\n    asks(&api::Pair{ a: 1, b: 2 })";
    let ok = said("ok", ok);
    if ok.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(!ok.contains("error["), "{ok}");
    for (test, body, code) in [
        ("bare", "asks(&b)", "DZ0531"),
        ("spawned", "let mut t = spawn(work, b)\n    t.join()", "DZ0531"),
        ("tuple", "asks(&(1, b))", "DZ0531"),
        ("array", "asks(&[b, b])", "DZ0531"),
        ("list", "let _ = b\n    asks(&List<api::Block>())", "DZ0531"),
        ("optional", "let o: api::Block? = b\n    asks(&o)", "DZ0531"),
        ("field", "asks(&Holder{ b: b })", "DZ0531"),
        ("union", "asks(&Either::one{ b: b })", "DZ0531"),
        ("boxed", "asks(&Box<api::Block>(b))", "DZ0531"),
        ("parallel", "let mut c = b\n    parallel {\n        bump(&mut c)\n    }", "DZ0599"),
        (
            "passes",
            "let mut cs = [b, b]\n    parallel for &mut c in cs {\n        bump(&mut c)\n    }",
            "DZ0599",
        ),
    ] {
        let said = said(test, body);
        assert_eq!(said.matches("error[").count(), 1, "{test}: {said}");
        assert!(said.contains(&format!("error[{code}]")), "{test}: {said}");
        assert!(test == "union" || said.contains("`own ^mut Block`"), "{test}: {said}");
    }
}

/// The headers a recipe's `tags` is read against: a union whose first member is its tag, a struct
/// with a tag beside an anonymous union, and one of numbers alone.
const TAGGED_H: &str = "#pragma once\n#include <stdbool.h>\n#include <stdint.h>\n\
    typedef enum EventKind { EV_KEY = 768, EV_KEY_UP, EV_MOVE = 1024 } EventKind;\n\
    #define EV_BIG 5000000000\n\
    typedef struct KeyEvent { uint32_t type; bool down; int32_t code; } KeyEvent;\n\
    typedef struct MoveEvent { uint32_t type; float x; } MoveEvent;\n\
    typedef union Event { uint32_t type; KeyEvent key; MoveEvent drag; uint8_t pad[64]; } Event;\n\
    bool poll(Event *e);\nEvent make(int32_t code);\nint32_t code_of(const Event *e);\n\
    typedef enum ValueKind { VALUE_INT = 1, VALUE_FLAG } ValueKind;\n\
    typedef struct Value { int32_t id; ValueKind kind; union { int32_t whole; bool flag; }; \
    int32_t other; unsigned bits : 3; } Value;\n\
    typedef struct Nums { int16_t tag; union { struct { float r; } a; struct { float r; } b; \
    int32_t n; } u; } Nums;\n\
    typedef struct Few { unsigned kind : 3; signed int sign : 3; union { int32_t n; float r; }; } Few;\n";

/// `dz check` of a program using `TAGGED_H` with the recipe's `keys`; what it printed.
fn tagged_check(test: &str, keys: &str, program: &str) -> String {
    let dir = scratch(
        &format!("dz_import_tags_{test}"),
        &format!(
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = \
             true }}\napi = {{ cpp = \"api\" }}\n\n[cpp.libs.api]\ninclude_dirs = [\".\"]\nimport = \
             [\"api.h\"]\nkeeps = []\nthread_safe = true\n{keys}\n"
        ),
        program,
    );
    std::fs::write(dir.join("api.h"), TAGGED_H).unwrap();
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    String::from_utf8_lossy(&out.stderr).to_string()
}

const TAGS: &str = "tags = { \"Event.type\" = { key = [\"EV_KEY\", \"EV_KEY_UP\"], drag = \
    \"EventKind::EV_MOVE\" }, \"Value.kind\" = { whole = \"VALUE_INT\", flag = 2 }, \"Nums.tag\" = \
    { \"u.a\" = -1, \"u.b\" = [1, 2] } }";

/// A C type its recipe gives a tag is read in a `switch`, which the tag decides, and what would
/// leave the two apart is written in `unsafe` (spec §15.2, D-0237).
#[test]
fn a_tagged_c_union_is_switched_on_by_its_tag() {
    let said = |test: &str, body: &str| {
        let program = format!(
            "struct Held {{\n    pub ev: api::Event\n}}\n\nfn \
             bump(_n: &mut i32) {{\n}}\n\nfn f(ev: &mut api::Event, v: &mut api::Value, n: &mut \
             api::Nums, h: &mut Held) kills ev, v, h.ev {{\n{body}\n}}\n\non start() {{\n    let mut \
             ev = api::Event{{}}\n    let mut v = api::Value{{}}\n    let mut n = api::Nums{{}}\n    \
             let mut h = Held{{}}\n    f(&mut ev, &mut v, &mut n, &mut h)\n}}\n"
        );
        tagged_check(&format!("use_{test}"), TAGS, &program)
    };
    let first = said("whole", "    switch ev {\n        case key(&k) { println!(\"{}\", k.down) }\n        case drag(m) { println!(\"{}\", m.x) }\n        case other(t) { println!(\"{}\", t) }\n    }");
    if first.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(!first.contains("error["), "{first}");
    // What needs no `unsafe`: a `default`, a member of a struct whose tag is beside it written in
    // its own arm, numbers alone in any way, a whole value, and C's own writes.
    for (test, body) in [
        ("default", "    switch ev {\n        case drag(_) {}\n        default {}\n    }"),
        ("beside", "    switch v {\n        case flag(&mut b) { b = !b }\n        default {}\n    }"),
        ("numbers", "    n.tag = 1\n    n.u.a.r = 2.0\n    println!(\"{}\", n.u.b.r)"),
        ("numbers_mut", "    switch n {\n        case a(&mut a) { a.r = 1.0 }\n        default {}\n    }"),
        ("literal", "    n = api::Nums{ tag: 2 }"),
        ("assigned", "    ev = api::make(3)\n    h.ev = ev"),
        ("polled", "    while api::poll(&mut ev) {}"),
        ("elsewhere", "    v.id = 4\n    v.other = 5"),
        ("in_unsafe", "    unsafe {\n        ev.type = 768\n        ev.key.down = true\n    }"),
        ("read_number", "    println!(\"{} {}\", ev.type, ev.key.code)"),
        (
            "again",
            "    switch ev {\n        case key(&k) {\n            println!(\"{}\", k.code)\n            \
             ev = api::make(3)\n        }\n        default {}\n    }",
        ),
    ] {
        let ok = said(test, body);
        assert!(!ok.contains("error["), "{test}: {ok}");
    }
    let stale = |change: &str| {
        format!(
            "    switch ev {{\n        case key(&k) {{\n            {change}\n            \
             println!(\"{{}}\", k.down)\n        }}\n        default {{}}\n    }}"
        )
    };
    let rest = "default {}";
    for (test, body, code, what) in [
        ("missing", "    switch ev {\n        case key(_) {}\n    }".to_owned(), "DZ0513", "`drag`, `other`"),
        ("unknown", format!("    switch ev {{\n        case kee(_) {{}}\n        {rest}\n    }}"), "DZ0505", "`kee`"),
        ("number", format!("    switch ev {{\n        case 768 {{}}\n        {rest}\n    }}"), "DZ0547", "names one of its members"),
        ("twice", format!("    switch ev {{\n        case key {{}}\n        case key {{}}\n        {rest}\n    }}"), "DZ0548", "`key`"),
        ("useless", format!("    switch ev {{\n        case key, drag, other {{}}\n        {rest}\n    }}"), "DZ0548", "never runs"),
        ("both", format!("    switch ev {{\n        case key, drag(m) {{ println!(\"{{}}\", m.x) }}\n        {rest}\n    }}"), "DZ0547", "`m`"),
        ("tag_ref", format!("    switch ev {{\n        case other(&t) {{ println!(\"{{}}\", t) }}\n        {rest}\n    }}"), "DZ0547", "the tag"),
        ("made", format!("    switch api::make(1) {{\n        case key(k) {{ println!(\"{{}}\", k.code) }}\n        {rest}\n    }}"), "DZ0501", "a place with a name"),
        ("write", "    ev.key.down = true".into(), "DZ0528", "writing `key`"),
        ("write_tag", "    ev.type = 768".into(), "DZ0528", "writing `type`"),
        ("write_more", "    ev.type += 1".into(), "DZ0528", "writing `type`"),
        ("write_byte", "    ev.pad[4] = 7".into(), "DZ0528", "writing `pad`"),
        ("write_loop", "    for &mut b in ev.pad {\n        b = 1\n    }".into(), "DZ0507", "`&mut`"),
        ("write_ref", "    bump(&mut ev.key.code)".into(), "DZ0528", "writing `key`"),
        ("write_held", "    h.ev.key.code = 4".into(), "DZ0528", "writing `key`"),
        ("write_kind", "    v.kind = .VALUE_FLAG".into(), "DZ0528", "writing `kind`"),
        ("write_anonymous", "    v.whole = 9".into(), "DZ0528", "writing `whole`"),
        ("literal_tag", "    ev = api::Event{ type: 768 }".into(), "DZ0528", "writing `type`"),
        ("literal_member", "    v = api::Value{ id: 1, whole: 9 }".into(), "DZ0528", "writing `whole`"),
        ("in_arm", format!("    switch ev {{\n        case key(&mut k) {{ k.code = 1 }}\n        {rest}\n    }}"), "DZ0528", "`key`"),
        // A member of an anonymous union shares its bytes as a union's does.
        ("read_anonymous", "    println!(\"{}\", v.flag)".into(), "DZ0528", "`flag`"),
        ("polled_after", stale("api::poll(&mut ev)"), "DZ0413", "`ev.key`"),
        ("assigned_after", stale("ev = api::make(2)"), "DZ0413", "`ev.key`"),
    ] {
        let said = said(test, &body);
        assert_eq!(said.matches("error[").count(), 1, "{test}: {said}");
        assert!(said.contains(&format!("error[{code}]")) && said.contains(what), "{test}: {said}");
    }
}

/// Each name and value of a recipe's `tags` is held to the header (spec §15.1, D-0237).
#[test]
fn a_recipes_tags_are_checked_against_the_header() {
    let program = "on start() {\n    let ev = api::Event{}\n    println!(\"{}\", ev.type)\n}\n";
    let first = tagged_check("keys_ok", TAGS, program);
    if first.contains("DZ0703") {
        return; // no libclang here
    }
    assert!(!first.contains("error["), "{first}");
    // Each value three bits hold, of either sign.
    for (test, entry) in [
        ("bits_ok", "\"Few.kind\" = { n = [0, 7] }"),
        ("sign_ok", "\"Few.sign\" = { n = [-4, 3] }"),
    ] {
        let said = tagged_check(test, &format!("tags = {{ {entry} }}"), program);
        assert!(!said.contains("error["), "{said}");
    }
    for (test, entry, what) in [
        ("type", "\"Evnt.type\" = { key = 768 }", "no struct or union"),
        ("alone", "\"Event\" = { key = 768 }", "no integer or enum"),
        ("tag", "\"Event.kind\" = { key = 768 }", "no integer or enum"),
        ("float", "\"MoveEvent.x\" = { type = 1 }", "no integer or enum"),
        ("member", "\"Event.type\" = { kye = 768 }", "no member `kye`"),
        ("itself", "\"Event.type\" = { type = 768 }", "the tag itself"),
        ("other", "\"Value.kind\" = { other = 1 }", "called `other`"),
        ("bits", "\"Value.kind\" = { bits = 1 }", "bit-field"),
        ("same", "\"Nums.tag\" = { \"u.a\" = { x = 1 } }", "a constant of the header's"),
        (
            "named",
            "\"Event.type\" = { key = 1, \"key.code\" = 2, \"drag.type\" = 3, \"key.type\" = 4 }",
            "two members are called `type`",
        ),
        ("value", "\"Event.type\" = { key = \"EV_KYE\" }", "no constant `EV_KYE`"),
        ("fits", "\"Event.type\" = { key = \"EV_BIG\" }", "never is"),
        ("negative", "\"Event.type\" = { key = -1 }", "never is"),
        ("bit_field", "\"Few.kind\" = { n = 8 }", "never is"),
        ("signed_bits", "\"Few.sign\" = { n = 4 }", "never is"),
        (
            "again",
            "\"Event.type\" = { key = 768, drag = [1024, \"EV_KEY\"] }",
            "given to a member already",
        ),
        ("none", "\"Event.type\" = { key = [] }", "at least one value"),
        ("table", "\"Event.type\" = \"key\"", "a table of members"),
    ] {
        let said = tagged_check(&format!("keys_{test}"), &format!("tags = {{ {entry} }}"), program);
        assert_eq!(said.matches("error[").count(), 1, "{test}: {said}");
        assert!(said.contains("error[DZ0004]") && said.contains(what), "{test}: {said}");
    }
    // One target's entry stands in place of the library's for the same tag.
    let web = "tags = { \"Event.type\" = { key = 1 } }\n\n[cpp.libs.api.target.windows]\ntags = { \
               \"Event.type\" = { key = 768, drag = 1024 } }\n\n[cpp.libs.api.target.linux]\ntags = { \
               \"Event.type\" = { key = 768, drag = 1024 } }\n\n[cpp.libs.api.target.macos]\ntags = { \
               \"Event.type\" = { key = 768, drag = 1024 } }";
    let uses =
        "on start() {\n    let ev = api::make(1)\n    switch ev {\n        case key(_) {}\n        \
                case drag(_) {}\n        case other(_) {}\n    }\n}\n";
    let there = tagged_check("keys_target", web, uses);
    assert!(!there.contains("error["), "{there}");
}
