//! The editor keeps each function body's checked tree and its ownership findings between
//! analyses (T-0023). Held here to what an analysis with nothing kept says, after each kind
//! of edit the caches have to survive: every diagnostic, and every body of the program's
//! tree, spans included.

use std::path::{Path, PathBuf};

use dz_driver::{
    analyse_with, editor_instantiation_reuse, editor_reuse, forget_editor_caches, Analysis, Mode,
};

const PROGRAM: &str = "\
pub struct Res {
    m_p: own ^mut i32
}

impl Drop for Res {
    fn drop(&mut self) {}
}

fn take(r: Res) -> bool {
    return true
}

// Moved on one path, then used: DZ0401.
fn first(r: Res, flag: bool) -> bool {
    if flag {
        let _gone = r
    }
    return take(r)
}

fn middle(n: i32) -> i32 {
    return n + 1
}

// The same mistake, further down, so that an edit above it moves it.
fn second(r: Res, flag: bool) -> bool {
    if flag {
        let _gone = r
    }
    return take(r)
}

on start() {
    println!(\"{}\", middle(1))
}
";

fn project() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_editor_caches_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"kept\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src").join("main.dz"), PROGRAM).unwrap();
    dir
}

fn analyse(dir: &Path, text: &str) -> Analysis {
    let main = Path::new("src").join("main.dz");
    let overlay = |p: &Path| p.ends_with(&main).then(|| text.to_owned());
    analyse_with(dir, &overlay, Mode::Editor)
}

/// A diagnostic as a reader sees it: code, where, what it says, and its fix.
fn said(a: &Analysis, d: &dz_diag::Diagnostic) -> String {
    let at = |f: dz_span::FileId, s: dz_span::Span| {
        format!("{}@{}..{}", a.map.get(f).name(), s.start, s.end)
    };
    let labels: Vec<String> =
        d.labels.iter().map(|l| format!("{}: {}", at(l.file, l.span), l.message)).collect();
    let edits: Vec<String> = d
        .fix
        .iter()
        .flat_map(|f| &f.edits)
        .map(|e| format!("{} {:?}", at(e.file, e.span), e.text))
        .collect();
    format!(
        "{:?} {} [{}] [{}] {:?}",
        d.code,
        d.message,
        labels.join("; "),
        edits.join("; "),
        d.notes
    )
}

/// Everything the analysis says, and the program's own checked bodies.
fn snapshot(a: &Analysis) -> (Vec<String>, Vec<String>) {
    let diags = a.diags.iter().map(|d| said(a, d)).collect();
    let bodies = a
        .hir
        .iter()
        .flat_map(|h| h.bodies())
        .filter(|(_, b)| !a.map.get(b.file).name().starts_with("<std>"))
        .map(|(_, b)| format!("{b:?}"))
        .collect();
    (diags, bodies)
}

/// Analyse `text` with what the last analysis kept, then with nothing kept, and hold the
/// two to the same answer. Returns the first, and how many bodies it put back and checked,
/// for type checking and for ownership.
fn same_as_afresh(dir: &Path, text: &str) -> ((usize, usize), (usize, usize), Vec<String>) {
    let kept = analyse(dir, text);
    let counts = editor_reuse(dir);
    let (diags, bodies) = snapshot(&kept);
    forget_editor_caches();
    let fresh = analyse(dir, text);
    let (fresh_diags, fresh_bodies) = snapshot(&fresh);
    assert_eq!(diags, fresh_diags, "diagnostics differ from a fresh analysis");
    assert_eq!(bodies.len(), fresh_bodies.len());
    for (k, f) in bodies.iter().zip(&fresh_bodies) {
        assert_eq!(k, f, "a kept body differs from a fresh check");
    }
    // Leave what the kept analysis kept, so the next step starts from it.
    let _ = analyse(dir, text);
    (counts.0, counts.1, diags)
}

/// The editor's analysis of `dir` with `edited` standing for its file `file`, against one
/// with nothing kept; returns how many kept layers the first started from, in all, and how
/// many files' trees and walked layers it took from the analysis before (T-0023).
fn layered_same_as_afresh(dir: &Path, file: &Path, edited: &str) -> (usize, usize, usize) {
    let overlay = |p: &Path| p.ends_with(file).then(|| edited.to_owned());
    let before = dz_driver::prelude_reuses();
    let (parses, walks) = dz_driver::parse_and_walk_reuses();
    let kept = analyse_with(dir, &overlay, Mode::Editor);
    let reused = dz_driver::prelude_reuses() - before;
    let (parses_now, walks_now) = dz_driver::parse_and_walk_reuses();
    let reused = (reused, parses_now - parses, walks_now - walks);
    let (diags, bodies) = snapshot(&kept);
    forget_editor_caches();
    let fresh = analyse_with(dir, &overlay, Mode::Editor);
    let (fresh_diags, fresh_bodies) = snapshot(&fresh);
    assert_eq!(diags, fresh_diags, "diagnostics differ from a fresh analysis");
    assert_eq!(bodies.len(), fresh_bodies.len());
    for (k, f) in bodies.iter().zip(&fresh_bodies) {
        assert_eq!(k, f, "a body differs from a fresh check");
    }
    let _ = analyse_with(dir, &overlay, Mode::Editor);
    reused
}

