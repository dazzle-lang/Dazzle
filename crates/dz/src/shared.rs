//! What every program shares, compiled once for all of them (T-0182, T-0350): the objects of
//! `std` and the runtime, in a per-user cache. A new project, a build from clean or `dz test`'s
//! harness then starts with them already compiled, as a C program starts with its standard
//! library already built. And what every build of one project shares: the C wrappers over an
//! imported C++ header (T-0352), in its `build/`, as what else is built of a library is (T-0921).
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
/// one object each, and every build mode, compiler and `std` makes its own three, beside the
/// pieces `std`'s C is put together from (`std_pieces.rs`), one for each mode and `std`.
const C_KEEP: usize = 64;

/// The folder of one C object every project shares (T-0350), `c/std-<key>/`: `std.c`,
/// `std.inst.c` or the runtime's `dz_rt.c`, whose text is the same whatever the program, and
/// `key` a hash of that text, the headers it includes, the compiler and its flags. So a second
/// project, or one built from clean, links the object an earlier build compiled. The folder
/// holds the sources it was compiled from too, which its debug information names.
///
/// `std`'s sources (`c_std_sources`) are such a folder too, `std-src-<hash>/`, and count among
/// the `C_KEEP`: every build that links `std`'s objects uses them, so they age with them. So
/// are `std`'s pieces, which its C is put together from (`std_pieces.rs`), `std-pieces-<hash>/`.
pub fn c_object_dir(build: &Path, key: &str) -> PathBuf {
    let root = root(build).join("c");
    let (dir, new) = open(&root, STD, key, C_KEEP);
    if new {
        // The C++ output's folders, `std-<hash>/` at the cache's top (T-0182), which nothing
        // since that backend went (T-0342) uses or prunes: one could be most of a gigabyte. A
        // `dz` from before 0.4 still using one makes it again.
        prune(root.parent().unwrap_or(&root), STD, &dir, 0);
    }
    dir
}

/// What the name of a folder shared by every project starts with.
const STD: &str = "std-";

/// How many folders of C++ wrappers a project keeps beyond those used in the last hour: one
/// for each library, compiler and set of flags (T-0352).
const WRAP_KEEP: usize = 16;

/// The folder of one C++ library's wrappers (`wrap.rs`), `build/wrap/<module>-<key>/` in the
/// project: their sources, objects and stamps, `key` a hash of the compiler and its flags.
///
/// `c_dir` is where the build's C goes, `build/c/` or a folder under it. The wrappers are beside
/// that `c/`, since a program, its tests and its profiled build use the same ones.
pub fn wrap_dir(c_dir: &Path, module: &str, key: &str) -> PathBuf {
    let c = c_dir.ancestors().find(|d| d.file_name().is_some_and(|n| n == "c"));
    let build = c.and_then(Path::parent).unwrap_or(c_dir);
    // Absolute, since the objects' stamps name the files in it.
    let root = crate::fresh::absolute(build).join("wrap");
    open(&root, "", &format!("{}-{key}", dz_c::module_stem(module)), WRAP_KEEP).0
}

/// The folder of the project that stands for one file (`lone.rs`), `files/<key>/` in `cache`.
pub fn lone_dir(cache: &Path, key: &str, keep: usize) -> PathBuf {
    open(&cache.join("files"), "", key, keep).0
}

/// The folder `root/<prefix><key>/`, made if it is not there and marked used now, and whether
/// it was made. Making one prunes those of `root` that start with `prefix` to `keep`, so it
/// grows only by what is in use.
///
/// A folder that is there but empty, which pruning can leave on Windows (see `prune`), is not
/// new: whoever asked for it finds its object missing and compiles it again, into the folder.
fn open(root: &Path, prefix: &str, key: &str, keep: usize) -> (PathBuf, bool) {
    let dir = root.join(format!("{prefix}{key}"));
    let new = !dir.exists();
    let _ = std::fs::create_dir_all(&dir);
    mark_used(&dir);
    if new {
        prune(root, prefix, &dir, keep);
    }
    (dir, new)
}

