//! Sources fetched with git (spec §3.2, §15.1; T-0077, D-0110): a dependency
//! `ui = { git = "…", version = "0.2.0" }` or a recipe `[cpp.libs.imgui] git = "…"`.
//!
//! A source is pinned to one commit by the **lockfile**, `dazzle.lock` beside the root
//! manifest `dazzle.toml`, `one.lock` beside `one.toml`, which is checked in: a `version`
//! names a release tag and `rev` a commit, and the lockfile records the commit each resolved
//! to, so two machines build the same code and a tag moved upstream changes nothing until the
//! entry is deleted. The commit is git's own hash of the whole tree, so it is the content hash
//! too.
//!
//! Each commit is checked out once into the project's own `build/deps/<repository>-<commit,
//! 12 digits>/` (T-0782), its files read-only, and from there a fetched source is source: a
//! dependency's `dazzle.toml` is read from the checkout, a recipe's `root` is relative to it.
//!
//! Only `dz` itself fetches, by running the system's `git`. Analysis for the editor is
//! offline (`online: false`): it reads a checkout already there and otherwise says
//! the source is not fetched yet, as it does for a CMake library not yet built.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::process::Command;

use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_span::{FileId, SourceMap, Span};

use crate::toml::{self, Value};

/// What a git source is pinned by in the manifest.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Pin {
    /// `version = "1.93.0"`: a release, the tag `v1.93.0` or `1.93.0`.
    Version(String),
    /// `rev = "6e9f…"`: a commit, written in full.
    Rev(String),
}

impl Pin {
    fn key(&self) -> (&'static str, &str) {
        match self {
            Pin::Version(v) => ("version", v),
            Pin::Rev(r) => ("rev", r),
        }
    }

    /// As the manifest writes it: `version "1.93.0"`.
    pub fn describe(&self) -> String {
        let (k, v) = self.key();
        format!("{k} \"{v}\"")
    }
}

