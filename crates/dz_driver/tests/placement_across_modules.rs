//! A by-value parameter's placement is inferred across the program's own modules (T-0142):
//! each module's summary of which parameters stay in the call is worked out from its own
//! bodies and its dependencies' summaries, so a caller in one module places what it passes
//! to another by what that module's bodies do. Held here on the editor's path, which
//! analyses with unsaved buffers and keeps what it checked between analyses: an edit to the
//! callee's module that changes its summary changes the caller's placement, and an edit back
//! changes it back.

use std::path::{Path, PathBuf};

use dz_driver::{analyse, analyse_with, Analysis, Mode};
use dz_hir::BodyOwner;

/// `measure` only reads what it is given: it stays in the call.
const PARTS: &str = "\
pub fn measure(xs: List<i32>) -> usize {
    return xs.len()
}
";

/// The same signature, but what it is given is handed to a function value, which nothing
/// says anything about: it leaves the call.
const PARTS_KEEPING: &str = "\
fn count(xs: List<i32>) -> usize {
    return xs.len()
}

pub fn measure(xs: List<i32>) -> usize {
    let f = count
    return f(xs)
}
";

const MAIN: &str = "\
import parts::{ measure }

fn caller() -> usize {
    let a = List<i32>()
    return measure(a)
}

on start() {
    println!(\"{}\", caller())
}
";

fn project() -> PathBuf {
    let dir =
        std::env::temp_dir().join(format!("dz_placement_across_modules_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::create_dir_all(dir.join("parts/src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"across\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\nparts = { path = \"parts\" }\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("parts/dazzle.toml"),
        "[module]\nname = \"parts\"\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), MAIN).unwrap();
    std::fs::write(dir.join("parts/src/parts.dz"), PARTS).unwrap();
    dir
}

/// The editor's analysis, with `parts.dz` as the unsaved buffer `parts`.
fn edited(dir: &Path, parts: &str) -> Analysis {
    let file = Path::new("parts").join("src").join("parts.dz");
    let overlay = |p: &Path| p.ends_with(&file).then(|| parts.to_owned());
    let a = analyse_with(dir, &overlay, Mode::Editor);
    assert!(!a.diags.has_errors(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
    a
}

/// What `caller`'s one site is placed in, as the editor's hint shows it, without saying
/// whether its drop is skipped (T-0118), which is not what this is about.
fn caller_site(a: &Analysis) -> String {
    let res = a.resolution.as_ref().unwrap();
    let placements = a.placements().expect("the program checks, so it is placed");
    let (_, body) = placements
        .iter()
        .find(|(owner, _)| matches!(owner, BodyOwner::Fn(s) if res.symbol(*s).name == "caller"))
        .expect("`caller` has a site");
    let labels: Vec<String> = body.sites.iter().map(|s| s.decision.label()).collect();
    labels.join(", ")
}

#[test]
fn an_edit_to_a_callees_module_changes_where_its_caller_places_what_it_passes() {
    let dir = project();
    // A build's analysis and the editor's agree.
    let built = analyse(&dir);
    assert!(!built.diags.has_errors(), "{}", dz_diag::render_to_string(&built.map, &built.diags));
    assert_eq!(caller_site(&built), "region: `caller`");
    assert_eq!(caller_site(&edited(&dir, PARTS)), "region: `caller`");
    // `measure` now keeps what it is given, with its signature unchanged.
    assert_eq!(caller_site(&edited(&dir, PARTS_KEEPING)), "heap: passed to `measure`");
    // And back, with what the editor kept from the analyses before.
    assert_eq!(caller_site(&edited(&dir, PARTS)), "region: `caller`");
    let _ = std::fs::remove_dir_all(&dir);
}
