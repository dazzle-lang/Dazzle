//! One stamp for a folder of C++ wrappers (T-0758): what a build that checked them found, so the
//! next need not open a stamp for each of the hundreds in it.
//!
//! `build/wrap/<module>-<key>/checked` lists the files the wrappers were compiled from, which are
//! nearly the same ones for all of them, and each object by its size and time. It says that *that*
//! object was compiled from those files, which stays true whatever is done to the folder after: an
//! object compiled again is another, and is not in it. So nothing has to delete it, and a build
//! that was stopped, or another running at the same time, cannot make it wrong.
//!
//! Each object keeps a stamp of its own, written as it is compiled (`native::write_stamp`), which
//! is what is asked of one this does not list, or of them all once a file they read has changed.
//! A wrapper's own source is not listed: its name is of its text, and the object's is the same.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use crate::native::{nanos, settled_before, Lookups};

const FORMAT: &str = "dz wrappers checked 1";

/// What a file is told by: its size, and its time in nanoseconds since the epoch.
type Identity = (u64, u128);

/// What a folder's stamp says, less what it cannot be trusted for.
#[derive(Default)]
struct Stamp {
    /// The files read, as a stamp's lines (`native::Input::line`).
    inputs: String,
    /// The newest a file's time may be to be trusted (`native::SETTLED`).
    settled: u128,
    /// The objects, by their names in the folder.
    objects: HashMap<String, Identity>,
}

impl Stamp {
    /// The stamp of `dir`, if it has one that can be read. An object as new as the stamp is left
    /// out: one that replaced it within a tick of the clock would have its size and time.
    fn read(dir: &Path) -> Option<Stamp> {
        let path = dir.join("checked");
        // The time first: a stamp written since then is newer than it is taken to be.
        let settled = settled_before(std::fs::metadata(&path).ok()?.modified().ok()?);
        let text = std::fs::read_to_string(&path).ok()?;
        let rest = text.strip_prefix(FORMAT)?.strip_prefix('\n')?;
        let (inputs, listed) = rest.split_once("objects\n")?;
        let mut objects = HashMap::new();
        for line in listed.lines() {
            let mut parts = line.splitn(3, ' ');
            let identity = (parts.next()?.parse().ok()?, parts.next()?.parse().ok()?);
            if identity.1 < settled {
                objects.insert(parts.next()?.to_owned(), identity);
            }
        }
        Some(Stamp { inputs: inputs.to_owned(), settled, objects })
    }
}

/// The size and time of each of `names` that is in `dir`, from its listing: on Windows that is
/// all of them in a few reads, where asking for each is a file opened.
fn identities(dir: &Path, names: &HashSet<String>) -> HashMap<String, Identity> {
    let mut found = HashMap::new();
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let Ok(name) = entry.file_name().into_string() else { continue };
        if !names.contains(&name) {
            continue;
        }
        let identity =
            entry.metadata().ok().and_then(|m| Some((m.len(), nanos(m.modified().ok()?)?)));
        if let Some(identity) = identity {
            found.insert(name, identity);
        }
    }
    found
}

fn name_of(path: &Path) -> String {
    path.file_name().unwrap_or_default().to_string_lossy().into_owned()
}

/// A folder of wrappers being checked by a build.
pub struct Folder {
    dir: PathBuf,
    /// What is in the folder of what this build asks for, looked up before any stamp was read:
    /// an object replaced since then is recorded as the one it was, which is gone.
    found: HashMap<String, Identity>,
    inputs: BTreeSet<String>,
    objects: HashMap<String, Identity>,
    /// Whether anything was found current that the folder's stamp did not say.
    added: bool,
}

impl Folder {
    /// `dir`, to be asked of the files called `names`.
    pub fn open(dir: &Path, names: &HashSet<String>, lookups: &Lookups) -> Folder {
        let found = identities(dir, names);
        // Every file it lists as it was, and none of them as new as the stamp.
        let current = Stamp::read(dir)
            .filter(|s| lookups.settled(&s.inputs).is_some_and(|newest| newest < s.settled))
            .unwrap_or_default();
        let inputs = current.inputs.lines().map(str::to_owned).collect();
        Folder { dir: dir.to_path_buf(), found, inputs, objects: current.objects, added: false }
    }

    /// Whether the folder's stamp says that `path`, one of its files, is up to date.
    pub fn holds(&self, path: &Path) -> bool {
        let name = name_of(path);
        self.found.get(&name).is_some_and(|now| self.objects.get(&name) == Some(now))
    }

    /// Whether `path` was in the folder.
    pub fn has(&self, path: &Path) -> bool {
        self.found.contains_key(&name_of(path))
    }