/// Whether `s` is a commit written in full: 40 hex digits, or 64 for a SHA-256 repository.
pub fn is_commit(s: &str) -> bool {
    (s.len() == 40 || s.len() == 64) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Why a source has no checkout.
#[derive(Debug)]
pub enum FetchError {
    /// Offline (the editor), and the commit is not checked out yet, or not in the lockfile.
    NotFetched,
    /// `git` could not be run at all.
    NoGit(String),
    /// The remote has no tag for the version.
    NoSuchVersion { tried: Vec<String> },
    /// `git` ran and failed: what it said.
    Git(String),
}

/// The lockfile and the checkouts, for one load of a workspace.
pub struct Fetcher {
    /// The lockfile beside the root manifest, named after it ([`lockfile_of`]).
    path: PathBuf,
    /// Whether what is `locked` was read from there. A manifest that has none yet starts from
    /// what the folder's `dazzle.lock` pins, which every manifest of a folder shared before
    /// each had its own (T-1001).
    own: bool,
    /// What the lockfile held when it was read: (url, pin) to commit.
    locked: BTreeMap<(String, Pin), String>,
    /// What this load used, which is what the lockfile will hold.
    used: BTreeMap<(String, Pin), String>,
    online: bool,
    /// Where the checkouts are ([`deps_dir`]).
    deps: PathBuf,
}

impl Fetcher {
    /// The lockfile beside `root_manifest`, read if it exists. One that cannot be read is an
    /// error, so nothing is built from a commit nobody pinned and it is not written over: what
    /// is wrong with it may be a merge (T-0854).
    pub fn new(
        root_manifest: &Path,
        online: bool,
        map: &mut SourceMap,
        diags: &mut Diagnostics,
    ) -> Self {
        let path = lockfile_of(root_manifest);
        let shared = root_manifest.with_file_name("dazzle.lock");
        let own = path.exists();
        let from = if own { &path } else { &shared };
        let deps = deps_dir(root_manifest.parent().unwrap_or(Path::new("")));
        let mut locked = BTreeMap::new();
        match std::fs::read_to_string(from) {
            Ok(text) => {
                let file = map.add(from.clone(), text.clone());
                read_entries(file, from, &text, &mut locked, diags);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => diags.push(Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("cannot read `{}`: {e}", from.display()),
            )),
        }
        Fetcher { path, own, locked, used: BTreeMap::new(), online, deps }
    }

    /// The checkout of `url` at `pin`, fetched first when this load is online and it is
    /// not there yet.
    pub fn checkout(&mut self, url: &str, pin: &Pin) -> Result<PathBuf, FetchError> {
        let key = (url.to_owned(), pin.clone());
        let commit = match (self.locked.get(&key), pin) {
            (Some(c), _) => c.clone(),
            (None, Pin::Rev(r)) => r.to_ascii_lowercase(),
            (None, Pin::Version(_)) if !self.online => return Err(FetchError::NotFetched),
            (None, Pin::Version(v)) => resolve_version(url, v)?,
        };
        let dir = self.deps.join(checkout_name(url, &commit));
        if !dir.is_dir() {
            if !self.online {
                return Err(FetchError::NotFetched);
            }
            fetch(url, pin, &commit, &dir)?;
        }
        self.used.insert(key, commit);
        Ok(dir)
    }

    /// Write the lockfile when what this load used differs from what it held: a new
    /// source, one resolved again, or one no longer used. Never offline, since the editor
    /// does not decide what a build pins. The text it was given, when it was written.
    pub fn save(&self) -> std::io::Result<Option<String>> {
        if !self.online || (self.own && self.used == self.locked) {
            return Ok(None);
        }
        // Nothing fetched and nothing locked: no lockfile to write or keep.
        if self.used.is_empty() && !self.path.exists() {
            return Ok(None);
        }
        let mut text = String::from(
            "# Written by `dz`: the commit each git source is pinned to (spec §3.2). Check it\n\
             # in, so that every machine builds the same code. Delete an entry to resolve its\n\
             # version again.\n\ngit = [\n",
        );
        for ((url, pin), commit) in &self.used {
            let (k, v) = pin.key();
            text.push_str(&format!(
                "    {{ url = \"{}\", {k} = \"{}\", commit = \"{commit}\" }},\n",
                escape(url),
                escape(v)
            ));
        }
        text.push_str("]\n");
        // Whole or not at all, so one cut short does not lose what was pinned.
        let name = self.path.file_name().unwrap_or_default().to_string_lossy();
        let part = self.path.with_file_name(format!(".{name}.{}", std::process::id()));
        let written =
            std::fs::write(&part, &text).and_then(|()| std::fs::rename(&part, &self.path));
        if written.is_err() {
            let _ = std::fs::remove_file(&part);
        }
        written.map(|()| Some(text))
    }

    pub fn lockfile(&self) -> &Path {
        &self.path
    }
}

/// The lockfile of the project `manifest` is of: `dazzle.lock` for `dazzle.toml`, `one.lock` for
/// `one.toml`. Two manifests of one folder are two programs, and each pins what it fetches: they
/// shared one file, and each build dropped what the other had pinned (T-1001).
pub fn lockfile_of(manifest: &Path) -> PathBuf {
    manifest.with_extension("lock")
}

/// What the lockfile `text` pins, into `locked`; an entry that pins nothing is an error.
fn read_entries(
    file: FileId,
    name: &Path,
    text: &str,
    locked: &mut BTreeMap<(String, Pin), String>,
    diags: &mut Diagnostics,
) {
    let before = diags.len();
    let name = name.file_name().unwrap_or_default().to_string_lossy();
    let doc = toml::parse(file, text, diags);
    if diags.len() != before {
        return;
    }
    let mut bad = |at: Span, label: &str| {
        diags.push(
            Diagnostic::error(
                codes::MANIFEST_BAD_VALUE,
                format!("`{name}` has an entry that pins nothing"),
            )
            .at(file, at, label)
            .with_help(
                "put back the lockfile as it was checked in, or delete the entry, and the next \
                     build pins its source again (spec §3.2)",
            ),
        );
    };
    let Some(entries) = doc.table("").and_then(|t| t.get("git")) else { return };
    let Value::Array(items, _) = entries else {
        return bad(entries.span(), "expected a list of entries");
    };
    for item in items {
        let Value::InlineTable(fields, at) = item else {
            bad(item.span(), "expected `{ url = \"…\", version = \"…\", commit = \"…\" }`");
            continue;
        };
        let get = |k: &str| {
            fields.iter().find(|f| f.key == k).and_then(|f| match &f.value {
                Value::Str(s, span) => Some((s.clone(), *span)),
                _ => None,
            })
        };
        let pin = match (get("version"), get("rev")) {
            (Some((v, _)), None) => Pin::Version(v),
            (None, Some((r, _))) => Pin::Rev(r),
            _ => {
                bad(*at, "expected a `version` or a `rev`");
                continue;
            }
        };
        let (Some((url, _)), Some((commit, commit_at))) = (get("url"), get("commit")) else {
            bad(*at, "expected a `url` and a `commit`");
            continue;
        };
        if !is_commit(&commit) {
            bad(commit_at, "expected a commit's 40 hex digits");
        } else if matches!(&pin, Pin::Rev(r) if !r.eq_ignore_ascii_case(&commit)) {
            // Built, it would be other code than the manifest names.
            bad(commit_at, "not the commit its `rev` names");
        } else {
            locked.insert((url, pin), commit);
        }
    }
}

fn escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

/// Where the project at `root` keeps what it fetches: `build/deps/` in it, as an absolute path,
/// since what is there is named in `#line`s and in stamps. A folder that is itself a checkout,
/// a binding opened in the editor, reads those of the project that fetched it.
pub fn deps_dir(root: &Path) -> PathBuf {
    let root =
        std::env::current_dir().map(|cwd| cwd.join(root)).unwrap_or_else(|_| root.to_owned());
    let root = crate::normalize(&root);
    match checkouts_in(&root).first() {
        Some(at) => root.components().take(*at).collect(),
        None => root.join("build").join("deps"),
    }
}

/// Where the checkout of `url` at `commit` is, or would be, in the project at `root`: for a
/// tool or a test that reads a fetched source, as the lockfile pins it.
pub fn checkout_dir(root: &Path, url: &str, commit: &str) -> PathBuf {
    deps_dir(root).join(checkout_name(url, commit))
}

/// How many digits of a commit a checkout's folder is named by. Not all: Windows' tools stop at
/// a path of 260 characters, a project's own is often 70, and raylib's longest is 114.
const NAMED_DIGITS: usize = 12;

/// `SDL-5d249570393f`: the repository's name, for a person looking for it, and the start of its
/// commit. The commit is the hash of all that is in it, so the URL need not be told apart: two
/// that serve one commit serve the same files.
fn checkout_name(url: &str, commit: &str) -> String {
    let name = url.trim_end_matches('/').trim_end_matches(".git");
    let name = name.rsplit(['/', ':', '\\']).next().unwrap_or("repo");
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' || c == '_' { c } else { '_' })
        .collect();
    format!("{name}-{}", commit[..NAMED_DIGITS.min(commit.len())].to_ascii_lowercase())
}

/// Every place in `path` that is a checkout, `build/deps/<name>-<commit>`: how many components
/// come before its `<name>`.
fn checkouts_in(path: &Path) -> Vec<usize> {
    let parts: Vec<_> = path.components().map(|c| c.as_os_str().to_string_lossy()).collect();
    let named = |s: &str| {
        s.rsplit_once('-').is_some_and(|(_, c)| {
            c.len() == NAMED_DIGITS && c.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    };
    (2..parts.len())
        .filter(|&i| parts[i - 2] == "build" && parts[i - 1] == "deps" && named(&parts[i]))
        .collect()
}

/// Whether `path` is a checkout of one commit in a project's `build/deps/`, or in one. Such a
/// checkout is made once, in a folder named for its commit, read-only and never rewritten, so
/// what is in it is known by its path alone: a build from it need not read it to know it is the
/// same (T-0758). One that is not there is not.
pub fn is_pinned_checkout(path: &Path) -> bool {
    std::fs::canonicalize(path).is_ok_and(|p| !checkouts_in(&p).is_empty())
}

/// `path` from its checkout on, `imgui-5d249570393f/backends`, when it is in one: the same in
/// every project that fetched it, and what is there is too.
pub fn within_checkout(path: &Path) -> Option<PathBuf> {
    let at = *checkouts_in(path).last()?;
    Some(path.components().skip(at).collect())
}

/// The checkout `path` is in, its own folder.
pub(crate) fn checkout_of(path: &Path) -> Option<PathBuf> {
    let at = *checkouts_in(path).last()?;
    Some(path.components().take(at + 1).collect())
}

/// Whether `path`, which something in `from` names, is outside the checkout `from` is in: as it
/// is written, or through a symbolic link on the way, which git makes as the repository says.
/// Never where `from` is in no checkout: a project's own paths are its to choose (spec §3.2).
pub fn leads_out(from: &Path, path: &Path) -> bool {
    RealFolders::default().leads_out(from, path)
}

/// Where the folders of a load's checkouts really are, each asked of the system once: a recipe
/// names hundreds of files in a few folders, and asking where each file was, and its checkout
/// again for each, was most of what reading a project's manifests took (T-1467).
#[derive(Default)]
pub(crate) struct RealFolders {
    known: HashMap<PathBuf, PathBuf>,
}

impl RealFolders {
    /// [`leads_out`], for the many paths of one load.
    pub(crate) fn leads_out(&mut self, from: &Path, path: &Path) -> bool {
        let Some(checkout) = checkout_of(&crate::normalize(from)) else { return false };
        let written = crate::normalize(path);
        if !written.starts_with(&checkout) {
            return true;
        }
        // A file that is no link itself is where its folder is; `..` last names no file.
        let folder = path.parent().filter(|_| path.file_name().is_some() && written != checkout);
        let real = match (std::fs::symlink_metadata(path), folder) {
            (Ok(m), Some(folder)) if !m.is_symlink() => self.folder(folder),
            _ => std::fs::canonicalize(path).ok(),
        };
        match (real, self.folder(&checkout)) {
            (Some(real), Some(checkout)) => !real.starts_with(checkout),
            // Nothing there, which is said where it is looked for.
            _ => false,
        }
    }

    fn folder(&mut self, dir: &Path) -> Option<PathBuf> {
        if let Some(real) = self.known.get(dir) {
            return Some(real.clone());
        }
        // One that is not there is asked for again: a later dependency of the load may be
        // fetched into it.
        let real = std::fs::canonicalize(dir).ok()?;
        self.known.insert(dir.to_path_buf(), real.clone());
        Some(real)
    }
}

/// Whether a glob whose fixed start is `base` reached `path` by going into a checkout: a
/// project's `**/*.dz` does not mean the sources of what it fetched, though a fetched
/// module's own patterns, which start in its checkout, do.
pub(crate) fn glob_entered_checkout(base: &str, path: &Path) -> bool {
    checkouts_in(path).len() > checkouts_in(Path::new(base)).len()
}

/// Whether `dir` is in a checkout that the project at `root` fetched, or one it did; `root` may
/// be in one itself, a binding's opened where it was fetched.
pub(crate) fn fetched_into(root: &Path, dir: &Path) -> bool {
    checkouts_in(dir).len() > checkouts_in(root).len()
}

/// `git` with no prompt for a password, which would hang a build waiting on a terminal
/// nobody is looking at, and none of the user's hooks: a fetched dependency is not their
/// repository. A global `core.hooksPath` runs its `post-checkout` in the temporary
/// checkout too, and one that starts an indexer in the background held its files open
/// while the checkout was renamed into place, which on Windows then failed "being
/// used by another process" (os error 32). The hooks folder given is a file, this program, so
/// it holds none: a relative path was looked for in the checkout, whose files are not ours,
/// and one in a temporary folder could be made by anybody.
///
/// And none of the repository the caller is in: git tells the hooks it runs which one that is
/// through the environment, and a `dz` run from one checked the dependency out over it
/// (T-0821).
fn git() -> Command {
    let mut c = Command::new("git");
    for name in CALLERS_REPOSITORY {
        c.env_remove(name);
    }
    c.env("GIT_TERMINAL_PROMPT", "0");
    let no_hooks = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("/dev/null"));
    let mut hooks = std::ffi::OsString::from("core.hooksPath=");
    hooks.push(no_hooks);
    c.arg("-c").arg(hooks).args(["-c", "core.longpaths=true"]);
    c
}

/// What `git rev-parse --local-env-vars` lists, the variables that say which repository a
/// command is about, but for the three that carry settings (`GIT_CONFIG_PARAMETERS`,
/// `GIT_CONFIG_COUNT` and what it counts): git hands those on to a submodule's commands too, and
/// a CI job passes the credentials for a private repository in them.
const CALLERS_REPOSITORY: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_CONFIG",
    "GIT_OBJECT_DIRECTORY",
    "GIT_DIR",
    "GIT_WORK_TREE",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_GRAFT_FILE",
    "GIT_INDEX_FILE",
    "GIT_NO_REPLACE_OBJECTS",
    "GIT_REPLACE_REF_BASE",
    "GIT_PREFIX",
    "GIT_SHALLOW_FILE",
    "GIT_COMMON_DIR",
    "GIT_NAMESPACE",
];

fn run(cmd: &mut Command) -> Result<String, FetchError> {
    let out = cmd.output().map_err(|e| FetchError::NoGit(e.to_string()))?;
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).into_owned())
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_owned();
        Err(FetchError::Git(if err.is_empty() {
            format!("git exited with {}", out.status)
        } else {
            err
        }))
    }
}

