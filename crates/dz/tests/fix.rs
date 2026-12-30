//! `dz check --format=json` and `dz fix` (T-0060): diagnostics a program can read, and the
//! fixes the compiler is certain of applied without anyone reading them.
//!
//! These drive the real binary on a project written to a temporary directory, and never
//! need a C++ compiler.

use std::path::{Path, PathBuf};
use std::process::Command;

fn dz() -> &'static str {
    env!("CARGO_BIN_EXE_dz")
}

/// A project of one file, `src/main.dz`, in a directory of its own.
fn project(name: &str, source: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_fix_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"fixme\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

fn json(dir: &Path) -> serde_json::Value {
    let out = Command::new(dz()).args(["check", "--format=json"]).arg(dir).output().unwrap();
    let text = String::from_utf8(out.stdout).unwrap();
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}):\n{text}"))
}

fn source(dir: &Path) -> String {
    std::fs::read_to_string(dir.join("src/main.dz")).unwrap().replace("\r\n", "\n")
}

#[test]
fn json_carries_spans_help_and_fix() {
    let dir = project(
        "json",
        "struct P {\n    pub count: i32\n}\n\non start() {\n    let p = P{ count: 1 }\n    println!(\"{}\", p.cuont)\n}\n",
    );
    let v = json(&dir);
    assert_eq!(v["errors"], 1, "{v}");
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0505");
    assert_eq!(d["severity"], "error");
    assert_eq!((d["line"].as_u64(), d["column"].as_u64()), (Some(7), Some(22)));
    assert_eq!(d["help"][0], "did you mean `count`?");
    // A guess is offered, never certain.
    assert_eq!(d["fix"]["certain"], false);
    let edit = &d["fix"]["edits"][0];
    assert_eq!(edit["text"], "count");
    let text = source(&dir);
    let (start, end) = (edit["start"].as_u64().unwrap(), edit["end"].as_u64().unwrap());
    assert_eq!(&text[start as usize..end as usize], "cuont", "byte offsets into the file");
}

/// Through a pipe, diagnostics are plain text, unless `CLICOLOR_FORCE` asks for colour, as
/// the website does when it records them; `NO_COLOR` wins over it. Both variables are set
/// or cleared here, since the host's own must not decide the answer.
#[test]
fn piped_diagnostics_are_coloured_only_when_forced() {
    let dir = project("colour", "on start() {\n    let x: i32 = \"no\"\n}\n");
    let check = |force: Option<&str>, no_color: Option<&str>| {
        let mut cmd = Command::new(dz());
        cmd.arg("check").arg(&dir).env_remove("CLICOLOR_FORCE").env_remove("NO_COLOR");
        if let Some(v) = force {
            cmd.env("CLICOLOR_FORCE", v);
        }
        if let Some(v) = no_color {
            cmd.env("NO_COLOR", v);
        }
        let out = cmd.output().unwrap();
        assert!(!out.status.success());
        String::from_utf8(out.stderr).unwrap().contains('\x1b')
    };
    assert!(!check(None, None), "a pipe gets no colour");
    assert!(check(Some("1"), None), "CLICOLOR_FORCE colours a pipe");
    assert!(!check(Some("0"), None), "CLICOLOR_FORCE=0 does not");
    assert!(!check(Some("1"), Some("1")), "NO_COLOR wins");
}

#[test]
fn a_clean_project_is_an_empty_list() {
    let dir = project("clean", "on start() {\n    println!(\"hi\")\n}\n");
    let v = json(&dir);
    assert_eq!(v["diagnostics"].as_array().map(Vec::len), Some(0), "{v}");
    assert_eq!(v["errors"], 0);
}

#[test]
fn fix_applies_what_is_certain_and_leaves_guesses() {
    let dir = project(
        "apply",
        "struct C {\n    pub n: i32\n\n    pub mut fn bump(&mut self) {\n        n += 1\n    }\n}\n\n\
         on start() {\n    let mut c = C{ n: 0 }\n    c.bump()\n    #println(\"{}\", c.n)\n}\n",
    );
    let dry = Command::new(dz()).args(["fix", "--dry-run"]).arg(&dir).output().unwrap();
    assert!(String::from_utf8_lossy(&dry.stdout).contains("would apply 2 fixes"));
    assert!(source(&dir).contains("mut fn"), "a dry run changes nothing");

    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("    pub fn bump(&mut self) {"), "{text}");
    assert!(text.contains("    println!(\"{}\", c.n)"), "{text}");

    // What the fixes uncovered: flow analysis now runs, and the unused variable it finds has
    // a certain fix of its own.
    std::fs::write(
        dir.join("src/main.dz"),
        text.replace("on start() {\n", "on start() {\n    let spare = 3\n"),
    )
    .unwrap();
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(source(&dir).contains("let _spare = 3"), "{}", source(&dir));
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