    /// Records `path`, whose own stamp, `stamp`, was found to hold; it was compiled from `source`.
    pub fn add(&mut self, path: &Path, source: &Path, stamp: &str) {
        let name = name_of(path);
        let Some(now) = self.found.get(&name) else { return };
        for line in stamp.lines().filter(|l| !l.is_empty()) {
            let own = || line.splitn(4, ' ').nth(3).map(Path::new).and_then(Path::file_name);
            if !self.inputs.contains(line) && own() != source.file_name() {
                self.inputs.insert(line.to_owned());
            }
        }
        self.objects.insert(name, *now);
        self.added = true;
    }

    /// Writes the folder's stamp, if there is anything new to say. What it said of objects this
    /// build did not ask for is kept, for a program and its tests may use different ones. Not
    /// writing it costs the next build the same check.
    pub fn save(&self) {
        if !self.added {
            return;
        }
        let mut text = format!("{FORMAT}\n");
        for line in &self.inputs {
            text.push_str(line);
            text.push('\n');
        }
        text.push_str("objects\n");
        let mut objects: Vec<_> = self.objects.iter().collect();
        objects.sort();
        for (name, (len, time)) in objects {
            text.push_str(&format!("{len} {time} {name}\n"));
        }
        // Even when the text is the same: its own time is what says which times to trust.
        let _ = crate::shared::replace(&self.dir.join("checked"), text.as_bytes());
    }
}

