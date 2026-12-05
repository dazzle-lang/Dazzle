//! What every program shares, compiled once for all of them (T-0182, T-0350): the objects of
//! `std` and the runtime, and the C wrappers over an imported C++ header (T-0352), in a
//! per-user cache. A new project, a build from clean or `dz test`'s harness then starts with
//! them already compiled, as a C program starts with its standard library already built.
//!
//! Each folder is named for what is in it, so anything that changes it (another `dz`, another
//! compiler or flag, a harness) gets a folder of its own and a stale one is never used.
//! Several `dz` processes can use one folder at once, as the test suite does, so nothing in
//! it is written in place: each file is written beside its final name and renamed onto it.

use std::path::{Path, PathBuf};

use crate::native::fnv1a;

/// A folder used more recently than this is kept however many there are: a build may be
/// using it. The test suite alone uses about ten at once (`--track-memory`, `DZ_REGIONS=0`,
/// `check_trusted`, each harness).
const IN_USE: std::time::Duration = std::time::Duration::from_secs(60 * 60);

/// How many folders of shared C objects the cache keeps beyond those used in the last hour:
/// one object each, and every build mode, compiler and `std` makes its own.
const C_KEEP: usize = 48;

/// The folder of one C object every project shares (T-0350), `c/std-<key>/`: `std.c`,
/// `std.inst.c` or the runtime's `dz_rt.c`, whose text is the same whatever the program, and
/// `key` a hash of that text, the headers it includes, the compiler and its flags. So a second
/// project, or one built from clean, links the object an earlier build compiled. The folder
/// holds the sources it was compiled from too, which its debug information names.
pub fn c_object_dir(build: &Path, key: &str) -> PathBuf {
    let root = root(build).join("c");
    let dir = root.join(format!("std-{key}"));
    let new = !dir.exists();
    let _ = std::fs::create_dir_all(&dir);
    // Its time is when a build last used the folder, which pruning goes by.
    let _ = std::fs::write(dir.join("used"), b"");
    if new {
        prune(&root, &dir, C_KEEP);
        // The C++ output's folders, `std-<hash>/` at the cache's top (T-0182), which nothing
        // since that backend went (T-0342) uses or prunes: one could be most of a gigabyte. A
        // `dz` from before 0.4 still using one makes it again.
        prune(root.parent().unwrap_or(&root), &dir, 0);
    }
    dir
}

/// How many folders of C++ wrappers the cache keeps beyond those used in the last hour: one
/// for each library, compiler and set of flags (T-0352).
const WRAP_KEEP: usize = 16;

/// The folder of one C++ library's wrappers (`wrap.rs`), `wrap/std-<key>/`: their sources,
/// objects and stamps, `key` a hash of the compiler, its flags and the module.
pub fn wrap_dir(build: &Path, key: &str) -> PathBuf {
    let root = root(build).join("wrap");
    let dir = root.join(format!("std-{key}"));
    let new = !dir.exists();
    let _ = std::fs::create_dir_all(&dir);
    let _ = std::fs::write(dir.join("used"), b"");
    if new {
        prune(&root, &dir, WRAP_KEEP);
    }
    dir
}

/// What the C build's `#line`s name instead of `std`'s pseudo-paths: a copy of each source in
/// the cache, `c/std-src-<hash>/std/…`, which a debugger opens when stepping into `List::push`
/// (spec §16.3). Keyed by every source's
/// text, so a `dz` with another `std` writes its own; written once, then only read.
pub fn c_std_sources(build: &Path) -> std::collections::HashMap<String, String> {
    let sources = dz_project::embedded_sources();
    let mut hash = String::new();
    for (pseudo, text) in &sources {
        hash.push_str(pseudo);
        hash.push('\0');
        hash.push_str(text);
        hash.push('\0');
    }
    let dir = c_object_dir(build, &format!("src-{:016x}", fnv1a(hash.as_bytes())));
    let complete = dir.join("complete");
    let mut renames = std::collections::HashMap::new();
    for (pseudo, text) in &sources {
        // `<std>/math/vec3.dz` → `…/std-src-<hash>/std/math/vec3.dz`.
        let copy = dir.join(pseudo.replace(['<', '>'], ""));
        if !complete.exists() {
            if let Some(parent) = copy.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = write(&copy, text.as_bytes());
        }
        renames.insert(pseudo.to_string(), copy.display().to_string().replace('\\', "/"));
    }
    let _ = std::fs::write(complete, b"");
    renames
}

/// The per-user cache (`dz_project::user_cache_dir`), or where there is none, the build's
/// own `obj/shared/`, which still serves every build of that project.
fn root(build: &Path) -> PathBuf {
    if let Some(dir) = dz_project::user_cache_dir() {
        return dir;
    }
    let dir = build.join("obj").join("shared");
    // Absolute, since the files in it are named in `#line`s and by objects' stamps.
    if dir.is_absolute() {
        dir
    } else {
        std::env::current_dir().map(|cwd| cwd.join(&dir)).unwrap_or(dir)
    }
}