/// Mark `dir` used now: the modified time of its `used` file, which pruning goes by.
///
/// The time is set, not left to a write. Writing an empty file over an empty one, as this did
/// until T-0496, leaves its time alone on Windows (NTFS, measured 2026-12-09), so a folder
/// looked last used when it was made: once it was an hour old, a build that made a new folder
/// could prune it while another build was linking from it (`LNK1181`).
fn mark_used(dir: &Path) {
    let used =
        std::fs::OpenOptions::new().create(true).truncate(false).write(true).open(dir.join("used"));
    if let Ok(used) = used {
        let _ = used.set_modified(std::time::SystemTime::now());
    }
}

/// When `dir` was last used, if it has been since it was made: a folder with no `used` is one
/// being made, or one pruning emptied and could not remove.
fn last_used(dir: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(dir.join("used")).and_then(|m| m.modified()).ok()
}

/// What the C build's `#line`s name instead of `std`'s pseudo-paths: a copy of each source in
/// the cache, `c/std-src-<hash>/std/…`, which a debugger opens when stepping into `List::push`
/// (spec §16.3). Keyed by every source's
/// text, so a `dz` with another `std` writes its own; written once, then only read.
pub fn c_std_sources(build: &Path) -> std::collections::HashMap<String, String> {
    // Once for all the builds of a process, as it reads all of `std`.
    static HASH: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    let sources = dz_project::embedded_sources();
    let hash = HASH.get_or_init(|| {
        let mut hash = String::new();
        for (pseudo, text) in &sources {
            hash.push_str(pseudo);
            hash.push('\0');
            hash.push_str(text);
            hash.push('\0');
        }
        fnv1a(hash.as_bytes())
    });
    let dir = c_object_dir(build, &format!("src-{hash:016x}"));
    let complete = dir.join("complete");
    let made = complete.exists();
    let mut renames = std::collections::HashMap::new();
    for (pseudo, text) in &sources {
        // `<std>/math/vec3.dz` → `…/std-src-<hash>/std/math/vec3.dz`.
        let copy = dir.join(pseudo.replace(['<', '>'], ""));
        if !made {
            if let Some(parent) = copy.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = write(&copy, text.as_bytes());
        }
        renames.insert(pseudo.to_string(), copy.display().to_string().replace('\\', "/"));
    }
    if !made {
        let _ = std::fs::write(complete, b"");
    }
    renames
}

/// The per-user cache (`dz_project::user_cache_dir`), or where there is none, the build's
/// own `obj/shared/`, which still serves every build of that project.
fn root(build: &Path) -> PathBuf {
    if let Some(dir) = dz_project::user_cache_dir() {
        return dir;
    }
    // Absolute, since the files in it are named in `#line`s and by objects' stamps.
    crate::fresh::absolute(&build.join("obj").join("shared"))
}

