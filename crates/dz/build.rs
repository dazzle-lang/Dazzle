//! Builds the documents `dz doc` and `dz examples` print into the binary (T-0249), so what
//! `dz` says always matches the `dz` that says it: the primer, the specification, the
//! decisions and the examples' sources. And the commit it is built from, for `dz --version`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

/// What of an example is text worth printing. Images, fonts and built output are not.
const SOURCE: &[&str] = &["dz", "toml", "md", "c", "h", "cpp", "hpp"];

/// Directories of an example that are not its own source: what it builds, and a C library
/// kept beside it (`examples/sdl3/vendor/glad`, generated code).
const SKIPPED: &[&str] = &["build", "target", "vendor"];

fn main() {
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap()).join("../..");
    let mut files = vec![root.join("docs/primer.md")];
    for folder in ["docs/spec", "docs/decisions", "examples"] {
        collect(&root.join(folder), &mut files);
    }
    let mut table = String::from("static FILES: &[(&str, &str)] = &[\n");
    for path in files {
        let name = path.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        let full = std::fs::canonicalize(&path).unwrap();
        // `include_str!` takes a plain path; Windows' verbatim prefix would not resolve.
        let full = full.to_string_lossy().trim_start_matches(r"\\?\").to_owned();
        writeln!(table, "    ({name:?}, include_str!({full:?})),").unwrap();
    }
    table.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded.rs");
    std::fs::write(out, table).unwrap();
    if let Some((commit, date)) = commit(&root) {
        println!("cargo:rustc-env=DZ_COMMIT={commit}");
        println!("cargo:rustc-env=DZ_COMMIT_DATE={date}");
    }
}

/// The first seven digits of the commit `root` is a checkout of, and its day. `None` without git, or for
/// sources that are not a checkout, whose folder may be inside another project's. Always seven,
/// where git's own short form is as long as the repository it is asked in needs, so two builds
/// of one commit say the same.
fn commit(root: &Path) -> Option<(String, String)> {
    let git = |args: &[&str]| {
        let out = std::process::Command::new("git").arg("-C").arg(root).args(args).output().ok()?;
        out.status.success().then(|| String::from_utf8_lossy(&out.stdout).trim().to_owned())
    };
    if !git(&["rev-parse", "--show-prefix"])?.is_empty() {
        return None;
    }
    // Written at each commit and each switch to another; a worktree has its own.
    for file in ["HEAD", "logs/HEAD"] {
        let path = root.join(git(&["rev-parse", "--git-path", file])?);
        if path.exists() {
            println!("cargo:rerun-if-changed={}", path.display());
        }
    }
    let hash = git(&["rev-parse", "HEAD"])?.get(..7)?.to_owned();
    Some((hash, git(&["show", "-s", "--format=%cs", "HEAD"])?))
}

/// Every source file under `folder`, in name order, and a rerun when any of them, or a
/// folder's listing, changes.
fn collect(folder: &Path, files: &mut Vec<PathBuf>) {
    println!("cargo:rerun-if-changed={}", folder.display());
    let mut entries: Vec<PathBuf> =
        std::fs::read_dir(folder).unwrap().map(|e| e.unwrap().path()).collect();
    entries.sort();
    for path in entries {
        let name = path.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if !SKIPPED.contains(&name.as_str()) {
                collect(&path, files);
            }
        } else if path.extension().is_some_and(|e| SOURCE.iter().any(|s| e == *s)) {
            println!("cargo:rerun-if-changed={}", path.display());
            files.push(path);
        }
    }
}
