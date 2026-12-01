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