#[test]
fn fix_does_not_apply_a_guess() {
    let dir = project(
        "guess",
        "struct P {\n    pub count: i32\n}\n\non start() {\n    let p = P{ count: 1 }\n    println!(\"{}\", p.cuont)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(!out.status.success(), "the error is still there");
    assert!(source(&dir).contains("p.cuont"));
}

/// A `pub` method cannot name a private field in its clause (spec §6.7), so the fix for its
/// missing clause declares a tie for the field and names that. The tie's name is the
/// author's, so `dz fix` leaves it; taking each offer in turn, as an editor would, ends with
/// a program that checks.
#[test]
fn a_clause_through_a_private_field_is_offered_with_its_tie() {
    let dir = project(
        "hidden_tie",
        "struct Thing {\n    pub n: i32\n}\n\npub struct Shelf {\n    \
         m_things: List<Thing> = List<Thing>()\n    \
         m_names: List<String> = List<String>()   // who put them there\n\n    \
         pub fn add(&mut self, n: i32) {\n        m_things.push(Thing{ n: n })\n    }\n\n    \
         pub fn forget(&mut self) {\n        m_names.clear()\n    }\n}\n\n\
         on start() {\n    let mut s = Shelf{}\n    s.add(1)\n    s.forget()\n}\n",
    );
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(!source(&dir).contains("tie @"), "a guess is never applied");

    for _ in 0..2 {
        let v = json(&dir);
        let fix = v["diagnostics"]
            .as_array()
            .and_then(|ds| ds.iter().find(|d| d["code"] == "DZ0415"))
            .map(|d| d["fix"].clone())
            .unwrap_or_else(|| panic!("a DZ0415 with a fix: {v}"));
        assert_eq!(fix["certain"], false);
        // Last first, so each edit's offsets still hold.
        let mut edits: Vec<(usize, usize, String)> = fix["edits"]
            .as_array()
            .unwrap()
            .iter()
            .map(|e| {
                let at = |k: &str| e[k].as_u64().unwrap() as usize;
                (at("start"), at("end"), e["text"].as_str().unwrap().to_owned())
            })
            .collect();
        edits.sort_by_key(|e| std::cmp::Reverse(e.0));
        let mut text = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
        for (start, end, new) in edits {
            text.replace_range(start..end, &new);
        }
        std::fs::write(dir.join("src/main.dz"), text).unwrap();
    }
    let text = source(&dir);
    assert!(
        text.contains(
            "    m_names: List<String> = List<String>()   // who put them there\n\n    \
             tie @things = m_things@items\n    tie @names = m_names@items, m_names[*]\n\n"
        ),
        "{text}"
    );
    assert!(text.contains("pub fn add(&mut self, n: i32) kills self@things {"), "{text}");
    assert!(text.contains("pub fn forget(&mut self) kills self@names {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// T-0108: an assigned but unread variable is named again at each assignment, and the
/// rename `dz fix` applies reaches every one, so the program still compiles after it.
#[test]
fn renaming_an_unread_variable_renames_its_assignments() {
    let dir = project(
        "assigned",
        "fn tally(xs: &[]i32) {\n    let mut n = 0\n    for x in xs {\n        n += x\n    }\n    n = 3\n}\n\non start() {\n    tally([1, 2][..])\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(
        text.contains("let mut _n = 0") && text.contains("_n += x") && text.contains("_n = 3"),
        "{text}"
    );
    let v = json(&dir);
    assert_eq!(v["diagnostics"].as_array().map(Vec::len), Some(0), "{v}");
}

/// T-0827: taking the old `move(…)` off leaves the brackets where what is outside them would
/// take part of what was inside, and where a comment is in them.
#[test]
fn taking_move_off_does_not_change_what_is_computed() {
    let dir = project(
        "move_brackets",
        "fn two() -> i32 {\n    return 2\n}\n\non start() {\n    let a = 2\n    let p = false\n    \
         let q = true\n    let n = [1, 2]\n    println!(\"{}\", 3 * move(a + 1))\n    \
         println!(\"{}\", !move(p && q))\n    println!(\"{}\", -move(a))\n    \
         println!(\"{}\", 3 * move(two()) + move(n[1]))\n    \
         println!(\"{}\", move(/* why */ a))\n    println!(\"{}\", move(-a) as i64)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for want in
        ["3 * (a + 1))", "!(p && q))", ", -a)", "3 * two() + n[1])", "/* why */ a", "(-a) as i64"]
    {
        assert!(text.contains(want), "`{want}` in:\n{text}");
    }
    assert!(!text.contains("move"), "{text}");
    assert_eq!(json(&dir)["errors"], 0);
}

/// T-0649: a positional method's old name is renamed to its `_at` one, every one of them,
/// while a map's `insert` and `remove`, which take a key, are left as they are.
#[test]
fn a_positional_methods_old_name_is_renamed_to_at() {
    let dir = project(
        "positional",
        "on start() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    xs.insert(0, 2)\n    xs.insert_slice(1, &[3, 4])\n    let a = xs.remove(0)\n    let b = xs.swap_remove(0)\n    let mut s = String::from(\"ac\")\n    s.insert(1, s.char(0))\n    s.insert_str(0, \"x\")\n    let c = s.remove(0)\n    let mut m = HashMap<i32, i32>()\n    m.insert(1, 2)\n    let d = m.remove(&1) or 0\n    println!(\"{} {} {} {} {} {}\", a, b, c, d, xs.len(), s)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for renamed in [
        "xs.insert_at(0, 2)",
        "xs.insert_slice_at(1, ",
        "xs.remove_at(0)",
        "xs.swap_remove_at(0)",
        "s.insert_at(1, ",
        "s.insert_str_at(0, ",
        "s.remove_at(0)",
        "m.insert(1, 2)",
        "m.remove(&1)",
    ] {
        assert!(text.contains(renamed), "{renamed}:\n{text}");
    }
    let v = json(&dir);
    assert_eq!(v["diagnostics"].as_array().map(Vec::len), Some(0), "{v}");
}

/// T-0204: a result whose `in` names one home, from a body that also returns what another
/// parameter owns, has its `in` rewritten to name both, however the one was written.
#[test]
fn an_in_clause_already_written_gains_the_home_it_lacks() {
    for (tag, written) in [("bare", "in a@home"), ("paren", "in (a@home)")] {
        let dir = project(
            &format!("homes_{tag}"),
            &format!(
                "fn pick(a: String, b: String, first: bool) -> String {written} {{\n    if first {{\n        return a\n    }}\n    return b\n}}\n\n\
                 on start() {{\n    println!(\"{{}}\", pick(String(\"x\"), String(\"y\"), true))\n}}\n"
            ),
        );
        let v = json(&dir);
        assert_eq!(v["errors"], 1, "{tag}: {v}");
        assert_eq!(v["diagnostics"][0]["code"], "DZ0421", "{tag}: {v}");
        let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
        let text = source(&dir);
        assert!(text.contains("-> String in (a@home, b@home) {"), "{tag}: {text}");
        assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{tag}: {text}");
    }
}

/// T-0073: a constructor that leaves out `: Base()` where the base has one taking nothing
/// gets it written; a method redeclaring a base's `virtual` one is offered `override`, and
/// an `override` of nothing is offered its removal, neither applied by `dz fix`.
#[test]
fn base_initialiser_written_and_override_offered() {
    let dir = project(
        "base_init",
        "struct Base {\n    pub n: i32 = 0\n\n    pub Base() {\n        n = 1\n    }\n\n    \
         pub virtual fn speak(&self) -> i32 {\n        return n\n    }\n}\n\n\
         struct Derived : Base {\n    pub m: i32 = 0\n\n    pub Derived(m0: i32) {\n        m = m0\n    }\n\n    \
         pub fn speak(&self) -> i32 {\n        return m\n    }\n\n    \
         pub override fn shout(&self) -> i32 {\n        return 3\n    }\n}\n\n\
         on start() {\n    let d = Derived(4)\n    println!(\"{} {}\", d.speak(), d.shout())\n}\n",
    );
    let v = json(&dir);
    let fix_of = |code: &str| {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .find(|d| d["code"] == code)
            .unwrap_or_else(|| panic!("no {code}: {v}"))["fix"]
            .clone()
    };
    assert_eq!(fix_of("DZ0543")["certain"], true, "{v}");
    let (over, drop) = (fix_of("DZ0542"), fix_of("DZ0544"));
    assert_eq!((&over["certain"], &over["edits"][0]["text"]), (&false.into(), &"override ".into()));
    assert_eq!((&drop["certain"], &drop["edits"][0]["text"]), (&false.into(), &"".into()));

    // The two guesses stay errors, so `dz fix` reports them and fails.
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    assert!(text.contains("pub Derived(m0: i32) : Base() {"), "{text}");
    assert!(text.contains("pub fn speak") && text.contains("pub override fn shout"), "{text}");
}

/// T-0073: a binding that would copy what is not plain data is offered `&` before its name,
/// as a guess, since `.clone()` is the help's other answer.
#[test]
fn a_copying_binding_is_offered_a_reference() {
    let dir = project(
        "copy_binding",
        "on start() {\n    let xs = List<String>()\n    for s in xs {\n        println!(\"{}\", s)\n    }\n}\n",
    );
    let v = json(&dir);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0403", "{v}");
    assert_eq!(d["fix"]["certain"], false, "{v}");
    let edit = &d["fix"]["edits"][0];
    assert_eq!(
        (edit["text"].as_str(), edit["line"].as_u64(), edit["column"].as_u64()),
        (Some("&"), Some(3), Some(9))
    );
}

/// T-0226: `while true` becomes `loop`, a label kept, and the program then checks clean.
#[test]
fn while_true_becomes_loop_with_its_label() {
    let dir = project(
        "while_true",
        "fn spin() -> i32 {\n    let mut i = 0\n    outer: while true {\n        i += 1\n        if i > 3 {\n            return i\n        }\n    }\n    return 0\n}\n\non start() {\n    while true {\n        break\n    }\n    println!(\"{}\", spin())\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(
        text.contains("    outer: loop {\n") && text.contains("    loop {\n        break"),
        "{text}"
    );
    assert!(!text.contains("while"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// T-0239: a clause through another module's type names it by the ties that type declares,
/// `Box`'s `@value` and `List`'s `[*]`, never by their private `m_ptr` and `m_data`; the
/// tie the fix offers then compiles.
#[test]
fn a_clause_through_a_box_names_its_tie_not_its_private_field() {
    let dir = project(
        "boxed_tie",
        "pub struct Bag {\n    pub items: List<i32> = List<i32>()\n}\n\npub struct Holder {\n    \
         m_bags: List<Box<Bag>> = List<Box<Bag>>()\n\n    \
         pub fn empty_all(&mut self) {\n        for &mut b in m_bags {\n            \
         if let &mut bag = b {\n                bag.items.clear()\n            }\n        }\n    }\n}\n\n\
         on start() {\n    let mut h = Holder{}\n    h.empty_all()\n}\n",
    );
    let v = json(&dir);
    let d = v["diagnostics"]
        .as_array()
        .and_then(|ds| ds.iter().find(|d| d["code"] == "DZ0415"))
        .unwrap_or_else(|| panic!("a DZ0415: {v}"))
        .clone();
    let said = format!("{} {}", d["message"], d["help"]);
    assert!(!said.contains("m_ptr") && !said.contains("m_data"), "{said}");
    assert!(said.contains("m_bags[*]@value.items@items"), "{said}");
    let mut edits: Vec<(usize, usize, String)> = d["fix"]["edits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| {
            let at = |k: &str| e[k].as_u64().unwrap() as usize;
            (at("start"), at("end"), e["text"].as_str().unwrap().to_owned())
        })
        .collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    for (start, end, new) in edits {
        text.replace_range(start..end, &new);
    }
    std::fs::write(dir.join("src/main.dz"), &text).unwrap();
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A clause is the most a function may kill (spec §6.7, D-0135), so the fix for a kill it
/// leaves out adds that kill and keeps what the author wrote, however much wider: `w.a` stays,
/// though the body kills only `w.a@items` through it.
#[test]
fn fix_for_a_missing_kill_keeps_a_wider_clause() {
    let dir = project(
        "wider",
        "pub struct W {\n    pub a: List<String> = List<String>()\n    pub b: List<i32> = List<i32>()\n}\n\n\
         fn f(w: &mut W) kills w.a {\n    w.a.push(String(\"x\"))\n    w.b.push(2)\n}\n\n\
         on start() {\n    let mut w = W{}\n    f(&mut w)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(source(&dir).contains("fn f(w: &mut W) kills w.a, w.b@items {"), "{}", source(&dir));
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// A clause not yet written goes where `std` and the examples write it: `kills` before a
/// `sends` or `lends` already there, and `sends` before a `lends` (T-0330, row 6).
#[test]
fn a_new_clause_goes_before_the_clauses_written_after_it() {
    let dir = project(
        "clause_order",
        "pub struct W {\n    pub lines: List<String> = List<String>()\n    \
         pub n: List<i32> = List<i32>()\n    pub m: List<i32> = List<i32>()\n}\n\n\
         fn more(xs: &mut List<i32>) kills xs@items {\n    xs.push(1)\n}\n\n\
         fn add(w: &mut W, line: String) sends line to w {\n    w.lines.push(line)\n}\n\n\
         fn grow(w: &mut W) lends w {\n    parallel {\n        more(&mut w.n)\n        \
         more(&mut w.m)\n    }\n}\n\n\
         fn keep(w: &mut W, line: String) kills w.lines@items, w.n@items, w.m@items lends w {\n    \
         parallel {\n        more(&mut w.n)\n        more(&mut w.m)\n    }\n    \
         w.lines.push(line)\n}\n\n\
         on start() {\n    let mut w = W{}\n    add(&mut w, String(\"a\"))\n    grow(&mut w)\n    \
         keep(&mut w, String(\"b\"))\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(
        text.contains("fn add(w: &mut W, line: String) kills w.lines@items sends line to w {"),
        "{text}"
    );
    assert!(text.contains("fn grow(w: &mut W) kills w.n@items, w.m@items lends w {"), "{text}");
    assert!(
        text.contains(
            "fn keep(w: &mut W, line: String) kills w.lines@items, w.n@items, w.m@items \
             sends line to w lends w {"
        ),
        "{text}"
    );
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// The `lends` of what only a closure writes, through a `&mut` that it captured, is written too, and one that
/// says too much is cut to what the body lends (spec §22.12, T-1437).
#[test]
fn the_lends_of_what_a_closure_writes_is_written() {
    let dir = project(
        "closure_lends",
        "fn idle() {}\n\nfn grow(n: &mut i32) {\n    n += 1\n}\n\n\
         fn two(a: &mut i32, b: &mut i32) {\n    let f = fn() { grow(&mut a) }\n    \
         let g = fn() { grow(&mut b) }\n    parallel {\n        f()\n        g()\n    }\n}\n\n\
         fn one(a: &mut i32, b: &mut i32) lends a, b {\n    let f = fn() { grow(&mut a) }\n    \
         parallel {\n        f()\n        idle()\n    }\n    grow(&mut b)\n}\n\n\
         on start() {\n    let mut n = 0\n    let mut m = 0\n    two(&mut n, &mut m)\n    \
         one(&mut n, &mut m)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    assert!(out.status.success(), "{}{text}", String::from_utf8_lossy(&out.stdout));
    assert!(text.contains("fn two(a: &mut i32, b: &mut i32) lends a, b {"), "{text}");
    assert!(text.contains("fn one(a: &mut i32, b: &mut i32) lends a {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// A bare call of a method of `self`'s type: fields are in scope bare, methods are not
/// (spec §7.3), and the fix writes `self.` (T-0305, row 4).
#[test]
fn fix_calls_a_bare_method_on_self() {
    let dir = project(
        "bare_method",
        "struct Counter {\n    m_n: i32 = 0\n\n    pub fn bump(&mut self) {\n        m_n += 1\n    }\n\n    pub fn twice(&mut self) {\n        bump()\n    }\n}\n\non start() {\n    let mut c = Counter{}\n    c.twice()\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert!(source(&dir).contains("        self.bump()\n"), "{}", source(&dir));
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// `assert!` and `error!` are functions written as macros: the fix removes the `!` (spec
/// §12.5, T-0305, row 6).
#[test]
fn fix_removes_the_bang_from_a_builtin() {
    let dir = project(
        "builtin_bang",
        "fn f() !-> i32 {\n    assert!(1 == 1)\n    return error!(\"bad\")\n}\n\non start() {\n    let _ = f() or 0\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(
        text.contains("    assert(1 == 1)\n") && text.contains("return error(\"bad\")"),
        "{text}"
    );
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// `println!("{x}")` is one error for the string, whose fix writes `{}` for each name and
/// passes the names in order among the other arguments (spec §12.9, T-0629). A name that is
/// not a path of fields, `{x + 1}`, has no fix.
#[test]
fn fix_passes_the_names_a_format_string_wrote() {
    let dir = project(
        "format_names",
        "struct P {\n    pub hp: i32\n}\n\non start() {\n    let x = 3\n    let p = P{ hp: 4 }\n    println!(\"{x}\")\n    println!(\"a {x} b\", x)\n    println!(\"{x:5} {} {p.hp}\", 7)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for line in [
        "    println!(\"{}\", x)\n",
        "    println!(\"a {} b\", x)\n",
        "    println!(\"{:5} {} {}\", x, 7, p.hp)\n",
    ] {
        assert!(text.contains(line), "{line:?} in\n{text}");
    }
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// Take a diagnostic's offered fix, as an editor would: its edits written into the file.
fn take(dir: &Path, fix: &serde_json::Value) {
    // Last first, so each edit's offsets still hold.
    let mut edits: Vec<(usize, usize, String)> = fix["edits"]
        .as_array()
        .unwrap_or_else(|| panic!("a fix with edits: {fix}"))
        .iter()
        .map(|e| {
            let at = |k: &str| e[k].as_u64().unwrap() as usize;
            (at("start"), at("end"), e["text"].as_str().unwrap().to_owned())
        })
        .collect();
    edits.sort_by_key(|e| std::cmp::Reverse(e.0));
    let mut text = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    for (start, end, new) in edits {
        text.replace_range(start..end, &new);
    }
    std::fs::write(dir.join("src/main.dz"), text).unwrap();
}

/// A result with no `in` is tied to its whole input, so a kill of anything in the world
/// ends the hero (spec §6.7). Where the function returns a view of less and saying so would
/// mend the use, the help names the clause and the editor offers it (T-0308, row 2); where
/// it would not, the hero's own list growing, nothing is offered. The boss is kept across a push
/// into its pack, which goes through it, wherever it is (D-0155, T-1229). A result with no
/// `in` is an error now, and `dz fix` writes the narrowest clauses (T-0463).
#[test]
fn an_unsaid_in_is_offered_where_it_mends_the_use() {
    let dir = project(
        "unsaid_in",
        "struct Actor {\n    pub hp: i32\n    pub pack: List<i32>\n}\n\n\
         struct Log {\n    pub lines: List<String>\n\n    \
         pub fn add(&mut self, s: String) kills self.lines@items sends s to self {\n        \
         lines.push(s)\n    }\n}\n\n\
         struct World {\n    pub actors: List<Actor>\n    pub boss: Actor\n    pub log: Log\n\n    \
         pub fn hero_mut(&mut self) -> &mut Actor {\n        return &mut actors[0]\n    }\n\n    \
         pub fn boss_mut(&mut self) -> &mut Actor {\n        return &mut boss\n    }\n}\n\n\
         fn hit(world: &mut World) kills world.log.lines@items {\n    \
         let hero = world.hero_mut()\n    world.log.add(String(\"ouch\"))\n    hero.hp -= 1\n}\n\n\
         fn recruit(world: &mut World) kills world.actors@items {\n    \
         let hero = world.hero_mut()\n    \
         world.actors.push(Actor{ hp: 1, pack: List<i32>() })\n    hero.hp -= 1\n}\n\n\
         fn arm(world: &mut World) kills world {\n    \
         let boss = world.boss_mut()\n    boss.pack.push(1)\n    boss.hp -= 1\n}\n\n\
         on start() {\n    \
         let mut w = World{ actors: List<Actor>(), boss: Actor{ hp: 9, pack: List<i32>() }, \
         log: Log{ lines: List<String>() } }\n    \
         w.actors.push(Actor{ hp: 3, pack: List<i32>() })\n    \
         hit(&mut w)\n    recruit(&mut w)\n    arm(&mut w)\n}\n",
    );
    let uses = |v: &serde_json::Value| -> Vec<(u64, serde_json::Value)> {
        let all = v["diagnostics"].as_array().unwrap();
        let after = all.iter().filter(|d| d["code"] == "DZ0413");
        after.map(|d| (d["line"].as_u64().unwrap(), d.clone())).collect()
    };
    let before = source(&dir);
    let line = |text: &str| before.lines().position(|l| l.contains(text)).unwrap() as u64 + 1;
    let v = json(&dir);
    let found = uses(&v);
    let lines: Vec<u64> = found.iter().map(|(l, _)| *l).collect();
    // The use after the log grew, and the one after the hero's own list did. The boss's too, as
    // long as no `in` says that it is apart from its pack.
    let hit = line("world.log.add") + 1;
    let recruited = line("world.actors.push(Actor{ hp: 1") + 1;
    assert_eq!(lines, [hit, recruited, line("boss.pack.push(1)") + 1]);
    let (_, mended) = &found[0];
    assert!(
        mended["help"][0].as_str().unwrap().contains("write `in self.actors@items`"),
        "{mended}"
    );
    assert_eq!(mended["fix"]["title"], "write `in self.actors@items` on `hero_mut`");
    assert_eq!(mended["fix"]["certain"], false);
    // The list the hero is in moved: no clause would keep it.
    let (_, moved) = &found[1];
    assert!(moved["fix"].is_null(), "{moved}");
    assert!(!moved["help"][0].as_str().unwrap().contains("says no `in`"), "{moved}");

    // A result that says no `in` is refused since D-0155 (`DZ0439`), and `dz fix` writes the
    // narrowest each body returns: for the hero the clause the help named, which keeps it
    // across the log's growth.
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    assert!(
        text.contains("pub fn hero_mut(&mut self) -> &mut Actor in self.actors@items {"),
        "{text}"
    );
    assert!(text.contains("pub fn boss_mut(&mut self) -> &mut Actor in self.boss {"), "{text}");
    let lines: Vec<u64> = uses(&json(&dir)).iter().map(|(l, _)| *l).collect();
    assert_eq!(
        lines,
        [line("world.actors.push(Actor{ hp: 1") + 1],
        "the hero and the boss live on"
    );
}

/// A `kills` that the second reference check alone asks for is written too: one clause for all that
/// the body ends, by the parameter where the caller cannot see the field (T-1434).
#[test]
fn a_kills_of_an_owned_pointer_is_written() {
    let dir = project(
        "kills_of_owned",
        "struct Shelf {\n    pub a: own ^mut i32 = null\n    pub b: own ^mut i32 = null\n    \
         m_c: own ^mut i32 = null\n\n    \
         pub fn swap_out(&mut self, p: ^mut i32) {\n        \
         a = unsafe { p }\n        b = null\n    }\n\n    \
         pub fn close(&mut self) {\n        m_c = null\n    }\n}\n\n\
         impl Drop for Shelf {\n    fn drop(&mut self) {}\n}\n\n\
         on start() {\n    let mut s = Shelf{}\n    s.swap_out(null)\n    s.close()\n}\n",
    );
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    assert!(text.contains("swap_out(&mut self, p: ^mut i32) kills self.a, self.b {"), "{text}");
    assert!(text.contains("close(&mut self) kills self {"), "{text}");
    let after = json(&dir);
    let is_error = |d: &&serde_json::Value| d["severity"] == "error";
    assert_eq!(after["diagnostics"].as_array().unwrap().iter().filter(is_error).count(), 0);
}

/// The `in` written for a result with two views, `(&Club, &i32)`, covers both, where one is in the
/// array and the other in a part of one of its elements (T-1384).
#[test]
fn an_in_for_two_views_covers_both() {
    let dir = project(
        "in_two_views",
        "struct Club {\n    pub squad: List<i32>\n}\n\n\
         struct League {\n    pub clubs: List<Club>\n}\n\n\
         fn scorers(l: &League) -> List<(&Club, &i32)> {\n    \
         let mut all = List<(&Club, &i32)>()\n    \
         for &c in l.clubs {\n        for &p in c.squad {\n            \
         all.push((c, p))\n        }\n    }\n    return all\n}\n\n\
         on start() {\n    println!(\"{}\", scorers(&League{}).len())\n}\n",
    );
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    assert!(text.contains("in (l.clubs@items, l.clubs[*].squad@items)"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// The value where a reference to it is wanted: `tick(self)` in a `&mut self` method, where
/// `self` is the value and not the reference its receiver is written as (T-0308, row 4).
/// The help says what to write and the editor offers it; a temporary has no place to name.
#[test]
fn a_value_where_a_reference_is_wanted_is_offered_one() {
    let dir = project(
        "reference_wanted",
        "struct World {\n    pub turns: i32\n\n    \
         pub fn turn(&mut self) {\n        tick(self)\n    }\n}\n\n\
         fn tick(world: &mut World) {\n    world.turns += 1\n}\n\n\
         fn show(world: &World) -> i32 {\n    return world.turns\n}\n\n\
         on start() {\n    let mut w = World{ turns: 0 }\n    w.turn()\n    \
         println!(\"{}\", show(w))\n    tick(World{ turns: 0 })\n}\n",
    );
    let v = json(&dir);
    let found = v["diagnostics"].as_array().unwrap();
    assert!(found.iter().all(|d| d["code"] == "DZ0501") && found.len() == 3, "{v}");
    let offered: Vec<Option<&str>> = found.iter().map(|d| d["fix"]["title"].as_str()).collect();
    assert_eq!(offered, [Some("write `&mut self`"), Some("write `&w`"), None]);
    assert!(found[0]["help"][0].as_str().unwrap().contains("`&mut self`"), "{v}");
    assert_eq!(found[0]["fix"]["certain"], false);

    // One offer at a time: each edit's offsets are into the file as it was checked.
    for _ in 0..2 {
        let v = json(&dir);
        take(&dir, &v["diagnostics"][0]["fix"]);
    }
    let text = source(&dir);
    assert!(text.contains("        tick(&mut self)\n") && text.contains("show(&w)"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(1), "{text}");
}

/// A method written in an `impl` block is declared in the block's file, and every report
/// that points at its declaration says so (spec §7.3, D-0139): here a private one called
/// from a free function, whose "declared here" once named the struct's file at the method's
/// offset in the other.
#[test]
fn a_method_in_a_block_is_declared_in_the_blocks_file() {
    let dir = project(
        "block_file",
        "on start() {\n    let w = World{}\n    println!(\"{}\", peek(&w))\n}\n\nfn peek(w: &World) -> i32 {\n    return w.secret()\n}\n",
    );
    std::fs::write(dir.join("src/world.dz"), "pub struct World {\n    m_n: i32 = 7\n}\n").unwrap();
    std::fs::write(
        dir.join("src/rules.dz"),
        "impl World {\n    fn secret(&self) -> i32 {\n        return m_n\n    }\n}\n",
    )
    .unwrap();
    let v = json(&dir);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0506", "{v}");
    let declared = d["labels"]
        .as_array()
        .and_then(|ls| ls.iter().find(|l| l["message"] == "declared here"))
        .unwrap_or_else(|| panic!("a declared-here label: {d}"));
    assert!(declared["file"].as_str().unwrap().ends_with("rules.dz"), "{declared}");
    assert_eq!(declared["line"], 2, "{declared}");
}

/// A result that points says `in` (spec §6.7, D-0155, T-0463), and `dz fix` writes the
/// narrowest the body's returns give: the field, the list's storage for an element, both of
/// two places, and the parameter from four. A trait method has no returns to read: `self@*`.
/// The trait's is the checker's, the bodies' the ownership check's, which runs only once the
/// checker is clean, so this takes two of `dz fix`'s rounds.
#[test]
fn a_result_with_no_in_is_given_the_narrowest_its_body_returns() {
    let dir = project(
        "result_in",
        "struct Actor {\n    pub hp: i32 = 0\n    pub pack: List<i32> = List<i32>()\n}\n\n\
         struct World {\n    pub hero: Actor = Actor{}\n    pub villain: Actor = Actor{}\n    \
         pub a: Actor = Actor{}\n    pub b: Actor = Actor{}\n}\n\n\
         trait Named {\n    fn name(&self) -> &str\n}\n\n\
         fn hero_of(w: &mut World) -> &mut Actor {\n    return &mut w.hero\n}\n\n\
         fn first_item(w: &World) -> &i32 {\n    return &w.hero.pack[0]\n}\n\n\
         fn either(w: &mut World, left: bool) -> &mut Actor {\n    \
         if left { return &mut w.hero }\n    return &mut w.villain\n}\n\n\
         fn any(w: &mut World, i: i32) -> &mut Actor {\n    \
         if i == 0 { return &mut w.hero }\n    if i == 1 { return &mut w.villain }\n    \
         if i == 2 { return &mut w.a }\n    return &mut w.b\n}\n\n\
         on start() {\n    let mut w = World{}\n    w.hero.pack.push(1)\n    \
         hero_of(&mut w).hp = 2\n    println!(\"{}\", first_item(&w))\n    \
         either(&mut w, true).hp = 3\n    any(&mut w, 2).hp = 4\n}\n",
    );
    let codes: Vec<String> = json(&dir)["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(codes, ["DZ0439"], "the checker's, for the trait method");
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for written in [
        "fn name(&self) -> &str in self@*\n",
        "fn hero_of(w: &mut World) -> &mut Actor in w.hero {",
        "fn first_item(w: &World) -> &i32 in w.hero.pack@items {",
        "fn either(w: &mut World, left: bool) -> &mut Actor in (w.hero, w.villain) {",
        "fn any(w: &mut World, i: i32) -> &mut Actor in w {",
    ] {
        assert!(text.contains(written), "{written}\n{text}");
    }
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// A function type says `in` too (spec §6.7, D-0155, T-0465), and `dz fix` writes `@*`, which
/// is what none meant: a parameter's, a field's and a binding's type, each of whose functions
/// returns from somewhere narrower, and the program checks as it did. An unnamed parameter
/// has no name to write, so it is left for its author.
#[test]
fn a_function_type_with_no_in_is_given_anywhere_in_its_input() {
    let dir = project(
        "fn_type_in",
        "struct Pair {\n    pub a: i32 = 0\n    pub items: List<i32> = List<i32>()\n}\n\n\
         struct Holder {\n    pub pick: fn(p: &Pair) -> &i32\n}\n\n\
         fn first(p: &Pair) -> &i32 in p.a {\n    return &p.a\n}\n\n\
         fn item(p: &Pair) -> &i32 in p.items@items {\n    return &p.items[0]\n}\n\n\
         fn show(f: fn(p: &Pair) -> &i32, p: &Pair) {\n    println!(\"{}\", f(p))\n}\n\n\
         fn unnamed(f: fn(&Pair) -> &i32) {}\n\n\
         on start() {\n    let mut p = Pair{}\n    p.items.push(1)\n    \
         let g: fn(q: &Pair) -> &i32 = item\n    show(first, &p)\n    \
         println!(\"{}\", g(&p))\n}\n",
    );
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let text = source(&dir);
    for written in [
        "pub pick: fn(p: &Pair) -> &i32 in p@*\n",
        "fn show(f: fn(p: &Pair) -> &i32 in p@*, p: &Pair) {",
        "let g: fn(q: &Pair) -> &i32 in q@* = item\n",
        "fn unnamed(f: fn(&Pair) -> &i32) {}",
    ] {
        assert!(text.contains(written), "{written}\n{text}");
    }
    let codes: Vec<String> = json(&dir)["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap_or_default().to_owned())
        .collect();
    assert_eq!(codes, ["DZ0439"], "only the unnamed parameter's");
}

/// A constructor that keeps an argument with no `into` is refused (`DZ0414`, spec §6.7,
/// D-0155, T-0464), and `dz fix` writes the `into @t`: the tie the struct declares over the
/// field, or, where it declares none, one over every field the argument is kept in, after
/// the last, since an argument fills one tie. An argument only read gains nothing.
#[test]
fn a_view_struct_keeping_an_argument_is_given_into() {
    let dir = project(
        "into",
        "struct Options {\n    pub start: usize = 0\n}\n\n\
         view struct Parser {\n    m_text: &str\n    m_bytes: &[]u8\n    m_at: usize = 0\n\n    \
         pub Parser(text: &str, opts: &Options) {\n        m_text = text\n        \
         m_bytes = text as &[]u8\n        m_at = opts.start\n    }\n\n    \
         pub fn left(&self) -> usize {\n        return m_bytes.len - m_at + m_text.byte_len\n    }\n}\n\n\
         view struct Cursor {\n    m_text: &str\n    tie @all = m_text\n\n    \
         pub Cursor(text: &str) {\n        m_text = text\n    }\n\n    \
         pub fn len(&self) -> usize {\n        return m_text.byte_len\n    }\n}\n\n\
         on start() {\n    let opts = Options{}\n    let p = Parser(\"abc\", &opts)\n    \
         let c = Cursor(\"de\")\n    println!(\"{} {}\", p.left(), c.len())\n}\n",
    );
    let found = json(&dir);
    let codes: Vec<&str> = found["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .map(|d| d["code"].as_str().unwrap_or_default())
        .collect();
    assert_eq!(codes, ["DZ0414", "DZ0414", "DZ0414"], "{found}");
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for written in [
        "    m_bytes: &[]u8\n    tie @text = m_text, m_bytes\n    m_at: usize = 0\n",
        "pub Parser(text: &str into @text, opts: &Options) {",
        "pub Cursor(text: &str into @all) {",
    ] {
        assert!(text.contains(written), "{written}\n{text}");
    }
    assert_eq!(text.matches("tie @").count(), 2, "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// `into @t` names the narrowest tie over the fields an argument is kept in, not the first
/// declared: with `@both` over two fields before `@a` and `@b`, each argument fills its own,
/// or what the struct views through `@both` would be tied to both arguments.
#[test]
fn into_names_the_narrowest_tie_that_covers_the_field() {
    let dir = project(
        "into_narrowest",
        "view struct Pair {\n    m_a: &List<i32>\n    m_b: &List<i32>\n    \
         tie @both = m_a, m_b\n    tie @a = m_a\n    tie @b = m_b\n\n    \
         pub Pair(a: &List<i32>, b: &List<i32>) {\n        m_a = a\n        m_b = b\n    }\n\n    \
         pub fn total(&self) -> usize {\n        return m_a.len() + m_b.len()\n    }\n}\n\n\
         on start() {\n    let xs = List<i32>()\n    let ys = List<i32>()\n    \
         println!(\"{}\", Pair(&xs, &ys).total())\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("pub Pair(a: &List<i32> into @a, b: &List<i32> into @b) {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A function returning what a method returns, where the method says no `in` yet either,
/// is given the narrow clause in the same `dz fix`: read off the method as it stands, its
/// result is anywhere in the world, `in w@*`, which would stay once written. So its clause
/// waits a pass for the method's, and is then `in w.player`.
#[test]
fn a_result_through_a_method_waits_for_the_methods_in() {
    let dir = project(
        "in_through_method",
        "struct Player {\n    pub hp: i32 = 10\n}\n\n\
         struct World {\n    pub player: Player = Player{}\n    pub score: i32 = 0\n\n    \
         pub fn player_ref(&self) -> &Player {\n        return &self.player\n    }\n}\n\n\
         fn player_of(w: &World) -> &Player {\n    return w.player_ref()\n}\n\n\
         on start() {\n    let w = World{}\n    println!(\"{}\", player_of(&w).hp)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    for written in [
        "pub fn player_ref(&self) -> &Player in self.player {",
        "fn player_of(w: &World) -> &Player in w.player {",
    ] {
        assert!(text.contains(written), "{written}\n{text}");
    }
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A world of six lists, for the clause tests below: `tally` grows four of them, `turn`
/// calls it and grows a fifth, and nothing but a caller ever touches `map`.
const WORLD: &str =
    "pub struct World {\n    pub names: List<String>\n    pub scores: List<i32>\n    \
     pub log: List<i32>\n    pub seen: List<i32>\n    pub marks: List<i32>\n    \
     pub map: List<i32>\n}\n\n";

/// The clause a function is written is the parameter, `kills self`, once it would list four
/// paths under it, whether or not they are everything the parameter owns (spec §6.7,
/// D-0142): here `map` is never killed. Three paths are written as they are. A function
/// stored as a value keeps its exact clause, since the function type may allow no more
/// (`DZ0568`), whether or not that type is written, and a clause that already lists four paths is added to as it stands.
#[test]
fn a_clause_of_four_paths_is_written_as_its_parameter() {
    let dir = project(
        "four_paths",
        &format!(
            "{WORLD}impl World {{\n    \
             pub fn four(&mut self) {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n    }}\n\n    \
             pub fn three(&mut self) {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n    }}\n\n    \
             pub fn stored(&mut self) {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n    }}\n\n    \
             pub fn untyped(&mut self) {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n    }}\n\n    \
             pub fn listed(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n        names.push(String(\"x\"))\n    }}\n}}\n\n\
             on start() {{\n    let mut w = World{{}}\n    w.four()\n    w.three()\n    w.listed()\n    \
             let f: fn(w: &mut World) kills w = World::stored\n    f(&mut w)\n    \
             let g = World::untyped\n    g(&mut w)\n}}\n"
        ),
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("pub fn four(&mut self) kills self {"), "{text}");
    assert!(
        text.contains(
            "pub fn three(&mut self) kills self.scores@items, self.log@items, self.seen@items {"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "pub fn stored(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items {"
        ),
        "{text}"
    );
    // A value with no type written is a value as much (D-0142's guard), and a call through it
    // follows the clause written (T-0329).
    assert!(
        text.contains(
            "pub fn untyped(&mut self) kills self.scores@items, self.log@items, \
             self.seen@items, self.marks@items {"
        ),
        "{text}"
    );
    assert!(
        text.contains(
            "pub fn listed(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items, self.names@items {"
        ),
        "{text}"
    );
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0));
}

/// Callers for the next two tests: one keeps a reference into `map` across `turn`, and one
/// walks `map` and calls it on every pass.
const PLAY_WALK: &str = "fn play(world: &mut World) kills world {\n    \
     let cell = &world.map[0]\n    world.turn()\n    println!(\"{}\", cell)\n}\n\n\
     fn walk(world: &mut World) kills world {\n    \
     for m in world.map {\n        world.turn()\n        println!(\"{}\", m)\n    }\n}\n\n";

/// A clause is the most a function may kill, so a reference can die at a call whose body
/// leaves its memory alone (spec §6.7). Where narrower clauses would keep it, the help says
/// which and the editor offers them, on the function and on what it calls that says more
/// than it kills too, since `turn`'s body kills what `tally`'s clause says (D-0142). A loop
/// that goes on over such memory is offered the same; a reference into what the body does
/// kill, `count`'s into `scores`, is not. The clauses here are their author's, so `dz fix` leaves them.
#[test]
fn a_clause_wider_than_its_body_is_offered_narrower_where_a_use_needs_it() {
    let dir = project(
        "wider_clause",
        &format!(
            "{WORLD}impl World {{\n    \
             fn tally(&mut self) kills self {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n    }}\n\n    \
             pub fn turn(&mut self) kills self {{\n        self.tally()\n        \
             names.push(String(\"x\"))\n    }}\n}}\n\n{PLAY_WALK}\
             fn count(world: &mut World) kills world {{\n    \
             let score = &world.scores[0]\n    world.turn()\n    println!(\"{{}}\", score)\n}}\n\n\
             on start() {{\n    let mut w = World{{}}\n    w.map.push(7)\n    w.scores.push(1)\n    \
             play(&mut w)\n    walk(&mut w)\n    count(&mut w)\n}}\n"
        ),
    );
    let before = source(&dir);
    let line = |text: &str| before.lines().position(|l| l.contains(text)).unwrap() as u64 + 1;
    let v = json(&dir);
    let found: Vec<&serde_json::Value> =
        v["diagnostics"].as_array().unwrap().iter().filter(|d| d["code"] == "DZ0413").collect();
    let lines: Vec<u64> = found.iter().map(|d| d["line"].as_u64().unwrap()).collect();
    assert_eq!(
        lines,
        [
            line("println!(\"{}\", cell)"),
            line("for m in world.map"),
            line("println!(\"{}\", score)")
        ],
        "{v}"
    );
    for d in &found[..2] {
        let help = d["help"][0].as_str().unwrap();
        assert!(
            help.contains("`turn` says `kills self`")
                && help.contains(
                    "write `kills self.scores@items, self.log@items, self.seen@items, \
                     self.marks@items, self.names@items` on `turn`"
                )
                && help.contains("the function it calls"),
            "{d}"
        );
        assert_eq!(
            d["fix"]["title"],
            "write what their bodies kill on `turn` and the function it calls"
        );
        assert_eq!(d["fix"]["certain"], false);
        assert_eq!(d["fix"]["edits"].as_array().map(Vec::len), Some(2), "{d}");
    }
    // `turn` does grow `scores`: no clause keeps a reference into it.
    assert!(found[2]["fix"].is_null(), "{}", found[2]);
    assert!(!found[2]["help"][0].as_str().unwrap().contains("says `kills self`"), "{}", found[2]);

    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert_eq!(source(&dir), before, "a clause its author wrote is never narrowed unasked");

    take(&dir, &found[0]["fix"]);
    let text = source(&dir);
    assert!(
        text.contains(
            "fn tally(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items {"
        ) && text.contains(
            "pub fn turn(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items, self.names@items {"
        ),
        "{text}"
    );
    let v = json(&dir);
    let left: Vec<u64> = v["diagnostics"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|d| d["code"] == "DZ0413")
        .map(|d| d["line"].as_u64().unwrap())
        .collect();
    assert_eq!(left, [line("println!(\"{}\", score)")], "the clauses mend both uses: {v}");
}

/// The offer changes only the clauses the use needs (T-0330, row 3): `tally` says it kills
/// `log`, which its body never touches, but not `map`, so it is left as written and `turn`
/// is offered what it kills taking `tally` at its word.
#[test]
fn a_narrower_clause_is_offered_only_where_the_use_needs_it() {
    let dir = project(
        "fewest_edits",
        &format!(
            "{WORLD}impl World {{\n    \
             fn tally(&mut self) kills self.scores@items, self.log@items {{\n        \
             scores.push(1)\n    }}\n\n    \
             pub fn turn(&mut self) kills self {{\n        self.tally()\n        \
             names.push(String(\"x\"))\n    }}\n}}\n\n\
             fn play(world: &mut World) kills world {{\n    let cell = &world.map[0]\n    \
             world.turn()\n    println!(\"{{}}\", cell)\n}}\n\n\
             on start() {{\n    let mut w = World{{}}\n    w.map.push(7)\n    play(&mut w)\n}}\n"
        ),
    );
    let v = json(&dir);
    let uses: Vec<&serde_json::Value> =
        v["diagnostics"].as_array().unwrap().iter().filter(|d| d["code"] == "DZ0413").collect();
    assert_eq!(uses.len(), 1, "{v}");
    let help = uses[0]["help"][0].as_str().unwrap();
    assert!(
        help.contains(
            "write `kills self.scores@items, self.log@items, self.names@items` on `turn`"
        ) && !help.contains("the function it calls"),
        "{help}"
    );
    assert_eq!(uses[0]["fix"]["edits"].as_array().map(Vec::len), Some(1), "{}", uses[0]);
    take(&dir, &uses[0]["fix"]);
    let text = source(&dir);
    assert!(
        text.contains("fn tally(&mut self) kills self.scores@items, self.log@items {"),
        "{text}"
    );
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A function that calls itself, straight or through another, is offered what its body
/// kills too, found by walking the cycle until it kills no more (T-0330, row 1): `turn`
/// kills only `scores` however deep it goes, and `ping` and `pong` between them `log` and
/// `seen`, so a reference into `map` kept across either is mended by the narrower clauses.
#[test]
fn a_function_that_calls_itself_is_offered_what_its_body_kills() {
    let dir = project(
        "recursive_clause",
        &format!(
            "{WORLD}impl World {{\n    \
             pub fn turn(&mut self, n: i32) kills self {{\n        if n > 0 {{\n            \
             self.turn(n - 1)\n        }}\n        scores.push(1)\n    }}\n\n    \
             pub fn ping(&mut self, n: i32) kills self {{\n        log.push(1)\n        \
             if n > 0 {{\n            self.pong(n - 1)\n        }}\n    }}\n\n    \
             fn pong(&mut self, n: i32) kills self {{\n        seen.push(1)\n        \
             if n > 0 {{\n            self.ping(n - 1)\n        }}\n    }}\n}}\n\n\
             fn play(world: &mut World) kills world {{\n    let cell = &world.map[0]\n    \
             world.turn(3)\n    println!(\"{{}}\", cell)\n}}\n\n\
             fn bounce(world: &mut World) kills world {{\n    let cell = &world.map[0]\n    \
             world.ping(3)\n    println!(\"{{}}\", cell)\n}}\n\n\
             on start() {{\n    let mut w = World{{}}\n    w.map.push(7)\n    play(&mut w)\n    \
             bounce(&mut w)\n}}\n"
        ),
    );
    let found = |v: &serde_json::Value| -> Vec<serde_json::Value> {
        v["diagnostics"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|d| d["code"] == "DZ0413")
            .cloned()
            .collect()
    };
    let v = json(&dir);
    let uses = found(&v);
    assert_eq!(uses.len(), 2, "{v}");
    assert!(
        uses[0]["help"][0].as_str().unwrap().contains("write `kills self.scores@items` on `turn`"),
        "{}",
        uses[0]
    );
    take(&dir, &uses[0]["fix"]);
    take(&dir, &found(&json(&dir))[0]["fix"]);
    let text = source(&dir);
    assert!(text.contains("pub fn turn(&mut self, n: i32) kills self.scores@items {"), "{text}");
    assert!(
        text.contains("pub fn ping(&mut self, n: i32) kills self.log@items, self.seen@items {")
            && text.contains("fn pong(&mut self, n: i32) kills self.seen@items, self.log@items {"),
        "{text}"
    );
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A constructor and a trait implementation's method each have one body a call runs, so
/// they are offered what it kills as a function is (T-0330, row 2); the implementation's
/// is told from the inherent method of the same name, which kills `map` and is left alone.
#[test]
fn a_constructor_and_an_implementations_method_are_offered_what_their_bodies_kill() {
    let dir = project(
        "ctor_impl_clause",
        &format!(
            "{WORLD}pub struct Turn {{\n    pub n: usize\n\n    \
             pub Turn(world: &mut World) kills world {{\n        world.scores.push(1)\n        \
             n = world.scores.len()\n    }}\n}}\n\n\
             pub trait Step {{\n    fn step(&mut self) kills self\n}}\n\n\
             impl Step for World {{\n    fn step(&mut self) kills self {{\n        \
             log.push(1)\n    }}\n}}\n\n\
             impl World {{\n    pub fn step(&mut self, by: i32) kills self {{\n        \
             map.push(by)\n    }}\n}}\n\n\
             fn build(world: &mut World) -> usize kills world {{\n    let cell = &world.map[0]\n    \
             let t = Turn(world)\n    println!(\"{{}}\", cell)\n    return t.n\n}}\n\n\
             fn stepped<S: Step>(s: &mut S) kills s {{\n    s.step()\n}}\n\n\
             fn walk(world: &mut World) kills world {{\n    let cell = &world.map[0]\n    \
             Step::step(world)\n    println!(\"{{}}\", cell)\n}}\n\n\
             on start() {{\n    let mut w = World{{}}\n    w.map.push(7)\n    build(&mut w)\n    \
             walk(&mut w)\n    w.step(2)\n    stepped(&mut w)\n}}\n"
        ),
    );
    let v = json(&dir);
    let uses: Vec<&serde_json::Value> =
        v["diagnostics"].as_array().unwrap().iter().filter(|d| d["code"] == "DZ0413").collect();
    assert_eq!(uses.len(), 2, "{v}");
    let helps: Vec<&str> = uses.iter().map(|d| d["help"][0].as_str().unwrap()).collect();
    assert!(helps[0].contains("write `kills world.scores@items` on `Turn`"), "{}", helps[0]);
    assert!(helps[1].contains("write `kills self.log@items` on `step`"), "{}", helps[1]);
    take(&dir, &uses[0]["fix"]);
    let v = json(&dir);
    let left: Vec<&serde_json::Value> =
        v["diagnostics"].as_array().unwrap().iter().filter(|d| d["code"] == "DZ0413").collect();
    take(&dir, &left[0]["fix"]);
    let text = source(&dir);
    assert!(text.contains("pub Turn(world: &mut World) kills world.scores@items {"), "{text}");
    assert!(text.contains("fn step(&mut self) kills self.log@items {"), "{text}");
    assert!(text.contains("pub fn step(&mut self, by: i32) kills self {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// `dz fix` writes `kills self` for four paths, and takes that back where it would refuse
/// code it can see: a caller that keeps a reference across the call, into memory the body
/// leaves alone, gets the narrower clauses in the same run (D-0142). Only clauses `dz fix`
/// wrote itself in that run are narrowed this way.
#[test]
fn dz_fix_narrows_the_clauses_it_wrote_where_a_caller_needs_them_narrower() {
    let dir = project(
        "own_clauses",
        &format!(
            "{WORLD}impl World {{\n    \
             fn tally(&mut self) {{\n        scores.push(1)\n        log.push(1)\n        \
             seen.push(1)\n        marks.push(1)\n    }}\n\n    \
             pub fn turn(&mut self) {{\n        self.tally()\n        \
             names.push(String(\"x\"))\n    }}\n}}\n\n{}\
             on start() {{\n    let mut w = World{{}}\n    w.map.push(7)\n    play(&mut w)\n    \
             walk(&mut w)\n}}\n",
            PLAY_WALK.replace(" kills world", "")
        ),
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "{said}\n{}", source(&dir));
    let text = source(&dir);
    assert!(
        text.contains(
            "fn tally(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items {"
        ) && text.contains(
            "pub fn turn(&mut self) kills self.scores@items, self.log@items, self.seen@items, \
             self.marks@items, self.names@items {"
        ),
        "{text}"
    );
    // The callers themselves keep nothing across a call to them: the parameter, whole.
    assert!(text.contains("fn play(world: &mut World) kills world {"), "{text}");
    assert!(text.contains("fn walk(world: &mut World) kills world {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{said}");
}

/// DZ0593 says what the mark was often written for: passing the function where a
/// `#[main_thread] fn` is wanted, which any function may be (T-0411, spec §22.5).
#[test]
fn an_unneeded_main_thread_says_any_function_fits_the_type() {
    let dir = project(
        "main_thread_value",
        "#[main_thread]\nfn loader(name: i32) -> i32 {\n    return name\n}\n\n\
         #[main_thread]\nfn load(get: #[main_thread] fn(i32) -> i32) -> i32 {\n    return get(1)\n}\n\n\
         on start() {\n    println!(\"{}\", load(loader))\n}\n",
    );
    let v = json(&dir);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0593", "{v}");
    let notes = d["notes"].to_string();
    assert!(notes.contains("any function fits a `#[main_thread] fn` type"), "{v}");
    // And without the mark the program is what was wanted.
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{}", source(&dir));
}

/// DZ0517 on a `&str` field leads with `const &str`, which a field may hold, and offers it;
/// a guess, since a value that is not static text would then be refused (T-0412).
#[test]
fn a_text_field_is_offered_const_str() {
    let dir = project(
        "const_str_field",
        "struct Item {\n    pub name: &str = \"\"\n}\n\non start() {\n    let i = Item{ name: \"sword\" }\n    println!(\"{}\", i.name)\n}\n",
    );
    let v = json(&dir);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0517", "{v}");
    assert!(d["help"][0].as_str().unwrap().contains("`const &str`, which a field may hold"), "{v}");
    assert_eq!(d["fix"]["certain"], false, "{v}");
    take(&dir, &d["fix"]);
    assert!(source(&dir).contains("    pub name: const &str = \"\"\n"), "{}", source(&dir));
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{}", source(&dir));
}

/// DZ0514 comparing an integer with a C enum's variant, and DZ0501 giving one where an
/// integer is wanted, name the untyped constant the enumerator also is, and `dz fix` writes
/// it (T-0413, spec §15.2).
#[test]
fn a_c_enumerator_compared_with_an_integer_is_its_constant() {
    let dir = std::env::temp_dir().join("dz_fix_c_enum");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("vendor")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"fixme\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nev = { cpp = \"ev\" }\nstd = { open = true }\n\n\
         [cpp.libs.ev]\nimport = [\"ev.h\"]\ninclude_dirs = [\"vendor\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("vendor/ev.h"),
        "typedef enum { EV_QUIT = 256, EV_KEY = 768 } EventType;\n\
         typedef struct { unsigned int type; } Event;\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        "fn quits(e: &ev::Event) -> bool {\n    return e.type == ev::EventType::EV_QUIT\n}\n\n\
         on start() {\n    println!(\"{}\", quits(&ev::Event{ type: ev::EventType::EV_KEY }))\n}\n",
    )
    .unwrap();
    let v = json(&dir);
    let d = &v["diagnostics"][0];
    assert_eq!(d["code"], "DZ0514", "{v}");
    assert!(d["help"][0].as_str().unwrap().contains("`ev::EV_QUIT`"), "{v}");
    assert_eq!(d["fix"]["certain"], true, "{v}");
    // And where an integer is given one, a field or an argument: DZ0501.
    let d = &v["diagnostics"][1];
    assert_eq!(d["code"], "DZ0501", "{v}");
    assert!(d["help"][0].as_str().unwrap().contains("`ev::EV_KEY`"), "{v}");
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("return e.type == ev::EV_QUIT\n"), "{text}");
    assert!(text.contains("ev::Event{ type: ev::EV_KEY }"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{}", source(&dir));
}

/// The habits from Rust and C++ whose Dazzle spelling is a respelling are mended by `dz fix`:
/// `auto`, `?`, `->`, `^` as xor and `None` (T-0059). Each diagnostic names the habit.
#[test]
fn habits_from_rust_and_cpp_are_respelled() {
    let dir = project(
        "habits",
        "struct P {\n    pub x: u64 = 0\n}\n\n\
         fn read() !-> u64 {\n    return 1\n}\n\n\
         fn mixed(p: &P) !-> u64 {\n    auto n = read()?\n    return p->x ^ n\n}\n\n\
         fn nothing() -> u64? {\n    return None\n}\n\n\
         on start() {\n    let p = P{}\n    println!(\"{}\", mixed(&p) or 0)\n    println!(\"{}\", nothing() == none)\n}\n",
    );
    let v = json(&dir);
    let said = v["diagnostics"].to_string();
    for habit in [
        "C++'s; Dazzle declares a variable with `let`",
        "`?` is Rust's",
        "`->` is C++'s",
        "xor is `^^`",
    ] {
        assert!(said.contains(habit), "{habit}: {v}");
    }
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("    let n = read() or return\n    return p.x ^^ n\n"), "{text}");
    assert!(text.contains("    return none\n"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

#[test]
fn a_rust_closure_is_respelled_as_dazzle_s() {
    // T-0425: one diagnostic per closure and nothing after it, since the closure is read as
    // the `fn(…) { … }` it means; the fix writes that, the body made a block where it was an
    // expression, and the program then checks clean.
    let dir = project(
        "rust_closures",
        "fn twice(f: view fn(i32) -> i32, x: i32) -> i32 {\n    return f(f(x))\n}\n\n\
         on start() {\n    let step = 3\n    println!(\"{}\", twice(|x| x + step, 1))\n    \
         let mut xs: List<i32>\n    xs.push(2)\n    xs.sort_by(|a, b| { return a < b })\n    \
         let apart = |p: i32| -> i32 { return p * 2 }\n    println!(\"{}\", apart(xs[0]))\n}\n",
    );
    let v = json(&dir);
    let all = v["diagnostics"].as_array().unwrap();
    assert_eq!(all.len(), 3, "{v}");
    assert!(all.iter().all(|d| d["code"] == "DZ0201"), "{v}");
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("twice(fn(x) { return x + step }, 1)"), "{text}");
    assert!(text.contains("xs.sort_by(fn(a, b) { return a < b })"), "{text}");
    assert!(text.contains("let apart = fn(p: i32) -> i32 { return p * 2 }"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A function that indexes its own array is held to its clause like any other, so `dz fix`
/// writes the kill it leaves out: until T-0567 (issue 44) the indexing excused the body from
/// the comparison, and `dz fix` wrote nothing while `add` freed what callers still viewed.
#[test]
fn fix_writes_the_kill_of_a_body_that_indexes_its_array() {
    let dir = project(
        "indexes_its_array",
        "struct Stack {\n    m_data: own ^mut i32 = null\n    m_len: usize = 0\n    \
         tie @items = m_data\n\n    \
         fn grow(&mut self) kills self@items {\n        unsafe {\n            m_data = null\n        }\n    }\n\n    \
         pub fn add(&mut self, v: i32) {\n        self.grow()\n        unsafe {\n            \
         m_data[m_len] = v\n        }\n        m_len += 1\n    }\n}\n\n\
         impl Drop for Stack {\n    fn drop(&mut self) {\n        unsafe {\n            m_data = null\n        }\n    }\n}\n\n\
         on start() {\n    let mut s = Stack{}\n    s.add(1)\n}\n",
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
    let text = source(&dir);
    assert!(text.contains("pub fn add(&mut self, v: i32) kills self@items {"), "{text}");
    assert_eq!(json(&dir)["diagnostics"].as_array().map(Vec::len), Some(0), "{text}");
}

/// A library fetched with git is not the project's to change: its files are read-only, and a
/// build takes them for what their commit holds (T-0782).
#[test]
fn a_fetched_library_is_left_as_it_is() {
    if !Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success()) {
        eprintln!("skipping: git is not available");
        return;
    }
    let dir = project(
        "fetched",
        "on start() {\n    while true {\n        greet::hello()\n        break\n    }\n}\n",
    );
    let lib = dir.join("greet");
    std::fs::create_dir_all(lib.join("src")).unwrap();
    std::fs::write(
        lib.join("dazzle.toml"),
        "[module]\nname = \"greet\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    let text = "pub fn hello() {\n    while true {\n        break\n    }\n}\n";
    std::fs::write(lib.join("src/lib.dz"), text).unwrap();
    let git = |args: &[&str]| {
        let out = Command::new("git")
            .arg("-C")
            .arg(&lib)
            .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
            .args(["-c", "core.autocrlf=false"])
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["add", "-A"]);
    git(&["commit", "-q", "-m", "release"]);
    let commit = git(&["rev-parse", "HEAD"]);
    let url = lib.to_string_lossy().replace('\\', "/");
    let manifest = dir.join("dazzle.toml");
    let mut toml = std::fs::read_to_string(&manifest).unwrap();
    toml.push_str(&format!("greet = {{ git = \"{url}\", rev = \"{commit}\" }}\n"));
    std::fs::write(&manifest, toml).unwrap();

    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(source(&dir).contains("loop {"), "{}", source(&dir));
    let fetched = dz_project::fetch::checkout_dir(&dir, &url, &commit).join("src/lib.dz");
    let now = std::fs::read_to_string(fetched).unwrap().replace("\r\n", "\n");
    assert_eq!(now, text);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A fix whose result is only the next error is not offered (T-0870): a `kills` the trait's
/// method does not allow (DZ0573), and an empty arm in a `switch` whose value is used.
#[test]
fn a_fix_that_only_trades_one_error_for_another_is_not_offered() {
    let after = |name: &str, text: &str| {
        let dir = project(name, text);
        let _ = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
        let fixed = source(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        fixed
    };
    let fixed = after(
        "traded_kills",
        "trait Reset {\n    fn reset(&mut self)\n    fn wipe(&mut self) kills self\n}\n\n\
         struct Bag {\n    pub items: List<i32>\n}\n\n\
         impl Reset for Bag {\n    fn reset(&mut self) { self.items.clear() }\n    \
         fn wipe(&mut self) { self.items.clear() }\n}\n\n\
         on start() {\n    let mut b = Bag{ items: List<i32>() }\n    b.reset()\n    b.wipe()\n}\n",
    );
    assert!(fixed.contains("fn reset(&mut self) { "), "{fixed}");
    assert!(fixed.contains("fn wipe(&mut self) kills self.items@items { "), "{fixed}");

    let fixed = after(
        "traded_arms",
        "enum E { A, B }\n\n\
         on start() {\n    let e = E::B\n    let n = switch e { case A { 1 } }\n    \
         println!(\"{}\", n)\n    switch e { case A { println!(\"a\") } }\n}\n",
    );
    assert!(fixed.contains("let n = switch e { case A { 1 } }"), "{fixed}");
    assert!(fixed.contains("case B {}"), "{fixed}");
}

/// The one error `text` gives, as its code, message, and helps and notes.
fn said(name: &str, text: &str) -> String {
    let dir = project(name, text);
    let v = json(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(v["errors"], 1, "{v:#}");
    let errors = v["diagnostics"].as_array().unwrap().iter();
    let d = errors.clone().find(|d| d["severity"] == "error").unwrap();
    format!("{}: {} {} {}", d["code"], d["message"], d["help"], d["notes"])
}

/// `text` after `dz fix`, which leaves no error in it.
fn fixed(name: &str, text: &str) -> String {
    let dir = project(name, text);
    Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let (after, v) = (source(&dir), json(&dir));
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(v["errors"], 0, "{after}\n{v:#}");
    after
}

/// The clause a body over a slice needs names its elements (T-1342): `kills xs` of one names no
/// memory, and the fix wrote that, which was there already.
#[test]
fn a_slices_clause_is_widened_to_its_elements() {
    let after = fixed(
        "slice_clause",
        "fn put(xs: &mut []String, v: String) kills xs sends v to xs { xs[1] = v }\n\n\
         on start() {\n    let mut l = [String(\"a\"), String(\"b\")]\n    \
         put(&mut l, String(\"c\"))\n    println!(\"{}\", l[1])\n}\n",
    );
    assert!(after.contains("kills xs[*] sends v to xs"), "{after}");
}

/// A file keeps its line ends: a fix of several lines had put `\n` in one of `\r\n` (T-1167).
#[test]
fn a_fix_is_written_with_the_files_line_ends() {
    let text = "enum E { A, B }\n\non start() {\n    let e = E::B\n    switch e {\n        \
                case A { println!(\"a\") }\n    }\n}\n";
    for ends in ["\n", "\r\n"] {
        let dir = project("line_ends", &text.replace('\n', ends));
        let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let after = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
        assert!(after.contains(&format!("{ends}        case B {{}}{ends}")), "{after:?}");
        assert_eq!(after.replace("\r\n", "").contains('\n'), ends == "\n", "{after:?}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Nothing is said to be applied to a file that cannot be written, and what is left is said, not
/// only counted (T-1167).
#[test]
fn what_dz_fix_leaves_is_said() {
    let text = "on start() {\n    let count = 1\n}\n";
    let dir = project("read_only", text);
    let file = dir.join("src/main.dz");
    let read_only = |on: bool| {
        let mut p = std::fs::metadata(&file).unwrap().permissions();
        p.set_readonly(on);
        std::fs::set_permissions(&file, p).unwrap();
    };
    read_only(true);
    // Whoever may write any file, as a container's `root`, may write this one.
    if std::fs::OpenOptions::new().write(true).open(&file).is_err() {
        let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
        let (told, said) =
            (String::from_utf8(out.stdout).unwrap(), String::from_utf8(out.stderr).unwrap());
        assert!(!out.status.success());
        assert!(told.contains("applied 0 fixes; 1 diagnostic not fixed"), "{told}");
        assert!(!told.contains("again"), "{told}");
        assert_eq!(said.matches("cannot write").count(), 1, "{said}");
        assert!(said.contains("DZ0406"), "{said}");
    }
    read_only(false);
    let _ = std::fs::remove_dir_all(&dir);

    let dir = project("left", "on start() {\n    println!(\"{}\", cuont)\n}\n");
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    let said = String::from_utf8(out.stderr).unwrap();
    assert!(!out.status.success() && said.contains("cuont"), "{said}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// No clause may name what a view taken by value ends (`DZ0564`), so none is written, and a clause
/// that is needed beside it is written without it (T-1167).
#[test]
fn a_kill_no_clause_can_name_is_offered_none() {
    let types = "view struct Write {\n    pub(module) items: &mut List<i32>\n}\n\n";
    let main = "\non start() {\n    let mut xs = List<i32>()\n    let mut ys = List<i32>()\n    \
                grow(Write{ items: &mut xs }, &mut ys)\n}\n";
    for (name, body, clause) in [
        ("view_kill", "    w.items.push(2)\n    println!(\"{}\", ys.len())\n", None),
        ("view_kill_and", "    w.items.push(2)\n    ys.push(2)\n", Some("kills ys@items {")),
    ] {
        let grow = format!("fn grow(w: Write, ys: &mut List<i32>) {{\n{body}}}\n");
        let dir = project(name, &format!("{types}{grow}{main}"));
        Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
        let (after, v) = (source(&dir), json(&dir));
        let codes: Vec<_> =
            v["diagnostics"].as_array().unwrap().iter().map(|d| &d["code"]).collect();
        assert_eq!(codes, ["DZ0415"], "{v:#}");
        assert!(!after.contains("kills w"), "{after}");
        assert_eq!(after.contains("kills"), clause.is_some_and(|c| after.contains(c)), "{after}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `drop(xs)`, Rust's, is told how a value is ended here, and not `Drop`, the trait whose name is
/// near (T-1099).
#[test]
fn dropping_a_value_by_name_is_told_how_one_ends() {
    let s = said("drop", "on start() {\n    let xs = List<i32>()\n    drop(xs)\n}\n");
    assert!(s.contains("DZ0301") && s.contains("`let _ = x` ends a value"), "{s}");
    assert!(!s.contains("did you mean"), "{s}");
}

/// A type's query called as a function (spec §5.5, T-1100): told that it is a value, with the
/// brackets taken away as its fix. A function of the type's own by that name is called.
#[test]
fn a_type_query_called_is_told_it_is_a_value() {
    let program = |body: &str| {
        format!(
            "struct P {{\n    pub x: i32\n}}\n\nstruct Own {{\n    pub x: i32\n\n    pub fn size() -> usize {{\n        \
             return 3\n    }}\n}}\n\nfn of<T>() -> usize {{\n    return T::align\n}}\n\non start() {{\n    \
             println!(\"{{}} {{}} {{}}\", {body}, Own::size(), of<P>())\n}}\n"
        )
    };
    for (i, (wrote, meant)) in
        [("P::size()", "P::size"), ("i32::size()", "i32::size"), ("P::name()", "P::name")]
            .into_iter()
            .enumerate()
    {
        let s = said(&format!("query_{i}"), &program(wrote));
        assert!(s.contains("DZ0503") && s.contains(&format!("write `{meant}`")), "{s}");
        assert!(s.contains("sizeof(") == wrote.contains("size"), "{s}");
        assert_eq!(fixed(&format!("query_fixed_{i}"), &program(wrote)), program(meant));
    }
}

/// A struct literal in a condition is told of its parentheses, which `dz fix` writes (spec §20,
/// T-1101).
#[test]
fn a_struct_literal_in_a_condition_is_given_parentheses() {
    let program = |v: &str| {
        format!(
            "struct V {{\n    pub x: i32\n\n    pub fn big(&self) -> bool {{\n        return x > 1\n    }}\n}}\n\non \
             start() {{\n    if {v}.big() {{\n        println!(\"big\")\n    }}\n}}\n"
        )
    };
    let s = said("literal_in_if", &program("V{ x: 2 }"));
    assert!(s.contains("needs parentheses"), "{s}");
    assert_eq!(fixed("literal_in_if_fixed", &program("V{ x: 2 }")), program("(V{ x: 2 })"));
}

/// `#[inline, main_thread]` is told that each has brackets of its own, which `dz fix` writes
/// (spec §12.8, T-1103).
#[test]
fn attributes_in_one_bracket_are_given_their_own() {
    let program = |a: &str| {
        format!(
            "static total: i32 = 0\n\nstruct S {{\n    pub x: i32\n\n    {a}\n    pub fn tick(&self) {{\n        total \
             += x\n    }}\n}}\n\non start() {{\n    let s = S{{ x: 1 }}\n    s.tick()\n}}\n"
        )
    };
    let s = said("attributes", &program("#[inline, main_thread]"));
    assert!(s.contains("a line of its own"), "{s}");
    assert_eq!(
        fixed("attributes_fixed", &program("#[inline, main_thread]")),
        program("#[inline]\n    #[main_thread]")
    );
}

/// A value with no name among a literal's named ones is given its field's, where it has the same
/// (spec §7.3, T-1201).
#[test]
fn a_value_with_its_fields_name_is_named() {
    let program = |v: &str| {
        format!(
            "struct Hero {{\n    pub hp: i32\n    pub name: String\n}}\n\non start() {{\n    let hp = 5\n    let h = \
             Hero{{ {v}, name: String(\"b\") }}\n    println!(\"{{}} {{}}\", h.hp, h.name)\n}}\n"
        )
    };
    let s = said("unnamed_value", &program("hp"));
    assert!(s.contains("DZ0558") && s.contains("write `hp: hp`"), "{s}");
    assert_eq!(fixed("unnamed_value_fixed", &program("hp")), program("hp: hp"));
    let s = said("unnamed_other", &program("7"));
    assert!(s.contains("DZ0558") && !s.contains("hp: hp"), "{s}");
}

/// `Bag.new()` is told that a function with no `self` is called through its type, with the `::`
/// as its fix (spec §3.3, T-1245). A method, which is called on a value, is not offered one.
#[test]
fn a_type_with_a_dot_is_given_its_colons() {
    let program = |call: &str| {
        format!(
            "struct Bag {{\n    pub n: i32\n\n    pub fn new() -> Self {{\n        return Bag{{ n: 1 }}\n    }}\n\n    \
             pub fn more(&self) -> i32 {{\n        return n\n    }}\n}}\n\non start() {{\n    let b = {call}\n    \
             println!(\"{{}}\", b.more())\n}}\n"
        )
    };
    let s = said("type_dot", &program("Bag.new()"));
    assert!(s.contains("DZ0503") && s.contains("`Bag::new(…)`"), "{s}");
    assert_eq!(fixed("type_dot_fixed", &program("Bag.new()")), program("Bag::new()"));
    let s = said("type_dot_method", &program("Bag.more()"));
    assert!(s.contains("DZ0503") && !s.contains("Bag::more"), "{s}");
}

/// A `&` written where a value is wanted goes, and `.clone()` takes its place: after the `&` it was a
/// reference again, and `dz fix` wrote it on every pass (T-1495).
#[test]
fn a_clone_is_written_in_place_of_a_reference() {
    let dir = project(
        "clone_of_ref",
        r#"struct Bag {
    pub items: List<i32>
}

fn total(xs: List<i32>) -> usize {
    return xs.len()
}

on start() {
    let xs = List<i32>()
    let bag = Bag{}
    let c = xs.len() == 0
    println!("{}", total(&xs))
    println!("{}", total(&(xs)))
    println!("{}", total(& bag.items))
    println!("{}", total(if c { &xs } else { &bag.items }))
    let r = &xs
    println!("{}", total(r))
    let q: (&List<i32>)? = r
    println!("{}", total(q or r))
    let mut ys = List<i32>()
    println!("{}", total(&mut ys))
    println!("{}", total((&xs)))
}
"#,
    );
    let out = Command::new(dz()).arg("fix").arg(&dir).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(
        source(&dir),
        r#"struct Bag {
    pub items: List<i32>
}

fn total(xs: List<i32>) -> usize {
    return xs.len()
}

on start() {
    let xs = List<i32>()
    let bag = Bag{}
    let c = xs.len() == 0
    println!("{}", total(xs.clone()))
    println!("{}", total((xs).clone()))
    println!("{}", total(bag.items.clone()))
    println!("{}", total(if c { xs.clone() } else { bag.items.clone() }))
    let r = &xs
    println!("{}", total(r.clone()))
    let q: (&List<i32>)? = r
    println!("{}", total((q or r).clone()))
    let mut ys = List<i32>()
    println!("{}", total(ys.clone()))
    println!("{}", total(xs.clone()))
}
"#
    );
    assert_eq!(json(&dir)["errors"], 0);
}

/// A program that starts at `fn main`, as one did until r538, is made one that starts at `on
/// start`, what it does left as it is (spec §3.1, D-0282).
#[test]
fn a_main_becomes_on_start() {
    let program = |head: &str| {
        format!("{head} {{\n    let n = half(4) or 0\n    println!(\"{{}}\", n)\n}}\n\nfn half(n: i32) !-> i32 {{\n    return n / 2\n}}\n")
    };
    for (i, (old, new)) in
        [("fn main()", "on start()"), ("fn main() !-> void", "on start() !-> void")]
            .into_iter()
            .enumerate()
    {
        let s = said(&format!("main_{i}"), &program(old));
        assert!(s.contains("DZ0939"), "{s}");
        assert_eq!(fixed(&format!("main_fixed_{i}"), &program(old)), program(new));
    }
}