/// Remove all but the `keep` most recently used folders whose names start with `prefix`, never
/// `current` and never one used within `IN_USE`.
///
/// A folder with no `used` goes by its own time and does not count toward `keep`. A new one
/// is being made by another build, and is kept. An old one is what `remove_dir_all` left: on
/// Windows it can empty a folder and fail to remove it, as it did 50 of the 80 in one user's
/// cache (2026-12-09), and those took places among the `keep` that folders in use needed.
fn prune(root: &Path, prefix: &str, current: &Path, keep: usize) {
    let Ok(entries) = std::fs::read_dir(root) else { return };
    let now = std::time::SystemTime::now();
    let recent =
        |time: std::time::SystemTime| now.duration_since(time).map_or(true, |age| age < IN_USE);
    let mut used = Vec::new();
    let mut gone = Vec::new();
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(prefix) {
            continue;
        }
        let path = entry.path();
        match last_used(&path) {
            Some(time) => used.push((time, path)),
            None => {
                let made = std::fs::metadata(&path).and_then(|m| m.modified()).unwrap_or(now);
                if !recent(made) {
                    gone.push(path);
                }
            }
        }
    }
    used.sort_by_key(|(time, _)| std::cmp::Reverse(*time));
    gone.extend(used.into_iter().skip(keep).filter(|(time, _)| !recent(*time)).map(|(_, p)| p));
    for folder in gone {
        // Read again: a build may have used it since it was listed.
        if folder == current || last_used(&folder).is_some_and(recent) {
            continue;
        }
        // Not marked used for an hour, so no build is using it. One starting to just as it goes
        // can still fail, and passes when run again; reading the time again above keeps that
        // window as short as it can be.
        let _ = std::fs::remove_dir_all(folder);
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

/// How long [`rename`] keeps trying while Windows refuses.
const RENAME_PATIENCE: std::time::Duration = std::time::Duration::from_secs(2);

/// Rename `from` onto `to`, trying again for up to `RENAME_PATIENCE` while Windows refuses it.
///
/// A file just written is opened by whatever watches the disk (the virus scanner, the search
/// indexer), sometimes without letting it be renamed, and until it is closed a rename fails
/// with "access denied" or a sharing violation. Under the test suite's load (T-0507) the C++
/// wrappers' objects and their `.d` files both failed so, after a compile that succeeded.
pub fn rename(from: &Path, to: &Path) -> std::io::Result<()> {
    let start = std::time::Instant::now();
    loop {
        match std::fs::rename(from, to) {
            Err(e) if refused(&e) && start.elapsed() < RENAME_PATIENCE => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            done => return done,
        }
    }
}

/// Put the object `temp`, just compiled, at `obj`, unless another build has put the same
/// object there first, which is kept, never replaced: that build may be linking it, and GCC's
/// LTO objects differ from one compile to the next, so `lto1` reading one replaced under the
/// link stopped with "resolution sub id … not in object file". A hard link creates the name
/// only if it is not there; a file system without them renames, which is as safe once the name
/// is checked. An error only when `obj` is not there after.
///
/// Both try again while Windows refuses them, as [`rename`] does: a new object is held open
/// by the virus scanner for a moment, longest for content it has not seen, and every build
/// of the test suite compiling a new `dz_rt.obj` at once with `cl` failed so (2026-12-16).
pub fn place(temp: &Path, obj: &Path) -> std::io::Result<()> {
    let start = std::time::Instant::now();
    let placed = loop {
        match std::fs::hard_link(temp, obj) {
            Err(e) if refused(&e) && !obj.is_file() && start.elapsed() < RENAME_PATIENCE => {
                std::thread::sleep(std::time::Duration::from_millis(25));
            }
            Err(_) if !obj.is_file() => break rename(temp, obj),
            _ => break Ok(()),
        }
    };
    let _ = std::fs::remove_file(temp);
    if obj.is_file() {
        Ok(())
    } else {
        placed
    }
}

/// The program the last build left, moved out of the way of the link that writes the next one
/// (T-1284). Windows does not let a linker write over a program that is running, nor over one
/// that something else, a virus scanner or a copy, has open for a moment, and TCC stopped with
/// "could not write app.exe"; a program that is running can be renamed all the same. Once the
/// link is over the old one is deleted, or put back where there is no new one.
pub struct Aside {
    exe: PathBuf,
    old: Option<PathBuf>,
}

impl Aside {
    /// Moves `exe` aside if it is there, trying again for up to `RENAME_PATIENCE` while Windows
    /// refuses it. Where it still does the file stays, and the note says what is wrong before
    /// the linker says it could not write.
    pub fn of(exe: &Path) -> Aside {
        let none = Aside { exe: exe.to_owned(), old: None };
        if !cfg!(windows) {
            return none;
        }
        let (Some(folder), Some(name)) = (exe.parent(), exe.file_name().and_then(|n| n.to_str()))
        else {
            return none;
        };
        // Those an earlier build could not delete, since they were still running.
        let start = format!("{name}{OLD}");
        for entry in std::fs::read_dir(folder).into_iter().flatten().flatten() {
            if entry.file_name().to_str().is_some_and(|n| n.starts_with(&start)) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        // One nothing has open stays: MSVC's linker, which clang uses too, changes only what an
        // edit did, and a link without the last program took 100 ms more, 240 for 140.
        let taken = std::fs::OpenOptions::new().write(true).open(exe).is_err_and(|e| refused(&e));
        if !taken {
            return none;
        }
        let time = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let stamp = time.map_or(0, |t| t.as_nanos());
        let old = folder.join(format!("{start}{}-{stamp:x}", std::process::id()));
        match rename(exe, &old) {
            Ok(()) => Aside { exe: exe.to_owned(), old: Some(old) },
            Err(e) => {
                eprintln!(
                    "note: {} cannot be replaced, another program has it open: {e}",
                    exe.display()
                );
                none
            }
        }
    }
}

impl Drop for Aside {
    fn drop(&mut self) {
        let Some(old) = &self.old else { return };
        if self.exe.is_file() {
            let _ = std::fs::remove_file(old);
        } else {
            let _ = rename(old, &self.exe);
        }
    }
}

/// What a program moved aside has after its name.
const OLD: &str = ".old-";

/// Whether `e` is Windows refusing a file another process has open: `ERROR_ACCESS_DENIED`,
/// `ERROR_SHARING_VIOLATION` or `ERROR_LOCK_VIOLATION`, which pass when it is closed.
fn refused(e: &std::io::Error) -> bool {
    cfg!(windows) && matches!(e.raw_os_error(), Some(5 | 32 | 33))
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
    let placed = match std::fs::rename(&temp, path) {
        Ok(()) => return Ok(()),
        // Windows refuses to replace a file another process has open. That process put it
        // there, from the same contents, since a folder's name is its contents.
        Err(_) if std::fs::read(path).is_ok_and(|old| old == contents) => Ok(()),
        // Or something watching the disk has the new file open (`rename`).
        Err(_) => rename(&temp, path),
    };
    let _ = std::fs::remove_file(&temp);
    placed
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, SystemTime};

    /// A program moved aside is gone once there is a new one, back when there is not, and one that
    /// could not be deleted then is by the next build (T-1284).
    #[test]
    #[cfg(windows)]
    fn a_program_is_moved_aside_for_the_link() {
        let dir = scratch("aside");
        let exe = dir.join("app.exe");
        let names = || {
            let found = std::fs::read_dir(&dir).unwrap().flatten();
            let mut names: Vec<_> =
                found.map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            names.sort();
            names
        };
        let read = |path: &Path| std::fs::read_to_string(path).unwrap();
        const FILE_SHARE_READ: u32 = 1;
        const FILE_SHARE_DELETE: u32 = 4;
        let hold = |share: u32| {
            use std::os::windows::fs::OpenOptionsExt;
            std::fs::OpenOptions::new().read(true).share_mode(share).open(&exe).unwrap()
        };

        // One nothing has open is the linker's to change.
        std::fs::write(&exe, "one").unwrap();
        let aside = Aside::of(&exe);
        assert_eq!(names(), ["app.exe"]);
        drop(aside);

        // One that is running can be renamed and not written, as one held so.
        let held = hold(FILE_SHARE_READ | FILE_SHARE_DELETE);
        let aside = Aside::of(&exe);
        assert!(!exe.exists());
        drop(aside);
        assert_eq!(read(&exe), "one", "a link that wrote nothing leaves the last program");
        let aside = Aside::of(&exe);
        std::fs::write(&exe, "two").unwrap();
        drop(aside);
        drop(held);
        assert_eq!(read(&exe), "two");
        assert_eq!(names(), ["app.exe"]);

        // What was still running then.
        std::fs::write(dir.join("app.exe.old-1-2"), "three").unwrap();
        std::fs::write(dir.join("app.exe.txt"), "four").unwrap();
        drop(Aside::of(&exe));
        assert_eq!(names(), ["app.exe", "app.exe.txt"]);

        // Held open for a moment, as a virus scanner has it, it is waited for.
        let held = hold(FILE_SHARE_READ);
        let waited = std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(300));
            drop(held);
        });
        let aside = Aside::of(&exe);
        assert!(!exe.exists(), "it was not waited for");
        drop(aside);
        waited.join().unwrap();
        let _ = std::fs::remove_dir_all(&dir);
    }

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
        prune(&root, STD, &busy[0], KEEP);
        for dir in busy.iter().chain(&old[..KEEP - 3]).chain([&other]) {
            assert!(dir.exists(), "{} was removed", dir.display());
        }
        for dir in &old[KEEP - 3..] {
            assert!(!dir.exists(), "{} was kept", dir.display());
        }
        let _ = std::fs::remove_dir_all(&root);
    }

    /// Make `dir`'s `used` `age` old, as if the folder was last used then.
    fn last_used_ago(dir: &Path, age: Duration) {
        let used = std::fs::OpenOptions::new().write(true).open(dir.join("used")).unwrap();
        used.set_modified(SystemTime::now() - age).unwrap();
    }

    /// Make a folder's own time `age` old. Windows opens a folder only with backup semantics.
    fn made_ago(dir: &Path, age: Duration) {
        #[cfg(windows)]
        let folder = {
            use std::os::windows::fs::OpenOptionsExt;
            const FILE_FLAG_BACKUP_SEMANTICS: u32 = 0x0200_0000;
            std::fs::OpenOptions::new()
                .write(true)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS)
                .open(dir)
                .unwrap()
        };
        #[cfg(not(windows))]
        let folder = std::fs::File::open(dir).unwrap();
        folder.set_modified(SystemTime::now() - age).unwrap();
    }

    /// T-0496: a folder made long ago and used again is recently used, whatever the platform.
    /// Rewriting an empty `used` left its time alone on Windows, so this folder was pruned.
    #[test]
    fn a_folder_used_again_counts_as_recent() {
        let root = scratch("reused");
        let (dir, new) = open(&root, STD, "reused", 8);
        assert!(new);
        last_used_ago(&dir, Duration::from_secs(2 * 24 * 60 * 60));
        let (again, new) = open(&root, STD, "reused", 8);
        assert_eq!(again, dir);
        assert!(!new);
        prune(&root, STD, &root.join("std-other"), 0);
        assert!(dir.join("used").exists(), "a folder used just now was pruned");
        let _ = std::fs::remove_dir_all(&root);
    }

    /// A folder with no `used` takes no place among those kept: a new one is kept as it is
    /// being made, and an old one, which a removal emptied and left, goes.
    #[test]
    fn a_folder_never_marked_used_does_not_count_toward_keep() {
        let root = scratch("unmarked");
        let day = Duration::from_secs(24 * 60 * 60);
        let newest = folder(&root, "std-newest", Duration::ZERO);
        let older = folder(&root, "std-older", day * 2);
        let making = root.join("std-making");
        std::fs::create_dir_all(&making).unwrap();
        let emptied = root.join("std-emptied");
        std::fs::create_dir_all(&emptied).unwrap();
        made_ago(&emptied, day * 3);
        prune(&root, STD, &newest, 2);
        for dir in [&newest, &older, &making] {
            assert!(dir.exists(), "{} was removed", dir.display());
        }
        assert!(!emptied.exists(), "an old folder with no `used` was kept");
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

    /// T-0921: a program, its tests, its profiled build and its web build compile their C in
    /// folders of their own, and use one folder of wrappers, which the key tells apart.
    #[test]
    fn every_build_of_a_project_uses_one_folder_of_wrappers() {
        let root = std::env::temp_dir().join(format!("dz_shared_wrap_{}", std::process::id()));
        let build = root.join("build");
        let of = |c_dir: &str| super::wrap_dir(&build.join(c_dir), "imgui", "0123");
        for c_dir in ["c", "c/test", "c/web/profile"] {
            assert_eq!(of(c_dir), build.join("wrap").join("imgui-0123"));
        }
        let _ = std::fs::remove_dir_all(&root);
    }
}
