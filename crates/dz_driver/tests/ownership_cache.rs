//! The editor keeps each body's ownership findings between analyses (T-0023). Held here to
//! what checking every body afresh says, after each kind of edit the cache has to survive.

use std::path::{Path, PathBuf};

use dz_driver::{analyse_with, ownership_reuse, Analysis, Mode};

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
    let dir = std::env::temp_dir().join(format!("dz_ownership_cache_{}", std::process::id()));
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

/// Every ownership finding, as a reader sees it: code, where, and what it says.
fn said(a: &Analysis, d: &dz_diag::Diagnostic) -> String {
    let labels: Vec<String> = d
        .labels
        .iter()
        .map(|l| {
            format!("{}@{}..{}: {}", a.map.get(l.file).name(), l.span.start, l.span.end, l.message)
        })
        .collect();
    let edits: Vec<String> = d
        .fix
        .iter()
        .flat_map(|f| &f.edits)
        .map(|e| {
            format!("{}@{}..{} {:?}", a.map.get(e.file).name(), e.span.start, e.span.end, e.text)
        })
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

/// What the cached analysis said about ownership, and what checking afresh says.
fn both(a: &Analysis) -> (Vec<String>, Vec<String>) {
    let (hir, table, res) =
        (a.hir.as_ref().unwrap(), a.table.as_ref().unwrap(), a.resolution.as_ref().unwrap());
    let fresh = dz_flow::check_files(hir, table, res, &a.map, None);
    let mono: Vec<String> =
        a.mono.iter().flat_map(|m| m.diagnostics.iter()).map(|d| said(a, d)).collect();
    let kept: Vec<String> =
        a.flow_diags.iter().map(|d| said(a, d)).filter(|s| !mono.contains(s)).collect();
    (kept, fresh.iter().map(|d| said(a, d)).collect())
}

#[test]
fn kept_findings_are_what_checking_afresh_finds() {
    let dir = project();

    let a = analyse(&dir, PROGRAM);
    let (kept, fresh) = both(&a);
    assert_eq!(kept, fresh);
    assert_eq!(kept.iter().filter(|s| s.contains("DZ0401")).count(), 2, "{kept:#?}");

    // Nothing changed: every body is answered from the cache.
    let a = analyse(&dir, PROGRAM);
    let (reused, checked) = ownership_reuse();
    assert_eq!(checked, 0, "{reused} reused");
    assert!(reused > 0);
    assert_eq!(both(&a).0, fresh);

    // Lines added inside a body above `second`: only that body is checked again, and
    // `second`'s error moves down with its text.
    let edited =
        PROGRAM.replace("    return n + 1", "    let m = n * 2\n    let k = m + 3\n    return k");
    let a = analyse(&dir, &edited);
    let (reused, checked) = ownership_reuse();
    assert_eq!(checked, 1, "only `middle` changed; {reused} reused");
    let (kept, fresh) = both(&a);
    assert_eq!(kept, fresh);

    // A new mistake typed into `first` is found, and `second`'s is kept.
    let broken = edited.replacen("    return take(r)", "    let _again = r\n    return take(r)", 1);
    let a = analyse(&dir, &broken);
    assert!(a.diags.iter().all(|d| d.code != Some("DZ0302")), "the edit must type-check");
    let (kept, fresh) = both(&a);
    assert_eq!(kept, fresh);
    assert_eq!(kept.iter().filter(|s| s.contains("DZ0401")).count(), 3, "{kept:#?}");

    // A declaration is added: the interface changed, so every body is checked again.
    let resigned = broken
        .replace("fn main() {", "fn added(r: &Res) -> bool {\n    return true\n}\n\nfn main() {");
    let a = analyse(&dir, &resigned);
    let (reused, _) = ownership_reuse();
    assert_eq!(reused, 0);
    let (kept, fresh) = both(&a);
    assert_eq!(kept, fresh);

    // And back: still what a fresh check says.
    let a = analyse(&dir, PROGRAM);
    let (kept, fresh) = both(&a);
    assert_eq!(kept, fresh);
    let _ = std::fs::remove_dir_all(&dir);
}