/// A project's imported headers, and every module but its root, are layers the editor
/// keeps; what it says starting from them is what checking everything afresh says, after
/// an edit to the root and after an edit to a dependency (T-0023).
#[test]
fn kept_layers_are_what_checking_afresh_makes() {
    let run = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run");
    let rogue = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../examples/roguelike/game");
    let cases: [(PathBuf, PathBuf, &str); 3] = [
        // An edit to the root: every module below it is a kept layer.
        (
            run.join("roguelike_sim"),
            run.join("roguelike_sim/src/main.dz"),
            "    let actors = world.actors.values()",
        ),
        // An edit to a dependency: only the layers below it are kept.
        (
            run.join("roguelike_sim"),
            rogue.join("src/combat.dz"),
            "        let me = self.actors.get_mut(who) or return false",
        ),
        // A project importing a C++ header: the header is a layer of its own.
        (
            run.join("cppinterop"),
            run.join("cppinterop/src/main.dz"),
            "    let a = shp::shapes::Point{ x: 1, y: 2 }",
        ),
    ];
    for (dir, file, line) in cases {
        forget_editor_caches();
        let original = std::fs::read_to_string(&file).unwrap();
        assert!(original.contains(line), "{} has no `{line}`", file.display());
        let name = file.file_name().unwrap().to_owned();
        let at = Path::new(&name);
        // What was there first, then three edits on top of it.
        layered_same_as_afresh(&dir, at, &original);
        for i in 0..3 {
            let edited =
                original.replacen(line, &format!("{line}\n        let _typed{i} = {i}"), 1);
            let (layers, parses, walks) = layered_same_as_afresh(&dir, at, &edited);
            assert!(layers > 0, "{}: no kept layer was started from", file.display());
            assert!(walks > 0, "{}: no walked layer was started from", file.display());
            // `cppinterop` has one file, the one edited.
            if dir.ends_with("roguelike_sim") {
                assert!(parses > 0, "{}: no unchanged file's tree was kept", file.display());
            }
        }
    }
}

