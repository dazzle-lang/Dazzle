//! `std`'s C, lowered once for every program (T-1578), as its objects are compiled once
//! (`shared.rs`, T-0350).
//!
//! A build that has no last build to take pieces from, or one an edit makes lower the whole
//! program, used to lower all of `std` again: about 870 functions, most of what a small
//! program's build wrote, and the same text each time. The first such build keeps the pieces
//! `std`'s own functions reach (`dz_c::Pieces::kept`) in the per-user cache, and the next takes
//! them from there, as an edited build takes a kept module's from the last build's store
//! (`reuse.rs`): `std` is then neither checked for ownership nor lowered.
//!
//! **`std`'s C is one text for almost every program, and the key says when it is not**: which
//! `dz` wrote it, what `std` is built for (its flags, the target, the root manifest's settings),
//! and what of the program its C can depend on. That is what placement decided for its bodies,
//! which reads the implementations of its traits; whether the program inherits or implements
//! something for one of its types (`dz_flow::release::std_answers`); which `Rc`s count with
//! atomics; and which of its `#[inline]` functions a call always inlines. A program that changes
//! one of these has pieces of its own. The key is in the file whole, and compared whole.
//!
//! The types a program reflects on are numbered in the order it names them, so a function that
//! reads the type table holds this program's numbers. None that `std`'s own functions reach
//! does; were one to, nothing is kept (`dz_c::Store::type_readers`). So a program that reads the
//! table leaves and takes `std`'s pieces as any other does.
//!
//! `DZ_INCREMENTAL=0` neither uses nor writes them, and `DZ_INCREMENTAL=verify` lowers the whole
//! program too and fails the build if a file differs.

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};

use crate::native::fnv1a;

const FORMAT: &str = "dz std pieces 1";

/// What this build knows of `std`'s kept pieces.
pub struct StdPieces {
    c_dir: PathBuf,
    /// What the key begins with, known before the program is read.
    built_by: String,
    /// The key, once the program is placed.
    key: RefCell<Option<String>>,
    /// The pieces, once found, until the files are put together from them.
    pieces: RefCell<Option<dz_c::Pieces>>,
    /// With what `std`'s callers' C reads of it (`dz_c::Emitted::facts`), where they were found.
    facts: Cell<Option<u64>>,
}

impl StdPieces {
    /// For a build into `c_dir`.
    pub fn new(c_dir: &Path, line_directives: bool, profile: bool, hot: bool) -> StdPieces {
        let built_by = format!(
            "{FORMAT}\ndz {}\nline-directives {line_directives}\nprofile {profile}\nhot {hot}\n",
            crate::fresh::identity()
        );
        StdPieces {
            c_dir: c_dir.to_owned(),
            built_by,
            key: RefCell::default(),
            pieces: RefCell::default(),
            facts: Cell::default(),
        }
    }

    /// Finds the pieces for the program `c`, every body of which is placed, and says whether
    /// there are any.
    pub fn find(&self, c: &dz_driver::Checked<'_>) -> bool {
        // What a library exports decides how the structs C sees are laid out, `std`'s too
        // (`dz_c`'s `crossing`).
        if c.ws.module(c.ws.root).is_library() {
            return false;
        }
        let key = self.key_of(c);
        let found = std::fs::read_to_string(self.path(&key)).ok().and_then(|text| {
            let (facts, pieces) = text.strip_prefix(key.as_str())?.split_once('\n')?;
            let facts = u64::from_str_radix(facts.strip_prefix("facts ")?, 16).ok()?;
            Some((facts, dz_c::Pieces::from_text(pieces)?))
        });
        *self.key.borrow_mut() = Some(key);
        self.facts.set(found.as_ref().map(|(f, _)| *f));
        *self.pieces.borrow_mut() = found.map(|(_, p)| p);
        self.found()
    }

    /// Forgets what [`StdPieces::find`] found: this build chooses its modules again.
    pub fn forget(&self) {
        self.key.take();
        self.pieces.take();
        self.facts.set(None);
    }

    /// Whether this build takes `std`'s pieces from the cache.
    pub fn found(&self) -> bool {
        self.facts.get().is_some()
    }

    pub fn facts(&self) -> Option<u64> {
        self.facts.get()
    }

    /// The same, looked at and left where they are.
    pub fn look<T>(&self, at: impl FnOnce(&dz_c::Pieces) -> T) -> Option<T> {
        self.pieces.borrow().as_ref().map(at)
    }

    /// The pieces found, to put the files together from.
    pub fn take(&self) -> Option<dz_c::Pieces> {
        self.pieces.take()
    }

    /// Keeps `std`'s pieces of `store`, what a build that lowered every module made, for the
    /// next program, unless they are kept already. `facts` are `std`'s.
    pub fn keep(&self, ws: &dz_project::Workspace, store: &dz_c::Store, facts: u64) {
        let key = self.key.borrow();
        let Some(key) = key.as_ref().filter(|_| !self.found()) else { return };
        let others: Vec<String> = ws
            .modules()
            .filter(|m| m.foreign.is_none() && m.id != ws.prelude)
            .map(|m| dz_c::module_stem(&m.name))
            .collect();
        let others: HashSet<&str> = others.iter().map(String::as_str).collect();
        let pieces = store.lowered.clone().kept(&others);
        // One that is no function's name could be anywhere.
        let every = &store.lowered.fns;
        let reads = |name: &String| pieces.fns.contains_key(name) || !every.contains_key(name);
        if store.type_readers.iter().any(reads) {
            return;
        }
        let text = format!("{key}facts {facts:016x}\n{}", pieces.to_text());
        // A build that cannot write it is only not faster next time.
        let _ = crate::shared::write(&self.path(key), text.as_bytes());
    }

    fn path(&self, key: &str) -> PathBuf {
        let name = format!("pieces-{:016x}", fnv1a(key.as_bytes()));
        crate::shared::c_object_dir(&self.c_dir, &name).join("pieces")
    }

    fn key_of(&self, c: &dz_driver::Checked<'_>) -> String {
        let build = &c.ws.module(c.ws.root).build;
        let regions = build.regions && std::env::var_os("DZ_REGIONS").is_none_or(|v| v != "0");
        let answers = dz_flow::release::std_answers(c.hir, c.table, c.res, c.placements);
        let atomic = dz_check::SharedCounts::of(c.table, c.hir).fingerprint(c.res);
        let inlined = dz_c::inlined_always(c.hir, c.files, c.ws.prelude);
        let mut key = self.built_by.clone();
        key.push_str(&format!("flags {}\n", c.std_flags.join(" ")));
        key.push_str(&format!("target {:?}\n", c.ws.target));
        key.push_str(&format!(
            "build {:?} {:?} check_trusted {} regions {regions}\n",
            build.optimize, build.type_info, build.check_trusted
        ));
        key.push_str(&format!("answers {:016x}\n", fnv1a(answers.join("\n").as_bytes())));
        key.push_str(&format!("atomic {:016x}\n", fnv1a(&atomic)));
        key.push_str(&format!("inlined {:016x}\n", fnv1a(format!("{inlined:?}").as_bytes())));
        key
    }
}
