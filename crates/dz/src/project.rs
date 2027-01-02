//! A project analysed to be asked about, not built: what `dz api`, `dz query` and
//! `dz rename` read.
//!
//! The analysis is the editor's ([`dz_driver::Mode::Editor`]): past a syntax error the rest
//! is still resolved and typed, and nothing is fetched or built, so a question changes
//! nothing on disk.

use std::path::{Path, PathBuf};

use dz_driver::{Analysis, Mode};

pub struct Loaded {
    pub analysis: Analysis,
    /// The project's folder, made absolute; `None` for the empty one standing in for none.
    pub root: Option<PathBuf>,
    /// The stand-in's folder, removed with this.
    scratch: Option<PathBuf>,
}

const EMPTY: &str = "[module]\nname    = \"scratch\"\nsources = [\"*.dz\"]\n\n\
    [dependencies]\nstd = { open = true }\n\n[build]\noutput = \"executable\"\n";

impl Loaded {
    /// The project at `path`, a folder or a `dazzle.toml`.
    pub fn at(path: &str) -> Result<Loaded, String> {
        Loaded::in_mode(path, Mode::Editor)
    }

    /// [`Loaded::at`], fetching what the project's `dazzle.lock` pins as a build does: `dz
    /// bind` reads a binding the project depends on by git, which an editor's analysis,
    /// offline, never fetches.
    pub fn fetching(path: &str) -> Result<Loaded, String> {
        Loaded::in_mode(path, Mode::Build)
    }

    fn in_mode(path: &str, mode: Mode) -> Result<Loaded, String> {
        let given = Path::new(path);
        let manifest = if given.is_dir() { given.join("dazzle.toml") } else { given.to_owned() };
        if !manifest.is_file() {
            return Err(format!("no project here: {} does not exist", manifest.display()));
        }
        // Absolute, so the paths the analysis records can be told apart from each other.
        let manifest = std::env::current_dir().map_err(|e| e.to_string())?.join(manifest);
        let root = manifest.parent().map(Path::to_owned);
        Ok(Loaded {
            analysis: dz_driver::analyse_with(&manifest, &|_| None, mode),
            root,
            scratch: None,
        })
    }

    /// The project at `path`, or, for `.` with no project in it, an empty one: `std` is
    /// asked about from anywhere.
    pub fn here_or_std(path: &str) -> Result<Loaded, String> {
        // WASI has no temporary folder to stand one up in (`temp_dir` panics there), so the
        // website's build asks about a project or not at all.
        if path != "." || Path::new("dazzle.toml").is_file() || cfg!(target_family = "wasm") {
            return Loaded::at(path);
        }
        let dir = std::env::temp_dir().join(format!("dazzle-std-{}", std::process::id()));
        let written = std::fs::create_dir_all(&dir)
            .and_then(|()| std::fs::write(dir.join("dazzle.toml"), EMPTY))
            .and_then(|()| std::fs::write(dir.join("main.dz"), "on start() {}\n"));
        written.map_err(|e| format!("cannot write {}: {e}", dir.display()))?;
        let analysis = analyse(&dir.join("dazzle.toml"));
        Ok(Loaded { analysis, root: None, scratch: Some(dir) })
    }

    /// Say on standard error that the answer comes from a program with errors in it.
    pub fn note_errors(&self) {
        let n = self.analysis.diags.error_count();
        if n > 0 {
            let s = if n == 1 { "" } else { "s" };
            eprintln!("note: the project has {n} error{s}, so this may be incomplete: `dz check`");
        }
    }

    /// A path as a person would name it: from the project's folder when it is inside it, by
    /// whatever name that folder was reached. A C header's is the one the system gives it, with no
    /// link and no short name of Windows' left in it, which the folder's need not be.
    pub fn shown(&self, path: &Path) -> String {
        let root = self.root.as_deref();
        let real = |p: &Path| std::fs::canonicalize(p).ok();
        let short = root
            .and_then(|r| path.strip_prefix(r).ok())
            .map(Path::to_owned)
            .or_else(|| real(path)?.strip_prefix(real(root?)?).ok().map(Path::to_owned));
        short.as_deref().unwrap_or(path).to_string_lossy().replace('\\', "/")
    }
}

fn analyse(manifest: &Path) -> Analysis {
    dz_driver::analyse_with(manifest, &|_| None, Mode::Editor)
}

impl Drop for Loaded {
    fn drop(&mut self) {
        if let Some(dir) = &self.scratch {
            let _ = std::fs::remove_dir_all(dir);
        }
    }
}