/// The tags a version may be written as: `v1.93.0` first, as most projects tag, then
/// `1.93.0`; a version already starting with `v` is tried as written first.
fn tag_candidates(version: &str) -> Vec<String> {
    let mut out = vec![version.to_owned()];
    match version.strip_prefix('v') {
        Some(bare) => out.push(bare.to_owned()),
        None => out.insert(0, format!("v{version}")),
    }
    out
}

/// The commit a release tag names on the remote, through an annotated tag to the commit
/// it tags.
fn resolve_version(url: &str, version: &str) -> Result<String, FetchError> {
    let tags = tag_candidates(version);
    let refs: Vec<String> = tags.iter().map(|t| format!("refs/tags/{t}")).collect();
    // A pattern matches a ref's name exactly, so the peeled `^{}` line of an annotated tag
    // is listed only when asked for too.
    let patterns: Vec<String> =
        refs.iter().flat_map(|r| [r.clone(), format!("{r}^{{}}")]).collect();
    let listing = run(git().args(["ls-remote", "--tags", "--", url]).args(&patterns))?;
    for r in &refs {
        // An annotated tag lists itself and then, as `<ref>^{}`, the commit it tags.
        let peeled = format!("{r}^{{}}");
        let find = |name: &str| {
            listing.lines().find_map(|l| {
                let (sha, rf) = l.split_once('\t')?;
                (rf == name).then(|| sha.to_owned())
            })
        };
        if let Some(sha) = find(&peeled).or_else(|| find(r)) {
            return Ok(sha);
        }
    }
    Err(FetchError::NoSuchVersion { tried: tags })
}