/// What the stamps of the folders `objects` are in say those were compiled from: the files, as a
/// stamp's lines, and the objects it says so of. What is left has only its own stamp.
pub fn inputs_of(objects: &[PathBuf]) -> (Vec<String>, HashSet<PathBuf>) {
    let mut folders: HashMap<&Path, Vec<&PathBuf>> = HashMap::new();
    for object in objects {
        if let Some(dir) = object.parent() {
            folders.entry(dir).or_default().push(object);
        }
    }
    let mut lists = Vec::new();
    let mut told = HashSet::new();
    for (dir, objects) in folders {
        // Looked up before the stamp is read, as `Folder::open` does.
        if !dir.join("checked").is_file() {
            continue;
        }
        let found = identities(dir, &objects.iter().map(|o| name_of(o)).collect());
        let Some(stamp) = Stamp::read(dir) else { continue };
        let of = objects.into_iter().filter(|o| {
            let name = name_of(o);
            found.get(&name).is_some_and(|now| stamp.objects.get(&name) == Some(now))
        });
        let before = told.len();
        told.extend(of.cloned());
        if told.len() > before {
            lists.push(stamp.inputs);
        }
    }
    (lists, told)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::native::{current_in, write_stamp};
    use std::time::{Duration, SystemTime};

    /// A folder of three wrappers of one header, written long enough ago to go by the times.
    struct Wrappers {
        dir: PathBuf,
    }

    impl Wrappers {
        fn new(name: &str) -> Wrappers {
            let dir =
                std::env::temp_dir().join(format!("dz_checked_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let w = Wrappers { dir };
            w.write("lib.hpp", "int one;", 100);
            for i in 0..3 {
                w.compile(i, "object", 50);
            }
            w
        }

        fn path(&self, name: &str) -> PathBuf {
            self.dir.join(name)
        }

        fn write(&self, name: &str, text: &str, age: i64) {
            std::fs::write(self.path(name), text).unwrap();
            self.aged(name, age);
        }

        /// A time to come is newer than any stamp, however slow the machine.
        fn aged(&self, name: &str, age: i64) {
            let by = Duration::from_secs(age.unsigned_abs());
            let now = SystemTime::now();
            self.timed(name, if age < 0 { now + by } else { now - by });
        }

        fn timed(&self, name: &str, time: SystemTime) {
            let file = std::fs::OpenOptions::new().write(true).open(self.path(name)).unwrap();
            file.set_modified(time).unwrap();
        }

        fn compile(&self, i: usize, object: &str, age: i64) {
            let (source, made) = (self.path(&format!("f{i}.cpp")), self.path(&format!("f{i}.o")));
            self.write(&format!("f{i}.cpp"), &format!("#include \"lib.hpp\" // {i}"), 100);
            self.write(&format!("f{i}.o"), object, age);
            let list = format!("x: {} {}\n", source.display(), self.path("lib.hpp").display());
            std::fs::write(made.with_extension("d"), list.replace('\\', "/")).unwrap();
            let _ = std::fs::remove_file(made.with_extension("stamp"));
            write_stamp(&source, &made, SystemTime::now());
        }

        /// What a build does: which of the three the folder's stamp told it are current, and
        /// which are, by that or by their own.
        fn check(&self) -> ([bool; 3], [bool; 3]) {
            let lookups = Lookups::default();
            let object = |i: usize| self.path(&format!("f{i}.o"));
            let names = (0..3).map(|i| name_of(&object(i))).collect();
            let mut folder = Folder::open(&self.dir, &names, &lookups);
            let told = [0, 1, 2].map(|i| folder.holds(&object(i)));
            let current = [0, 1, 2].map(|i| {
                told[i]
                    || current_in(&object(i), &lookups).is_some_and(|stamp| {
                        folder.add(&object(i), &self.path(&format!("f{i}.cpp")), &stamp);
                        true
                    })
            });
            folder.save();
            (told, current)
        }

        fn remove(self) {
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    /// One build checks each object's stamp, and the next opens none of them.
    #[test]
    fn a_folder_that_was_checked_is_not_checked_object_by_object_again() {
        let w = Wrappers::new("once");
        assert_eq!(w.check(), ([false; 3], [true; 3]));
        for i in 0..3 {
            std::fs::remove_file(w.path(&format!("f{i}.stamp"))).unwrap();
        }
        assert_eq!(w.check(), ([true; 3], [true; 3]));
        // The files they read, but for their own sources, for the build stamp.
        let objects: Vec<PathBuf> = (0..3).map(|i| w.path(&format!("f{i}.o"))).collect();
        let (lists, told) = inputs_of(&objects);
        assert_eq!(told.len(), 3);
        assert_eq!(lists.len(), 1);
        assert_eq!(lists[0].lines().count(), 1, "{lists:?}");
        assert!(lists[0].contains("lib.hpp"), "{lists:?}");
        w.remove();
    }

    /// The folder's stamp is of the objects it was written for: one compiled again since, by a
    /// build that was stopped before its own stamp, is not taken for the one before, even with
    /// the header as it was then.
    #[test]
    fn an_object_put_there_since_is_not_the_one_that_was_checked() {
        let w = Wrappers::new("replaced");
        w.check();
        w.write("f1.o", "object", 40);
        std::fs::remove_file(w.path("f1.stamp")).unwrap();
        assert_eq!(w.check(), ([true, false, true], [true, false, true]));
        // Compiled whole: its own stamp says so, and then the folder's.
        w.compile(1, "object of the new header", 30);
        assert_eq!(w.check(), ([true, false, true], [true; 3]));
        assert_eq!(w.check(), ([true; 3], [true; 3]));
        std::fs::remove_file(w.path("f2.o")).unwrap();
        assert_eq!(w.check(), ([true, true, false], [true, true, false]));
        w.remove();
    }

    /// A header that changed is asked of each object's stamp, and so is one only touched, after
    /// which the folder's stamp holds again.
    #[test]
    fn a_header_that_changed_makes_none_of_them_current() {
        let w = Wrappers::new("header");
        w.check();
        w.write("lib.hpp", "int one;", 20);
        assert_eq!(w.check(), ([false; 3], [true; 3]), "touched");
        assert_eq!(w.check(), ([true; 3], [true; 3]), "and known by its new time");
        let time = std::fs::metadata(w.path("lib.hpp")).unwrap().modified().unwrap();
        w.write("lib.hpp", "int two;", 10);
        assert_eq!(w.check(), ([false; 3], [false; 3]), "changed");
        w.write("lib.hpp", "int one;", 20);
        w.timed("lib.hpp", time);
        assert_eq!(w.check(), ([true; 3], [true; 3]), "put back");
        w.remove();
    }

    /// An object as new as the stamp may be replaced within the same tick of the clock, so it is
    /// asked for itself until its time has settled, whatever the stamp says and however often it
    /// is written; so is every object while a header is that new.
    #[test]
    fn a_time_as_new_as_the_stamp_is_not_trusted() {
        let w = Wrappers::new("settled");
        w.aged("f0.o", -600);
        w.check();
        assert_eq!(w.check(), ([false, true, true], [true; 3]));
        std::fs::remove_file(w.path("f0.stamp")).unwrap();
        assert_eq!(w.check(), ([false, true, true], [false, true, true]));
        w.write("lib.hpp", "int one;", -600);
        w.compile(0, "object", 50);
        w.check();
        assert_eq!(w.check().0, [false; 3]);
        w.remove();
    }

    /// A program and its tests may use different wrappers of one library: each build adds to
    /// what the folder's stamp says, and a stamp that is not one is as good as none.
    #[test]
    fn what_another_build_checked_is_kept() {
        let w = Wrappers::new("kept");
        let only = |i: usize| {
            let lookups = Lookups::default();
            let object = w.path(&format!("f{i}.o"));
            let mut folder = Folder::open(&w.dir, &HashSet::from([name_of(&object)]), &lookups);
            let held = folder.holds(&object);
            if !held {
                let stamp = current_in(&object, &lookups).unwrap();
                folder.add(&object, &w.path(&format!("f{i}.cpp")), &stamp);
            }
            folder.save();
            held
        };
        assert_eq!([only(0), only(1), only(0), only(1)], [false, false, true, true]);
        std::fs::write(w.path("checked"), format!("{FORMAT}\nnot a line\nobjects\n9")).unwrap();
        assert_eq!([only(0), only(0)], [false, true]);
        w.remove();
    }
}
