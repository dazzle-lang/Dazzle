//! The editor keeps each function body's checked tree and its ownership findings between
//! analyses (T-0023). Held here to what an analysis with nothing kept says, after each kind
//! of edit the caches have to survive: every diagnostic, and every body of the program's
//! tree, spans included.

use std::path::{Path, PathBuf};

use dz_driver::{analyse_with, editor_reuse, forget_editor_caches, Analysis, Mode};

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

fn main() {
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

/// Name resolution starts from a layer walked before only when nothing past the layer could
/// change what its walk says: one rule reads past it (a member no type declares may be a
/// trait's function, and every module's traits are asked, D-0123), so a trait added to the
/// root withdraws a dependency's mistake, and removing it brings the mistake back. Either
/// way the kept analysis must say what analysing afresh says (T-0023). The checker then
/// reports the same call with the same code whichever phase leaves it, so this guards the
/// equality rather than pinning which walk was redone; the value form, `Thing::conjure`
/// without a call, differs today, because the checker asks every module too (T-0429).
#[test]
fn a_walk_a_later_module_decides_is_walked_again() {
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
        "pub struct Thing {\n    pub x: i32\n}\n\npub fn make() -> Thing {\n    return Thing::conjure()\n}\n",
    )
    .unwrap();
    let main = "fn main() {\n    let t = make()\n    println!(\"{}\", t.x)\n}\n";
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
        .replace("fn main() {", "fn added(r: &Res) -> bool {\n    return true\n}\n\nfn main() {");
    let (checked, _, _) = same_as_afresh(&dir, &added);
    assert_eq!(checked.0, 0, "{checked:?}");

    // And back where it started.
    same_as_afresh(&dir, PROGRAM);
    let _ = std::fs::remove_dir_all(&dir);
}