/// Check `commit` out into `dir`, through a folder of its own that is renamed into place
/// only once it is complete, so a fetch that fails or is interrupted leaves nothing a
/// later load would take for a checkout.
fn fetch(url: &str, pin: &Pin, commit: &str, dir: &Path) -> Result<(), FetchError> {
    let parent = dir.parent().expect("a checkout has a parent");
    std::fs::create_dir_all(parent).map_err(|e| FetchError::Git(e.to_string()))?;
    // Named as a checkout is, so that one left behind is not taken for the project's sources.
    let name = dir.file_name().unwrap_or_default().to_string_lossy();
    let tmp = parent.join(format!(".{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&tmp);
    std::fs::create_dir_all(&tmp).map_err(|e| FetchError::Git(e.to_string()))?;
    let result = (|| {
        let at = |c: &mut Command| {
            c.arg("-C").arg(&tmp);
        };
        let mut init = git();
        at(&mut init);
        run(init.args(["init", "-q"]))?;
        // The commit alone first, which most hosts serve; then the tag, for a host that
        // serves only what a ref names; then everything.
        let mut tries: Vec<Vec<String>> = vec![vec![commit.to_owned()]];
        if let Pin::Version(v) = pin {
            for t in tag_candidates(v) {
                tries.push(vec![format!("refs/tags/{t}")]);
            }
        }
        let mut last = None;
        let mut fetched = false;
        for refspec in &tries {
            let mut f = git();
            at(&mut f);
            match run(f.args(["fetch", "-q", "--depth", "1", "--", url]).args(refspec)) {
                Ok(_) => {
                    let mut has = git();
                    at(&mut has);
                    if run(has.args(["cat-file", "-e", &format!("{commit}^{{commit}}")])).is_ok() {
                        fetched = true;
                        break;
                    }
                }
                Err(e) => last = Some(e),
            }
        }
        if !fetched {
            let mut all = git();
            at(&mut all);
            if let Err(e) = run(all.args([
                "fetch",
                "-q",
                "--",
                url,
                "+refs/heads/*:refs/remotes/origin/*",
                "+refs/tags/*:refs/tags/*",
            ])) {
                return Err(last.unwrap_or(e));
            }
        }
        let mut co = git();
        at(&mut co);
        run(co.args(["-c", "advice.detachedHead=false", "checkout", "-q", commit]))?;
        let mut head = git();
        at(&mut head);
        let got = run(head.args(["rev-parse", "HEAD"]))?;
        if !got.trim().eq_ignore_ascii_case(commit) {
            return Err(FetchError::Git(format!(
                "checked out {} where {commit} was asked for",
                got.trim()
            )));
        }
        Ok(())
    })();
    match result {
        Ok(()) => {
            lock_files(&tmp);
            match install_checkout(&tmp, dir) {
                Ok(()) => Ok(()),
                // Another process put the same checkout there first: it is the same commit.
                Err(_) if dir.is_dir() => {
                    let _ = std::fs::remove_dir_all(&tmp);
                    Ok(())
                }
                Err(e) => {
                    let _ = std::fs::remove_dir_all(&tmp);
                    Err(FetchError::Git(e.to_string()))
                }
            }
        }
        Err(e) => {
            let _ = std::fs::remove_dir_all(&tmp);
            Err(e)
        }
    }
}

/// Every file under `dir` made read-only, git's own left as git made them: nothing notices an
/// edit in a checkout, since it is known by its commit, so an editor should refuse it. A file
/// that cannot be is left: it is a guard, not what the build relies on.
fn lock_files(dir: &Path) {
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(kind) = entry.file_type() else { continue };
        if kind.is_dir() && entry.file_name() != ".git" {
            lock_files(&entry.path());
        } else if kind.is_file() {
            if let Ok(meta) = entry.metadata() {
                let mut perms = meta.permissions();
                perms.set_readonly(true);
                let _ = std::fs::set_permissions(entry.path(), perms);
            }
        }
    }
}

fn install_checkout(tmp: &Path, dir: &Path) -> std::io::Result<()> {
    // A scanner can briefly hold a freshly checked-out file open on Windows, which then refuses
    // the folder a new name: as shared (32) or, for a file further in, as denied (5).
    // Retry the atomic rename without fetching the entire checkout again.
    #[cfg(windows)]
    for delay in [25, 50, 100, 200, 400, 800, 1600] {
        match std::fs::rename(tmp, dir) {
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32)) && !dir.is_dir() => {
                std::thread::sleep(std::time::Duration::from_millis(delay));
            }
            result => return result,
        }
    }
    std::fs::rename(tmp, dir)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_version_is_tried_with_and_without_v() {
        assert_eq!(tag_candidates("1.93.0"), ["v1.93.0", "1.93.0"]);
        assert_eq!(tag_candidates("v2.0"), ["v2.0", "2.0"]);
    }

    #[test]
    fn a_commit_is_written_in_full() {
        assert!(is_commit(&"a".repeat(40)));
        assert!(!is_commit("abc123"));
        assert!(!is_commit(&"g".repeat(40)));
    }

    /// As a virus scanner does with what was just written (T-1597).
    #[test]
    fn a_checkout_is_put_in_place_once_a_file_in_it_is_let_go() {
        let root = std::env::temp_dir().join(format!("dz_held_checkout_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let (tmp, dir) = (root.join(".new"), root.join("greet"));
        std::fs::create_dir_all(tmp.join("src")).unwrap();
        std::fs::write(tmp.join("src/lib.dz"), "pub fn hi() {}\n").unwrap();
        let held = std::fs::File::open(tmp.join("src/lib.dz")).unwrap();
        let scanner = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(150));
            drop(held);
        });
        let put = install_checkout(&tmp, &dir);
        scanner.join().unwrap();
        assert!(put.is_ok(), "{put:?}");
        assert!(dir.join("src/lib.dz").is_file());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_checkout_is_named_by_its_repository_and_commit() {
        let commit = "5d249570393f7a37e037abf22cd6012a4cc56a71";
        assert_eq!(checkout_name("https://github.com/libsdl-org/SDL", commit), "SDL-5d249570393f");
        assert_eq!(checkout_name("git@github.com:ocornut/imgui.git", commit), "imgui-5d249570393f");
    }

    #[test]
    fn a_checkout_reads_the_ones_beside_it() {
        let app = std::env::current_dir().unwrap().join("app");
        let deps = app.join("build").join("deps");
        assert_eq!(deps_dir(Path::new("app")), deps);
        let commit = "5d249570393f7a37e037abf22cd6012a4cc56a71";
        let ui = checkout_dir(&app, "https://example.com/ui", commit);
        assert_eq!(ui, deps.join("ui-5d249570393f"));
        assert_eq!(deps_dir(&ui), deps);
    }

    #[test]
    fn a_glob_stays_out_of_what_was_fetched() {
        let fetched = Path::new("app/build/deps/ui-5d249570393f/src/lib.dz");
        assert!(glob_entered_checkout("app/", fetched));
        assert!(!glob_entered_checkout("app/build/deps/ui-5d249570393f/src/", fetched));
        assert_eq!(
            within_checkout(fetched),
            Some(Path::new("ui-5d249570393f").join("src").join("lib.dz"))
        );
        // A project may call its own folders so.
        assert!(!glob_entered_checkout("app/", Path::new("app/src/build/deps/lib.dz")));
    }
}