/// A member no type declares may be a trait's function (D-0123), and only the traits below
/// the asking module's layer are asked, in resolution and in the checker alike (T-0429): a
/// trait added to the root, a later layer, changes nothing a dependency is told. The kept
/// analysis says what analysing afresh says, with the trait and without, for the call and
/// for the value form, `Thing::conjure` with no call, which until T-0429 the checker
/// answered from every module's traits (T-0023).
#[test]
fn a_later_module_trait_does_not_change_a_dependency() {
    let dir = std::env::temp_dir().join(format!("dz_editor_walks_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let lib = dir.join("libs").join("conjured");
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(lib.join("src")).unwrap();
    let manifest = |name: &str, deps: &str| {
        format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std = {{ open = true }}\n{deps}"
        )
    };
    std::fs::write(
        dir.join("dazzle.toml"),
        manifest("root", "conjured = { path = \"libs/conjured\", open = true }\n"),
    )
    .unwrap();
    std::fs::write(lib.join("dazzle.toml"), manifest("conjured", "")).unwrap();
    std::fs::write(
        lib.join("src").join("lib.dz"),
        "pub struct Thing {\n    pub x: i32\n}\n\npub fn make() -> Thing {\n    return Thing::conjure()\n}\n\npub fn grab() {\n    let _f = Thing::conjure\n}\n",
    )
    .unwrap();
    let main = "on start() {\n    let t = make()\n    println!(\"{}\", t.x)\n}\n";
    std::fs::write(dir.join("src").join("main.dz"), main).unwrap();
    let at = Path::new("main.dz");

    let traited = format!("trait Conjure {{\n    fn conjure() -> Self\n}}\n\n{main}");
    for (first, then) in [(main, traited.as_str()), (traited.as_str(), main)] {
        forget_editor_caches();
        layered_same_as_afresh(&dir, at, first);
        let (_, _, walks) = layered_same_as_afresh(&dir, at, then);
        let (_, _, walks_back) = layered_same_as_afresh(&dir, at, first);
        // `std`'s layer, which nothing past it decides, is still started from.
        assert!(walks > 0 && walks_back > 0, "{walks} {walks_back}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A layer is not kept while it is being edited: copying one out costs about what checking
/// `std` does, and the next keystroke would change it again. Once editing moves on, it is
/// kept again (T-0023). Until this test, a layer dropped for being edited counted as
/// missing on the next keystroke, and was kept on every other one.
#[test]
fn a_layer_being_edited_is_not_kept() {
    let run = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../tests/run");
    let dir = run.join("roguelike_sim");
    let file = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/roguelike/game/src/combat.dz");
    let line = "        let me = self.actors.get_mut(who) or return false";
    let original = std::fs::read_to_string(&file).unwrap();
    assert!(original.contains(line), "{} has no `{line}`", file.display());
    let at = Path::new("combat.dz");
    let analyse = |text: &str| {
        let overlay = |p: &Path| p.ends_with(at).then(|| text.to_owned());
        analyse_with(&dir, &overlay, Mode::Editor)
    };
    forget_editor_caches();
    let first = analyse(&original);
    let deps = *first.ws.as_ref().unwrap().layer_ends().last().unwrap();
    assert!(dz_driver::kept_layer_ends().contains(&deps), "the first analysis keeps every layer");
    let mut edited = original.clone();
    for i in 0..4 {
        edited = original.replacen(line, &format!("{line}\n        let _typed{i} = {i}"), 1);
        let _ = analyse(&edited);
        assert!(
            !dz_driver::kept_layer_ends().contains(&deps),
            "edit {i} to a dependency kept the layer it is in"
        );
    }
    // Editing moves on: the dependency is as the last analysis left it.
    let _ = analyse(&edited);
    assert!(dz_driver::kept_layer_ends().contains(&deps), "a layer editing has left is kept");
}

#[test]
fn kept_bodies_are_what_checking_afresh_makes() {
    let dir = project();
    forget_editor_caches();

    let (checked, owned, diags) = same_as_afresh(&dir, PROGRAM);
    assert_eq!((checked.0, owned.0), (0, 0), "nothing was kept yet");
    assert_eq!(diags.iter().filter(|s| s.contains("DZ0401")).count(), 2, "{diags:#?}");

    // Nothing changed: every body is put back.
    let (checked, owned, _) = same_as_afresh(&dir, PROGRAM);
    assert_eq!(checked.1, 0, "{checked:?}");
    assert_eq!(owned.1, 0, "{owned:?}");
    assert!(checked.0 >= 5 && owned.0 >= 5, "{checked:?} {owned:?}");

    // Lines added inside a body above `second`: only that body is checked again, and
    // everything below it moves down with its text.
    let edited =
        PROGRAM.replace("    return n + 1", "    let m = n * 2\n    let k = m + 3\n    return k");
    let (checked, owned, _) = same_as_afresh(&dir, &edited);
    assert_eq!((checked.1, owned.1), (1, 1), "only `middle` changed: {checked:?} {owned:?}");

    // A new ownership mistake in `first`: found, and `second`'s kept.
    let broken = edited.replacen("    return take(r)", "    let _again = r\n    return take(r)", 1);
    let (checked, _, diags) = same_as_afresh(&dir, &broken);
    assert_eq!(checked.1, 1, "{checked:?}");
    assert_eq!(diags.iter().filter(|s| s.contains("DZ0401")).count(), 3, "{diags:#?}");

    // A type error typed into `middle`: reported, and the other bodies still put back.
    let mistyped = broken.replace("    let k = m + 3", "    let k: bool = m + 3");
    let (checked, _, diags) = same_as_afresh(&dir, &mistyped);
    assert_eq!(checked.1, 1, "{checked:?}");
    assert!(diags.iter().any(|s| s.starts_with("Some(\"DZ05")), "{diags:#?}");

    // An optional written in a body, which the checker looks at once every `impl` is known.
    let optional =
        broken.replace("    let k = m + 3", "    let k = m + 3\n    let _maybe: Res? = none");
    same_as_afresh(&dir, &optional);

    // A blank line, a comment and a doc comment between functions declare nothing: every
    // body is put back, the ones below them moved down.
    let spaced = optional.replace(
        "fn middle",
        "\n// a note between functions\n\n/// what `middle` is for\nfn middle",
    );
    let (checked, owned, _) = same_as_afresh(&dir, &spaced);
    assert_eq!((checked.1, owned.1), (0, 0), "{checked:?} {owned:?}");
    assert!(checked.0 > 0 && owned.0 > 0, "{checked:?} {owned:?}");

    // A signature's text changed is the interface changed: everything is checked.
    let resigned = spaced.replace("fn middle(n: i32)", "fn middle(n: i32, _unused: i32 = 0)");
    let (checked, owned, _) = same_as_afresh(&dir, &resigned);
    assert_eq!((checked.0, owned.0), (0, 0), "{checked:?} {owned:?}");

    // A declaration added: every body is checked again.
    let added = spaced
        .replace("on start() {", "fn added(r: &Res) -> bool {\n    return true\n}\n\non start() {");
    let (checked, _, _) = same_as_afresh(&dir, &added);
    assert_eq!(checked.0, 0, "{checked:?}");

    // And back where it started.
    same_as_afresh(&dir, PROGRAM);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program whose `main` asks for an instantiation that never ends (DZ0536), below a body
/// to edit, and a generic used from both.
const GENERIC: &str = "\
fn nest<T: Clone>(x: T, n: i32) -> i32 {
    if n == 0 {
        return 0
    }
    return nest([x], n - 1)
}

fn twice<T: Clone>(x: T) -> (T, T) {
    return (x.clone(), x)
}

struct Sized {
    pub n: i32

    pub Sized(n: i32) {
        self.n = n
    }
}

fn above(n: i32) -> i32 {
    let (a, b) = twice(n)
    return a + b
}

on start() {
    let (_x, _y) = twice(2.5)
    let mut s = Sized(3)
    let old = take(&mut s)
    println!(\"{} {} {}\", above(1), nest(1, 3), old.n)
}
";

/// Instantiation keeps the program's own walks, each under its body's text, and leaves a
/// module whose seeds ask what they asked last time as it was (T-0428). What it says is what
/// instantiating afresh says. `take` of a `Sized`, which has no default, is DZ0590 in
/// `std`'s body, reported at the call `main` wrote: the place `main`'s kept walk asked for
/// `take` at, which an edit above `main` moves.
#[test]
fn kept_instantiation_is_what_afresh_makes() {
    let dir = std::env::temp_dir().join(format!("dz_editor_instances_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"kept\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src").join("main.dz"), GENERIC).unwrap();
    forget_editor_caches();

    let (_, _, diags) = same_as_afresh(&dir, GENERIC);
    for code in ["DZ0536", "DZ0590"] {
        assert_eq!(diags.iter().filter(|s| s.contains(code)).count(), 1, "{diags:#?}");
    }

    // Lines added above `main`: its kept walk is asked again, moved, and DZ0590 is at the
    // call where a fresh analysis puts it.
    let edited =
        GENERIC.replace("    return a + b", "    let c = a * 2\n    let d = c + b\n    return d");
    let (_, _, diags) = same_as_afresh(&dir, &edited);
    assert_eq!(diags.iter().filter(|s| s.contains("DZ0590")).count(), 1, "{diags:#?}");
    let (replayed, _) = editor_instantiation_reuse(&dir);
    assert!(replayed > 0, "the program's walks were not asked again");

    // With neither mistake, nothing is said; a keystroke after it walks nothing at all.
    let quiet = edited
        .replace("nest(1, 3), old.n", "3, old.n")
        .replace("let old = take(&mut s)", "let old = replace(&mut s, Sized(4))");
    let (_, _, diags) = same_as_afresh(&dir, &quiet);
    assert!(!diags.iter().any(|s| s.contains("DZ0536") || s.contains("DZ0590")), "{diags:#?}");
    let spaced = quiet.replace("    let c = a * 2", "    let c = a  * 2");
    same_as_afresh(&dir, &spaced);
    let _ = analyse(&dir, &spaced);
    let (replayed, walked) = editor_instantiation_reuse(&dir);
    assert_eq!(walked, 0, "an unchanged analysis walked {walked} bodies ({replayed} asked again)");

    // The runaway typed back in, in an edited `main`: said again.
    same_as_afresh(&dir, &edited);
    let _ = std::fs::remove_dir_all(&dir);
}

/// With one function `#[no_heap]`, the editor places only the bodies it reaches, not the
/// whole program (T-0653): what that says is what a build, which places every body, says.
#[test]
fn no_heap_in_the_editor_is_what_a_build_says() {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut programs: Vec<PathBuf> = std::fs::read_dir(root.join("tests/errors"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .filter(|p| p.file_name().unwrap().to_string_lossy().starts_with("no_heap"))
        .collect();
    programs.sort();
    programs.push(root.join("tests/run/no_heap/src/main.dz"));
    let mut refused = 0;
    for program in &programs {
        let text = std::fs::read_to_string(program).unwrap();
        let dir = std::env::temp_dir().join(format!("dz_no_heap_editor_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(dir.join("dazzle.toml"), "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n").unwrap();
        std::fs::write(dir.join("src/main.dz"), &text).unwrap();
        let no_heap = |a: &Analysis| -> Vec<String> {
            let code = Some(dz_diag::codes::NO_HEAP_ALLOCATES);
            a.diags.iter().filter(|d| d.code == code).map(|d| said(a, d)).collect()
        };
        forget_editor_caches();
        let editor = no_heap(&analyse(&dir, &text));
        let build = no_heap(&dz_driver::analyse(&dir));
        assert_eq!(editor, build, "{}", program.display());
        refused += build.len();
        let _ = std::fs::remove_dir_all(&dir);
    }
    assert!(refused >= 4, "the corpus no longer refuses anything: {refused}");
}