/// Remove all but the `keep` most recently used folders, never `current` and never one used
/// within `IN_USE`.
fn prune(root: &Path, current: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let mut folders: Vec<(std::time::SystemTime, PathBuf)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with("std-"))
        .map(|e| {
            // A folder just made has no `used` yet, but is as new as its own time.
            let path = e.path();
            let used = std::fs::metadata(path.join("used")).or_else(|_| std::fs::metadata(&path));
            (used.and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH), path)
        })
        .collect();
    folders.sort_by_key(|(used, _)| std::cmp::Reverse(*used));
    let now = std::time::SystemTime::now();
    for (used, folder) in folders.into_iter().skip(keep) {
        let recent = now.duration_since(used).map_or(true, |age| age < IN_USE);
        if folder != current && !recent {
            // Another process may still be using it; it is made again if so.
            let _ = std::fs::remove_dir_all(folder);
        }
    }
}

/// Give each writer its own temporary file beside `path` for the atomic rename.
pub fn temp_of(path: &Path) -> PathBuf {
    let mut name = path.file_name().unwrap_or_default().to_os_string();
    #[cfg(not(target_os = "wasi"))]
    let suffix = std::process::id();
    #[cfg(target_os = "wasi")]
    let suffix = {
        use std::hash::BuildHasher;

        // WASI has no process IDs. Use a randomly seeded hash for the temporary name.
        std::collections::hash_map::RandomState::new().hash_one(())
    };
    name.push(format!(".{suffix}.tmp"));
    path.with_file_name(name)
}

/// Write `contents` to `path`, through a file renamed onto it, unless it already holds
/// them. A process reading it sees the old file or the new one, never half of one.
pub fn write(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    if std::fs::read(path).is_ok_and(|old| old == contents) {
        return Ok(());
    }
    replace(path, contents)
}

/// [`write`], even when `path` already holds `contents`: for a stamp, whose own time is part
/// of what it says (`native::refreshed`).
pub fn replace(path: &Path, contents: &[u8]) -> std::io::Result<()> {
    let temp = temp_of(path);
    std::fs::write(&temp, contents)?;
    match std::fs::rename(&temp, path) {
        Ok(()) => Ok(()),
        // Windows refuses to replace a file another process has open. That process put it
        // there, from the same contents, since a folder's name is its contents.
        Err(_) if std::fs::read(path).is_ok_and(|old| old == contents) => {
            let _ = std::fs::remove_file(&temp);
            Ok(())
        }
        Err(e) => {
            let _ = std::fs::remove_file(&temp);
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dz_shared_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A folder whose `used` is `age` old.
    fn folder(root: &Path, name: &str, age: Duration) -> PathBuf {
        let dir = root.join(name);
        std::fs::create_dir_all(&dir).unwrap();
        let used = std::fs::File::create(dir.join("used")).unwrap();
        used.set_modified(SystemTime::now() - age).unwrap();
        dir
    }

    #[test]
    fn pruning_keeps_the_most_recent_and_any_in_use() {
        let root = scratch("prune");
        let day = Duration::from_secs(24 * 60 * 60);
        const KEEP: usize = 8;
        // Ten old enough to go, the newest `KEEP` of which stay; and three in use, which stay
        // although they would make more than `KEEP`.
        let old: Vec<PathBuf> =
            (0..10).map(|i| folder(&root, &format!("std-old{i:02}"), day * (i + 1))).collect();
        let busy: Vec<PathBuf> =
            (0..3).map(|i| folder(&root, &format!("std-busy{i}"), Duration::ZERO)).collect();
        // Not the cache's: never touched, whatever its age.
        let other = folder(&root, "notes", day * 100);
        prune(&root, &busy[0], KEEP);
        for dir in busy.iter().chain(&old[..KEEP - 3]).chain([&other]) {
            assert!(dir.exists(), "{} was removed", dir.display());
        }
        for dir in &old[KEEP - 3..] {
            assert!(!dir.exists(), "{} was kept", dir.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn write_replaces_a_file_whole_and_leaves_an_unchanged_one_alone() {
        let root = scratch("write");
        let path = root.join("std.h");
        write(&path, b"one").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"one");
        // Unchanged: not written again, so its time stays, as clang++'s precompiled headers
        // need of their inputs.
        let before = std::fs::metadata(&path).unwrap().modified().unwrap();
        std::thread::sleep(Duration::from_millis(20));
        write(&path, b"one").unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().modified().unwrap(), before);
        write(&path, b"two").unwrap();
        assert_eq!(std::fs::read(&path).unwrap(), b"two");
        // Nothing left beside it.
        assert_eq!(std::fs::read_dir(&root).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }
}
