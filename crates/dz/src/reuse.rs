//! An edit re-runs ownership, instantiation and lowering only for the modules it can affect
//! (T-0197, T-0349), stage 2a of the incremental build.
//!
//! The front end still reads the whole program every build: manifests, parsing, macros,
//! names and types. What is left per module is placing memory in its bodies, checking them
//! for ownership, instantiating the generics it uses, and lowering it to C. A module none of
//! whose inputs changed would come out the same, so its pieces are taken from the last
//! build's, and its ownership warnings are printed from its record.
//!
//! **A record per module**, in `build/c/obj/dz/modules-<key>/`, written after a build that
//! succeeded, under the same key as the build stamp (`fresh::key`): another `dz`, option or
//! setting starts with none. It holds a hash of the module's sources and manifest (an
//! imported header's declarations, for one of those), what placement decided for its bodies,
//! what its bodies answer other bodies' placement, which `Rc` handles its calls may replace, whether it read the type table, its
//! *facts*, and its ownership warnings.
//!
//! **Only the modules whose sources changed are placed** (T-0291), with every generic body and
//! every other one that another module writes again in its own C, a default or a constant
//! (`dz_mono::is_emitted_elsewhere`), with those an interface's change reaches, while every module's declarations are as its
//! record says ([`Records::plan`]): its interface, leaving out where its items are, which
//! moves only the C's `#line`s and locations. Placing a body reads of other bodies only a few answers (`dz_flow::release::answers`): whether a function
//! builds its result whole, whether it keeps what it is lent, whether a type's drop only
//! frees and its methods leave its fields alone; and what every build works out from every
//! body (`shared_answers`). A function not placed builds whole as its record says. When the
//! placed modules answer as their records do, and the shared answers are the same, every
//! module not placed would be placed as it was; otherwise every body is placed, and the
//! modules are chosen again. A record's answers name functions by this build's ids, which a
//! program whose interfaces are unchanged numbers the same, so a build that places every body
//! writes every module's record.
//!
//! **The pieces** of the last build (`dz_c::Pieces`) are one store beside the records: every
//! file is put together again from them each build, and the modules not lowered take theirs
//! from it.
//!
//! **A module is affected** when its own record is missing or differs, or what placement
//! decided for its bodies changed, or what it was decided for any generic body, or which `Rc`
//! handles the functions it calls may replace, which says the guards its C leaves out; and when the
//! *interface* of any module it depends on, however indirectly, changed (T-0198), unless
//! only where its items are changed. Then only the modules whose own functions reach that
//! module's instances in the last build's pieces are affected (`dz_c::Pieces::cites`),
//! since those instances were kept for them (T-0650). Everything else keeps its pieces.
//!
//! **The interface** is what of a module other modules' C can be made from: its
//! declarations and signatures, constants, statics, macros, field defaults and default
//! arguments, and the whole of every generic item and trait, whose bodies are copied into
//! the modules that use them. The body of a plain function or method is not in it, so an
//! edit inside one leaves the modules above as they were, as a `.c` edit does in C. What a
//! body's placement depends on in its callees' bodies (whether a call keeps its argument,
//! whether a function builds its result whole) is caught by comparing every body's placement
//! instead. Where an item's position can reach another module's C (a generic's `#line`s, a
//! default's), its line is part of the interface too, apart from the rest: what is lowered
//! into instances, generic items, traits, defaults and constants, is *copied*, and
//! reaches only the modules that reach those instances; anything else, a macro or a `#if`
//! among a type's members, is *positioned*, and reaches every module above.
//!
//! **Facts** are a hash of what other modules' C reads of a lowered module beyond its
//! signatures (`dz_c::Emitted::facts`); when they change, the kept modules above it are
//! lowered too.
//!
//! **Reflection** numbers types in the order modules first name them, across the program, so
//! a program that reads the type table is lowered whole.
//!
//! **A build that would lower every module** takes `std`'s pieces from the per-user cache when
//! a program before it left them there (T-1578, `std_pieces.rs`): the first build of a program,
//! and an edit that reaches every module. Then only `std` is kept.
//!
//! `DZ_INCREMENTAL=0` turns this off. `DZ_INCREMENTAL=verify` also places every body, and
//! fails the build if a module not placed would have been placed differently, and lowers the
//! whole program and fails the build if any file differs from what was put together, which
//! is how the edit corpus (`crates/dz/tests/incremental.rs`) holds this to a clean build.

use std::borrow::Cow;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::SystemTime;

use dz_project::{ModuleId, Workspace};
use dz_resolve::ParsedFile;
use dz_span::SourceMap;

use crate::native::fnv1a;

const FORMAT: &str = "dz module record 4";

/// What one module's last build left.
#[derive(Default)]
struct Record {
    source: u64,
    /// The interface, as its three hashes (T-0650).
    interface: Hashed,
    /// What placement decided for the module's bodies, and for every generic body.
    placement: u64,
    templates: u64,
    /// Which `Rc` handles the calls in the module may replace, which its C leaves guards out by
    /// (`dz_flow::rc_writes::RcWrites::answers`): what the bodies called do, in any module.
    guards: u64,
    /// What other bodies' placement reads of the module's (`dz_flow::release::answers`).
    answers: u64,
    /// What every body's placement reads that is worked out from the whole program, and
    /// what the generic bodies answer (`dz_flow::release::shared_answers`).
    shared: u64,
    /// The module's functions that build their result whole, each as its owner prints.
    whole: Vec<String>,
    reflects: bool,
    /// What its callers' C reads of it beyond its signatures (`dz_c::Emitted::facts`).
    facts: u64,
    warnings: String,
}

/// What a module's record is found by: its name, and for an imported header its path too, since its module has
/// the name of the library, and so has the module of most bindings.
fn name_of(m: &dz_project::Module) -> Cow<'_, str> {
    match &m.foreign {
        Some(_) => format!("{} of {}", m.name, m.manifest_path.display()).into(),
        None => m.name.as_str().into(),
    }
}

/// Every module's record, by [`name_of`] it.
pub struct Records {
    dir: PathBuf,
    by_name: HashMap<String, Record>,
    /// `DZ_INCREMENTAL=verify`: placing only some modules is checked against placing all.
    verify: bool,
    /// What verifying found placed differently, to fail the build with.
    failure: std::cell::RefCell<Option<String>>,
    /// Each module's interface this build, and its declarations, worked out once for
    /// planning, choosing and recording.
    interfaces: std::cell::RefCell<HashMap<ModuleId, Hashed>>,
    /// [`Records::following`]'s answer, worked out once.
    following: std::cell::RefCell<Option<HashSet<ModuleId>>>,
    /// The store, where [`Records::following`] read it, for [`Records::store`].
    stored: std::cell::RefCell<Option<dz_c::Pieces>>,
    /// Whether [`Records::kept_hot`] left in `stored` only what is kept.
    only_kept: std::cell::Cell<bool>,
    /// The store, being read while the program is analysed ([`Records::read_ahead`]).
    reading: std::cell::RefCell<Option<JoinHandle<Option<dz_c::Pieces>>>>,
    /// What is kept of it for the modules chosen, being found while they are checked and lowered
    /// ([`Records::keep_ahead`]), for a backend that reads it at every build.
    keeping: std::cell::RefCell<Option<Keeping>>,
    keeps_ahead: std::cell::Cell<bool>,
    /// What choosing the modules read, for the records of the same placements.
    facts: std::cell::RefCell<Option<Facts>>,
    /// [`source_hash`]'s answers.
    sources: std::cell::RefCell<HashMap<ModuleId, u64>>,
    /// The next store's pieces that this build did not lower, being written while it makes the
    /// program ([`Records::write_ahead`]): whether they are other than the last one's.
    writing: std::cell::RefCell<Option<JoinHandle<std::io::Result<bool>>>>,
    /// Whether that is written, and still beside the store.
    ahead: std::cell::Cell<bool>,
    /// `std`'s pieces, for a build that would lower every module (T-1578).
    std: crate::std_pieces::StdPieces,
}

/// The store the last build of this process wrote, for the next one it makes (T-1611): to read a
/// program's of 50 modules back is a tenth of a reload. It is that build's only while both files are
/// as it left them, by size and time.
struct Remembered {
    path: PathBuf,
    files: [(u64, SystemTime); 2],
    pieces: dz_c::Pieces,
}

static REMEMBERED: Mutex<Option<Remembered>> = Mutex::new(None);

/// The store, but what of it is kept when the modules `stems` are lowered again.
struct Keeping {
    stems: HashSet<String>,
    thread: JoinHandle<Option<dz_c::Pieces>>,
}

fn read_pieces(path: &Path) -> Option<dz_c::Pieces> {
    dz_c::Pieces::from_text(&std::fs::read_to_string(path).ok()?)
}

fn read_store(rest: &Path, lowered: &Path) -> Option<dz_c::Pieces> {
    Some(read_pieces(rest)?.overlaid(read_pieces(lowered)?))
}

/// A build that failed leaves nothing of what it was writing for the next.
impl Drop for Records {
    fn drop(&mut self) {
        self.written_ahead();
        if self.ahead.get() {
            let _ = std::fs::remove_file(crate::shared::temp_of(&self.store_path()));
        }
    }
}

/// Whether this build may reuse, and whether it also checks itself.
pub fn mode() -> Option<bool> {
    match std::env::var("DZ_INCREMENTAL").as_deref() {
        Ok("0") => None,
        Ok("verify") => Some(true),
        _ => Some(false),
    }
}

impl Records {
    /// The records of the last build with `key` under `build/c`; none if there are none.
    pub fn load(c_dir: &Path, key: &str, std: crate::std_pieces::StdPieces) -> Records {
        let dir =
            c_dir.join("obj").join("dz").join(format!("modules-{:016x}", fnv1a(key.as_bytes())));
        let mut by_name = HashMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            // Beside them is the store, tens of megabytes, and what a build that was stopped had
            // of the next one: no other is at work here (`cbuild::lock`).
            let path = entry.path();
            match path.extension().and_then(|e| e.to_str()) {
                Some("rec") => {}
                Some("tmp") => {
                    let _ = std::fs::remove_file(&path);
                    continue;
                }
                _ => continue,
            }
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            if let Some((name, record)) = parse(&text) {
                by_name.insert(name, record);
            }
        }
        let mut records = Records::of_std(std);
        (records.dir, records.by_name) = (dir, by_name);
        records
    }

    /// No records, only `std`'s pieces: for the harness of `dz test` and `dz bench`, whose
    /// builds leave none.
    pub fn of_std(std: crate::std_pieces::StdPieces) -> Records {
        Records {
            dir: PathBuf::new(),
            by_name: HashMap::new(),
            verify: mode() == Some(true),
            failure: Default::default(),
            interfaces: Default::default(),
            following: Default::default(),
            stored: Default::default(),
            only_kept: Default::default(),
            reading: Default::default(),
            keeping: Default::default(),
            keeps_ahead: Default::default(),
            facts: Default::default(),
            sources: Default::default(),
            writing: Default::default(),
            ahead: Default::default(),
            std,
        }
    }

    /// Starts reading the store, on another core, for a backend that reads it at every build that
    /// keeps anything: 30 of the 790 ms an edit of 100 modules took (T-1616).
    #[cfg_attr(not(all(feature = "cranelift", not(target_family = "wasm"))), allow(dead_code))]
    pub fn read_ahead(&self) {
        self.keeps_ahead.set(true);
        let last = REMEMBERED.lock().unwrap_or_else(|e| e.into_inner());
        let remembered = last.as_ref().is_some_and(|r| r.path == self.store_path());
        if remembered || self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return;
        }
        let paths = (self.store_path(), self.lowered_path());
        let thread = std::thread::Builder::new().spawn(move || read_store(&paths.0, &paths.1));
        *self.reading.borrow_mut() = thread.ok();
    }

    /// Starts finding what is kept of the store when `chosen` are lowered again, on another core:
    /// 45 of the 600 ms an edit of 100 modules took (T-1616).
    fn keep_ahead(&self, ws: &Workspace, chosen: &HashSet<ModuleId>) {
        if !self.keeps_ahead.get() || self.keeps_only_std() {
            return;
        }
        let stems: HashSet<String> =
            chosen.iter().map(|m| dz_c::module_stem(&ws.module(*m).name)).collect();
        // Chosen again, with every body placed: what fewer modules keep holds what more do.
        let before = self.keeping.take().filter(|k| k.stems.is_subset(&stems)).map(|k| k.thread);
        let ready = match before {
            Some(_) => None,
            None => self.stored.take().or_else(|| self.remembered()),
        };
        let reading = before.or_else(|| self.reading.take());
        let paths = (self.store_path(), self.lowered_path());
        let lowered = stems.clone();
        let keep = move || {
            let store = match (ready, reading) {
                (Some(store), _) => store,
                (None, Some(reading)) => reading.join().ok()??,
                (None, None) => read_store(&paths.0, &paths.1)?,
            };
            Some(store.kept(&lowered.iter().map(String::as_str).collect()))
        };
        let thread = std::thread::Builder::new().spawn(keep).ok();
        *self.keeping.borrow_mut() = thread.map(|thread| Keeping { stems, thread });
    }

    /// What the store keeps of the modules not in `lowered`; `None` if it cannot be read.
    pub fn kept(&self, lowered: &HashSet<&str>) -> Option<dz_c::Pieces> {
        let ahead = self.keeping.take();
        if let Some(k) = ahead.filter(|k| k.stems.iter().all(|s| lowered.contains(s.as_str()))) {
            if let Ok(Some(kept)) = k.thread.join() {
                return Some(if k.stems.len() == lowered.len() {
                    kept
                } else {
                    kept.kept(lowered)
                });
            }
        }
        Some(self.store()?.kept(lowered))
    }

    /// Starts writing what of `whole` this build did not lower, on another core, beside the store it
    /// takes the place of in [`Records::write`].
    #[cfg_attr(not(all(feature = "cranelift", not(target_family = "wasm"))), allow(dead_code))]
    pub fn write_ahead(&self, whole: &Arc<dz_c::Gathered>) {
        let (whole, path) = (whole.clone(), self.store_path());
        let write = move || {
            let text = whole.rest_text();
            drop(whole);
            if std::fs::read(&path).is_ok_and(|old| old == text.as_bytes()) {
                return Ok(false);
            }
            std::fs::create_dir_all(path.parent().unwrap_or(Path::new("")))?;
            std::fs::write(crate::shared::temp_of(&path), text).map(|()| true)
        };
        *self.writing.borrow_mut() = std::thread::Builder::new().spawn(write).ok();
    }

    /// Waits for what [`Records::write_ahead`] writes, after which nothing else holds `whole`, and
    /// says whether it is there: where not, the store is still to be written.
    pub fn written_ahead(&self) -> bool {
        let made = self.writing.take().and_then(|w| w.join().ok()?.ok());
        self.ahead.set(self.ahead.get() || made == Some(true));
        made.is_some()
    }

    /// Module `m`'s interface, and its declarations, worked out the first time they are asked
    /// for.
    fn interface(
        &self,
        ws: &Workspace,
        map: &SourceMap,
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        m: ModuleId,
    ) -> Hashed {
        *self.interfaces.borrow_mut().entry(m).or_insert_with(|| interface(ws, map, files, m))
    }

    /// What `DZ_INCREMENTAL=verify` found placing only some modules decided differently from
    /// placing them all, if anything.
    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    /// Which modules this build places (T-0291): the ones whose sources changed since their
    /// record, or `None` for every module. Every module's declarations must be as its record
    /// says, so the program's declarations, and the ids they are numbered by, are the last
    /// build's: a record's answers name functions by those ids. Only where an item is may
    /// differ, which moves no id and decides nothing placement does (T-0650): a line added
    /// above a generic. The modules that follow a changed interface ([`Records::following`])
    /// are placed too, since [`Records::select`] lowers them again, and a module lowered must
    /// have been placed. A function of a module not placed builds whole as its record says.
    pub fn plan(&self, c: &dz_driver::Planning<'_>) -> Option<dz_driver::Plan> {
        let (ws, map, files) = (c.ws, c.map, c.files);
        if self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return None;
        }
        let mut modules = HashSet::new();
        for m in ws.modules() {
            let record = self.record(m)?;
            if record.interface.declared != self.interface(ws, map, files, m.id).declared {
                return None;
            }
            if m.foreign.is_none() && record.source != self.source_hash(ws, map, files, m.id) {
                modules.insert(m.id);
            }
        }
        modules.extend(self.following(ws, map, files));
        let mut whole = HashSet::new();
        for m in ws.modules().filter(|m| m.foreign.is_none() && !modules.contains(&m.id)) {
            whole.extend(self.by_name[&*name_of(m)].whole.iter().cloned());
        }
        Some(dz_driver::Plan { modules, whole })
    }

    /// The modules whose C an interface's change reaches (T-0198, T-0650), worked out once
    /// for planning and choosing: every module above one whose declarations changed, or
    /// where a piece is that may reach any module's C (a macro, a `#if` among a type's
    /// members); and where only the lines of what is computed by an instance moved (a
    /// generic item, a trait, a default, a constant), the modules whose own functions,
    /// in the last build's pieces, reach that module's instances (`dz_c::Pieces::cites`): the
    /// pieces kept for them were written with those lines. With no pieces to read, every
    /// module above. A module with no record is not here: it is changed.
    fn following(
        &self,
        ws: &Workspace,
        map: &SourceMap,
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
    ) -> HashSet<ModuleId> {
        if let Some(known) = &*self.following.borrow() {
            return known.clone();
        }
        let mut reached = HashSet::new();
        let mut moved = HashSet::new();
        for m in ws.modules() {
            let Some(record) = self.record(m) else { continue };
            let now = self.interface(ws, map, files, m.id);
            if record.interface.positioned != now.positioned {
                reached.insert(m.id);
            } else if record.interface.copied != now.copied {
                moved.insert(m.id);
            }
        }
        let modules: Vec<&dz_project::Module> =
            ws.modules().filter(|m| m.foreign.is_none()).collect();
        let mut out: HashSet<ModuleId> = HashSet::new();
        if !moved.is_empty() {
            match self.store() {
                Some(pieces) => {
                    let stem = |m: &dz_project::Module| dz_c::module_stem(&m.name);
                    let moved: HashSet<String> =
                        moved.iter().map(|m| stem(ws.module(*m))).collect();
                    let citing = pieces.citing(&moved);
                    out.extend(modules.iter().filter(|m| citing.contains(&*stem(m))).map(|m| m.id));
                    *self.stored.borrow_mut() = Some(pieces);
                }
                None => reached.extend(moved),
            }
        }
        for m in &modules {
            if m.deps.iter().any(|d| depends_on_any(ws, d.module, &reached)) {
                out.insert(m.id);
            }
        }
        *self.following.borrow_mut() = Some(out.clone());
        out
    }

    /// The store of every piece the last build's files were put together from (T-0349), in
    /// two parts: those it lowered, and the rest, which a build that puts only its texts into
    /// the files leaves as they were (T-0424).
    fn store_path(&self) -> PathBuf {
        self.dir.join("pieces")
    }

    fn lowered_path(&self) -> PathBuf {
        self.dir.join("pieces.lowered")
    }

    /// Where the last build put the pieces it lowered in its files (`dz_c::Layout`).
    fn layout_path(&self) -> PathBuf {
        self.dir.join("layout")
    }

    /// The modules whose ownership, instances and C this build must work out again, or
    /// `None` for every module: those an edit can affect, or, where that is every module, all
    /// but `std` when the cache has its pieces (T-1578).
    pub fn select(&self, c: &dz_driver::Checked<'_>) -> Option<HashSet<ModuleId>> {
        self.std.forget();
        let affected = self.affected(c);
        if let Some(chosen) = &affected {
            self.keep_ahead(c.ws, chosen);
        }
        // With only some modules placed, `None` places them all, and this is asked again.
        if affected.is_some() || c.placed.is_some() || !self.std.find(c) {
            return affected;
        }
        let own = c.ws.modules().filter(|m| m.foreign.is_none() && m.id != c.ws.prelude);
        Some(own.map(|m| m.id).collect())
    }

    /// Whether this build lowers every module but `std`, whose pieces are the cache's.
    pub fn keeps_only_std(&self) -> bool {
        self.std.found()
    }

    /// The modules an edit can affect, or `None` for every module.
    fn affected(&self, c: &dz_driver::Checked<'_>) -> Option<HashSet<ModuleId>> {
        let (ws, map, files) = (c.ws, c.map, c.files);
        self.forget_facts();
        if self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return None;
        }
        let facts = Facts::of(c.files, c.res, c.hir, c.table, c.placements);
        if let Some(placed) = c.placed {
            // Only some modules were placed: the others would be placed as they were only if
            // what they read of the placed ones, and of the whole program, is as it was.
            let answers = Answers::of(c.files, c.res, c.hir, c.table, c.placements, placed);
            let same = placed.iter().all(|m| {
                let record = self.record(ws.module(*m));
                record.is_some_and(|r| r.answers == answers.of_module(*m))
            }) && self.by_name.values().all(|r| r.shared == answers.shared);
            if !same {
                return None;
            }
            if self.verify {
                self.verify_placed(c, placed, &facts);
            }
        }
        let mut changed: HashSet<ModuleId> = HashSet::new();
        for m in ws.modules() {
            let Some(record) = self.record(m) else {
                changed.insert(m.id);
                continue;
            };
            // A foreign module has no pieces; every other one's are in the store.
            let pieces_hold = m.foreign.is_some()
                || (self.store_path().is_file() && self.lowered_path().is_file());
            // A module not placed was placed as it was last time.
            let placed = c.placed.is_none_or(|p| p.contains(&m.id));
            if record.source != self.source_hash(ws, map, files, m.id)
                || !pieces_hold
                || (placed && record.placement != facts.placement_of(m.id))
                || record.templates != facts.templates
                || record.guards != facts.guards_of(m.id)
            {
                changed.insert(m.id);
            }
        }
        // A module is affected when it changed, or an interface's change reaches its C.
        // `std` is one like any other.
        let mut affected = self.following(ws, map, files);
        affected.extend(changed.into_iter().filter(|m| ws.module(*m).foreign.is_none()));
        let all = ws.modules().filter(|m| m.foreign.is_none()).count();
        *self.facts.borrow_mut() = Some(facts);
        (affected.len() < all).then_some(affected)
    }

    /// What choosing the modules read is not of the placements they were lowered with.
    pub fn forget_facts(&self) {
        self.facts.take();
    }

    fn source_hash(
        &self,
        ws: &Workspace,
        map: &SourceMap,
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        m: ModuleId,
    ) -> u64 {
        *self.sources.borrow_mut().entry(m).or_insert_with(|| source_hash(ws, map, files, m))
    }

    /// `DZ_INCREMENTAL=verify` (T-0291): every body placed as well, and each module not
    /// placed must come out as its record says, each placed one as this build placed it.
    fn verify_placed(&self, c: &dz_driver::Checked<'_>, placed: &HashSet<ModuleId>, facts: &Facts) {
        let all = dz_flow::placement::place(c.hir, c.table, c.res);
        let full = Facts::of(c.files, c.res, c.hir, c.table, &all);
        let modules: HashSet<ModuleId> =
            c.ws.modules().filter(|m| m.foreign.is_none()).map(|m| m.id).collect();
        let answers = Answers::of(c.files, c.res, c.hir, c.table, &all, &modules);
        let mut differ = Vec::new();
        if full.templates != facts.templates {
            differ.push("the generic bodies".to_owned());
        }
        for m in c.ws.modules().filter(|m| m.foreign.is_none()) {
            let Some(record) = self.record(m) else { continue };
            let same = if placed.contains(&m.id) {
                full.placement_of(m.id) == facts.placement_of(m.id)
            } else {
                full.placement_of(m.id) == record.placement
                    && answers.of_module(m.id) == record.answers
                    && answers.whole(m.id) == record.whole.as_slice()
            };
            if !same {
                differ.push(format!("module `{}`", m.name));
            }
        }
        if !differ.is_empty() {
            *self.failure.borrow_mut() = Some(format!(
                "error: DZ_INCREMENTAL=verify: placing only the modules an edit reached decided differently from placing every body, for {}",
                differ.join(", ")
            ));
        }
    }

    /// The ownership warnings the kept modules' last build printed, to print again.
    pub fn kept_warnings(&self, ws: &Workspace, selection: Option<&HashSet<ModuleId>>) -> String {
        let Some(selection) = selection else { return String::new() };
        ws.modules()
            .filter(|m| m.foreign.is_none() && m.id != ws.prelude && !selection.contains(&m.id))
            .filter_map(|m| self.record(m))
            .map(|r| r.warnings.as_str())
            .collect()
    }

    /// Record what this build did, once it has succeeded (T-0349): every piece the files
    /// were put together from, in one store beside the records, then each module lowered, and
    /// every imported header's declarations. `placements` is what the modules lowered were
    /// placed with, and `placed` the modules whose bodies it placed, when not all were.
    ///
    /// A build that placed every body records every module, those not lowered too, with
    /// their facts and warnings as they were: a record's answers name functions by this
    /// build's ids, which are the next build's only while every record is this build's
    /// (T-0291, [`Records::plan`]).
    pub fn write(
        &self,
        analysis: &crate::build::Analysis,
        placements: &dz_flow::placement::Placements,
        placed: Option<&HashSet<ModuleId>>,
        (store, layout): (&dz_c::Store, Option<&dz_c::Layout>),
        lowered: &[(ModuleId, u64)],
        reflects: bool,
    ) -> Option<()> {
        let ws = analysis.ws.as_ref()?;
        let (res, hir, table) =
            (analysis.resolution.as_ref()?, analysis.hir.as_ref()?, analysis.table.as_ref()?);
        let facts = (self.facts.take())
            .unwrap_or_else(|| Facts::of(&analysis.files, res, hir, table, placements));
        let mut written: HashMap<ModuleId, Option<u64>> =
            lowered.iter().map(|(m, f)| (*m, Some(*f))).collect();
        if placed.is_none() {
            for m in ws.modules().filter(|m| m.foreign.is_none()) {
                written.entry(m.id).or_insert(None);
            }
        }
        let answered: HashSet<ModuleId> = written.keys().copied().collect();
        let answers = Answers::of(&analysis.files, res, hir, table, placements, &answered);
        std::fs::create_dir_all(&self.dir).ok()?;
        let mut records = Vec::new();
        for m in ws.modules().filter(|m| m.foreign.is_some()) {
            let text = self.head(analysis, &facts, &answers, m.id, false);
            records.push(self.finish(analysis, m.id, text)?);
        }
        for (m, c_facts) in written {
            // A module not lowered keeps the facts its last lowering gave, or `std`'s in the
            // cache.
            let c_facts = match c_facts.or(self.std.facts().filter(|_| m == ws.prelude)) {
                Some(f) => f,
                None => match self.record(ws.module(m)) {
                    Some(r) => r.facts,
                    None => continue,
                },
            };
            let mut text = self.head(analysis, &facts, &answers, m, reflects);
            text.push_str(&format!("facts {c_facts:016x}\n"));
            records.push(self.finish(analysis, m, text)?);
        }
        // Most say what they did, and are left (T-1616).
        records
            .retain(|(path, text)| std::fs::read(path).map_or(true, |old| old != text.as_bytes()));
        // The records of the modules whose pieces are about to change go before the store does.
        // A build stopped in between would leave the new pieces under the old records, and an
        // edit undone then finds its module unchanged and takes the edit's C (T-0850).
        for (path, _) in &records {
            let _ = std::fs::remove_file(path);
        }
        // The layout goes first and comes back last: one beside a store it does not describe
        // would be taken for it.
        let _ = std::fs::remove_file(self.layout_path());
        // One not read to its end would hold it open.
        let _ = self.reading.take().map(|r| r.join());
        let _ = self.keeping.take().map(|k| k.thread.join());
        // Nor is the store, of two files, ever a new one beside an old: without both there is none.
        if self.ahead.get() || store.rest.is_some() {
            let _ = std::fs::remove_file(self.lowered_path());
        }
        if self.ahead.take() {
            let (new, path) = (crate::shared::temp_of(&self.store_path()), self.store_path());
            crate::shared::rename(&new, &path).ok()?;
        }
        if let Some(rest) = &store.rest {
            crate::shared::write(&self.store_path(), rest.to_text().as_bytes()).ok()?;
        }
        crate::shared::write(&self.lowered_path(), store.lowered.to_text().as_bytes()).ok()?;
        if let Some(layout) = layout {
            crate::shared::write(&self.layout_path(), layout.to_text().as_bytes()).ok()?;
        }
        self.keep_std(ws, store, lowered);
        for (path, text) in &records {
            crate::shared::replace(path, text.as_bytes()).ok()?;
        }
        Some(())
    }

    /// Leaves `std`'s pieces for the next program, once a build that lowered them has
    /// succeeded (T-1578).
    pub fn keep_std(&self, ws: &Workspace, store: &dz_c::Store, lowered: &[(ModuleId, u64)]) {
        if let Some((_, facts)) = lowered.iter().find(|(m, _)| *m == ws.prelude) {
            self.std.keep(ws, store, *facts);
        }
    }

    /// What every record begins with: what the module is made from.
    fn head(
        &self,
        analysis: &crate::build::Analysis,
        facts: &Facts,
        answers: &Answers,
        m: ModuleId,
        reflects: bool,
    ) -> String {
        let (ws, map, files) =
            (analysis.ws.as_ref().expect("a workspace"), &analysis.map, &analysis.files);
        let mut text = format!("{FORMAT}\nname {}\n", name_of(ws.module(m)));
        text.push_str(&format!("source {:016x}\n", self.source_hash(ws, map, files, m)));
        let interface = self.interface(ws, map, files, m);
        text.push_str(&format!("declared {:016x}\n", interface.declared));
        text.push_str(&format!("positioned {:016x}\n", interface.positioned));
        text.push_str(&format!("copied {:016x}\n", interface.copied));
        text.push_str(&format!("placement {:016x}\n", facts.placement_of(m)));
        text.push_str(&format!("templates {:016x}\n", facts.templates));
        text.push_str(&format!("guards {:016x}\n", facts.guards_of(m)));
        text.push_str(&format!("answers {:016x}\n", answers.of_module(m)));
        text.push_str(&format!("shared {:016x}\n", answers.shared));
        for owner in answers.whole(m) {
            text.push_str(&format!("whole {owner}\n"));
        }
        text.push_str(&format!("reflects {reflects}\n"));
        text
    }

    /// Ends a record with the module's ownership warnings: where it goes, and its text.
    fn finish(
        &self,
        analysis: &crate::build::Analysis,
        m: ModuleId,
        mut text: String,
    ) -> Option<(PathBuf, String)> {
        let ws = analysis.ws.as_ref()?;
        let name = &*name_of(ws.module(m));
        text.push_str("warnings\n");
        // A module emitted again only because its instance bodies changed hands, or what its
        // callees' C says of them did, was not checked again: what it warned about is what it
        // warned about before.
        let checked = analysis.finished.as_ref().is_none_or(|f| f.contains(&m));
        if checked {
            let own: HashSet<dz_span::FileId> =
                analysis.files.get(&m).into_iter().flatten().map(|f| f.file).collect();
            let mut warnings = dz_diag::Diagnostics::new();
            for d in analysis.flow_diags.iter() {
                if d.labels.first().is_some_and(|l| own.contains(&l.file)) {
                    warnings.push(d.clone());
                }
            }
            if !warnings.is_empty() {
                text.push_str(&dz_diag::render_to_string(&analysis.map, &warnings));
            }
        } else if let Some(old) = self.by_name.get(name) {
            text.push_str(&old.warnings);
        }
        Some((self.record_path(name), text))
    }

    fn record(&self, m: &dz_project::Module) -> Option<&Record> {
        self.by_name.get(&*name_of(m))
    }

    fn record_path(&self, module: &str) -> PathBuf {
        self.dir.join(format!("{:016x}.rec", fnv1a(module.as_bytes())))
    }

    /// Every piece the last C build's files were put together from; `None` if it cannot be
    /// read, and the whole program must be lowered. Read once: [`Records::following`] may
    /// have read it already.
    pub fn store(&self) -> Option<dz_c::Pieces> {
        if let Some(read) = self.stored.borrow_mut().take() {
            return Some(read);
        }
        if self.keeps_only_std() {
            return self.std.take();
        }
        if let Some(pieces) = self.remembered() {
            return Some(pieces);
        }
        if let Some(read) = self.reading.take().and_then(|r| r.join().ok()) {
            return read;
        }
        read_store(&self.store_path(), &self.lowered_path())
    }

    /// Keeps `store`, which this build has written, in memory for the next.
    pub fn remember(&self, store: dz_c::Store) {
        let made = store.rest.zip(self.stamps()).map(|(rest, files)| Remembered {
            path: self.store_path(),
            files,
            pieces: rest.overlaid(store.lowered),
        });
        *REMEMBERED.lock().unwrap_or_else(|e| e.into_inner()) = made;
    }

    /// The store as [`Records::remember`] has it, given once.
    fn remembered(&self) -> Option<dz_c::Pieces> {
        let made = REMEMBERED.lock().unwrap_or_else(|e| e.into_inner()).take()?;
        (made.path == self.store_path() && Some(made.files) == self.stamps()).then_some(made.pieces)
    }

    /// The size and time of the store's two files.
    fn stamps(&self) -> Option<[(u64, SystemTime); 2]> {
        let of = |path: PathBuf| {
            let meta = std::fs::metadata(path).ok()?;
            Some((meta.len(), meta.modified().ok()?))
        };
        Some([of(self.store_path())?, of(self.lowered_path())?])
    }

    /// What the store keeps of the modules not in `lowered` for the runtime to be told of, in a
    /// program whose code can be swapped (`dz_c`'s `notes.rs`). With `only_kept` the store is no more than
    /// what is kept from then on, so that it is walked once; not for a build that writes C, which
    /// compares what it lowers with what the last one did.
    pub fn kept_hot(
        &self,
        lowered: &HashSet<&str>,
        only_kept: bool,
    ) -> Option<BTreeMap<String, String>> {
        let (store, hot);
        if only_kept {
            // One asked for again is of more modules, whose kept pieces are among those of fewer.
            store = self.kept(lowered)?;
            hot = store.hot.clone();
        } else {
            store = self.store()?;
            hot = store.kept_hot(lowered);
        }
        *self.stored.borrow_mut() = Some(store);
        self.only_kept.set(only_kept);
        Some(hot)
    }

    /// Whether [`Records::store`] is only what is kept of the modules not lowered.
    #[cfg_attr(not(all(feature = "cranelift", not(target_family = "wasm"))), allow(dead_code))]
    pub fn only_kept(&self) -> bool {
        self.only_kept.get()
    }

    /// The pieces the last build lowered, which a splice compares this build's with.
    pub fn lowered_store(&self) -> Option<dz_c::Pieces> {
        read_pieces(&self.lowered_path())
    }

    /// Where the last build put the pieces it lowered, if it could say. Not asked of a build
    /// that lowers all but `std`, whose files are put together whole.
    pub fn layout(&self) -> Option<dz_c::Layout> {
        if self.keeps_only_std() {
            return None;
        }
        dz_c::Layout::from_text(&std::fs::read_to_string(self.layout_path()).ok()?)
    }

    /// The kept modules that must be lowered too, as what their callees' C says of them
    /// changed (`dz_c::Emitted::facts`): each above a lowered module whose facts differ from
    /// its record's.
    pub fn facts_changed(
        &self,
        ws: &Workspace,
        lowered: &HashSet<ModuleId>,
        facts: &[(ModuleId, u64)],
    ) -> HashSet<ModuleId> {
        let changed: HashSet<ModuleId> = facts
            .iter()
            .filter(|(m, f)| self.record(ws.module(*m)).is_none_or(|r| r.facts != *f))
            .map(|(m, _)| *m)
            .collect();
        ws.modules()
            .filter(|m| m.foreign.is_none() && !lowered.contains(&m.id))
            .filter(|m| m.deps.iter().any(|d| depends_on_any(ws, d.module, &changed)))
            .map(|m| m.id)
            .collect()
    }
}

impl dz_driver::Selector for Records {
    fn plan(&self, c: &dz_driver::Planning<'_>) -> Option<dz_driver::Plan> {
        Records::plan(self, c)
    }

    fn select(&self, c: &dz_driver::Checked<'_>) -> Option<HashSet<ModuleId>> {
        Records::select(self, c)
    }
}

/// A module's record, and its name.
fn parse(text: &str) -> Option<(String, Record)> {
    let (head, warnings) = text.split_once("\nwarnings\n")?;
    let mut lines = head.lines();
    if lines.next()? != FORMAT {
        return None;
    }
    let name = lines.next()?.strip_prefix("name ")?.to_owned();
    let mut r = Record { warnings: warnings.to_owned(), ..Record::default() };
    for line in lines {
        let (kind, rest) = line.split_once(' ')?;
        match kind {
            "source" => r.source = u64::from_str_radix(rest, 16).ok()?,
            "declared" => r.interface.declared = u64::from_str_radix(rest, 16).ok()?,
            "positioned" => r.interface.positioned = u64::from_str_radix(rest, 16).ok()?,
            "copied" => r.interface.copied = u64::from_str_radix(rest, 16).ok()?,
            "placement" => r.placement = u64::from_str_radix(rest, 16).ok()?,
            "templates" => r.templates = u64::from_str_radix(rest, 16).ok()?,
            "guards" => r.guards = u64::from_str_radix(rest, 16).ok()?,
            "answers" => r.answers = u64::from_str_radix(rest, 16).ok()?,
            "shared" => r.shared = u64::from_str_radix(rest, 16).ok()?,
            "whole" => r.whole.push(rest.to_owned()),
            "reflects" => r.reflects = rest == "true",
            "facts" => r.facts = u64::from_str_radix(rest, 16).ok()?,
            _ => return None,
        }
    }
    Some((name, r))
}

/// What a module's C is made from that is its own: its manifest and the text of each of
/// its sources, or for an imported header, what libclang declared.
fn source_hash(
    ws: &Workspace,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    m: ModuleId,
) -> u64 {
    let module = ws.module(m);
    let mut all = Vec::new();
    if let Some(foreign) = &module.foreign {
        all.extend_from_slice(format!("{:?}\n{:?}", foreign.header, foreign.trust).as_bytes());
        return fnv1a(&all);
    }
    // The root's manifest has the settings of the whole build, which every module's C++ is
    // written for: `optimize` (a debug build keeps instances' `#[inline]` bodies out of
    // headers), `cpp_standard`, and `std`'s `#if`s (`TRACK_MEMORY`, `check_trusted`). So an
    // edit to it emits every module again rather than keep files written for other settings.
    let root = (m != ws.root).then(|| ws.module(ws.root).manifest);
    for id in std::iter::once(module.manifest)
        .chain(root)
        .chain(files.get(&m).into_iter().flatten().map(|f| f.file))
    {
        let file = map.get(id);
        all.extend_from_slice(file.path().to_string_lossy().as_bytes());
        all.push(0);
        all.extend_from_slice(file.text().as_bytes());
        all.push(0);
        // A file its `#load`s read is a source of the module too (spec §12.7).
        for l in map.loaded_by(id) {
            all.extend_from_slice(l.path.to_string_lossy().as_bytes());
            all.push(0);
            all.extend_from_slice(l.bytes.as_deref().unwrap_or_default());
            all.push(0);
        }
    }
    fnv1a(&all)
}

/// What other bodies' placement reads of each module's bodies, and of the whole program
/// (`dz_flow::release::answers`, `shared_answers`), hashed (T-0291).
struct Answers {
    by_module: HashMap<ModuleId, (u64, Vec<String>)>,
    shared: u64,
}

impl Answers {
    /// The answers of `modules`' bodies, generic ones aside, which are `shared`'s.
    fn of(
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        res: &dz_resolve::Resolution,
        hir: &dz_hir::Hir,
        table: &dz_check::TypeTable,
        placements: &dz_flow::placement::Placements,
        modules: &HashSet<ModuleId>,
    ) -> Answers {
        let module_of: HashMap<dz_span::FileId, ModuleId> =
            files.iter().flat_map(|(m, fs)| fs.iter().map(move |f| (f.file, *m))).collect();
        let mut bodies: HashMap<ModuleId, Vec<&dz_hir::Body>> = HashMap::new();
        let mut templates = Vec::new();
        for (_, body) in hir.bodies() {
            if dz_mono::is_template(table, &body.owner) {
                templates.push(body);
            } else if let Some(m) = module_of.get(&body.file).filter(|m| modules.contains(*m)) {
                bodies.entry(*m).or_default().push(body);
            }
        }
        let lines = |of: &[&dz_hir::Body]| -> Vec<String> {
            dz_flow::release::answers(hir, table, res, placements, of)
        };
        let by_module = bodies
            .iter()
            .map(|(m, of)| {
                let mut whole: Vec<String> = of
                    .iter()
                    .filter(|b| placements.whole().contains(&b.owner))
                    .map(|b| format!("{:?}", b.owner))
                    .collect();
                whole.sort();
                (*m, (fnv1a(lines(of).join("\n").as_bytes()), whole))
            })
            .collect();
        let mut shared = dz_flow::release::shared_answers(hir, table, res, placements);
        shared.extend(lines(&templates));
        Answers { by_module, shared: fnv1a(shared.join("\n").as_bytes()) }
    }

    /// The hash of module `m`'s answers.
    fn of_module(&self, m: ModuleId) -> u64 {
        self.by_module.get(&m).map_or(0, |(h, _)| *h)
    }

    /// The functions of module `m` that build their result whole.
    fn whole(&self, m: ModuleId) -> &[String] {
        self.by_module.get(&m).map_or(&[], |(_, w)| w.as_slice())
    }
}

/// What placement decided, by module, and for every generic body; and what makes up each
/// module's interface.
struct Facts {
    placement: HashMap<ModuleId, u64>,
    /// What the guards of each module are left out by in other modules (T-1365).
    guards: HashMap<ModuleId, u64>,
    templates: u64,
}

impl Facts {
    fn of(
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        res: &dz_resolve::Resolution,
        hir: &dz_hir::Hir,
        table: &dz_check::TypeTable,
        placements: &dz_flow::placement::Placements,
    ) -> Facts {
        let module_of: HashMap<dz_span::FileId, ModuleId> =
            files.iter().flat_map(|(m, fs)| fs.iter().map(move |f| (f.file, *m))).collect();
        let mut by_module: HashMap<ModuleId, Vec<u8>> = HashMap::new();
        let mut templates = Vec::new();
        // A guard on an `Rc` is left out of the C by what the bodies it calls do (T-1365).
        let mut guards: HashMap<ModuleId, Vec<u8>> = HashMap::new();
        let handles = dz_flow::rc_writes::RcWrites::of_handles(hir, table, res);
        for (_, body) in hir.bodies() {
            let placed = placements.body(&body.owner).map(|p| p.fingerprint()).unwrap_or_default();
            let answers = handles.answers(table, res, body);
            // A generic body's placement is what every instance of it is emitted with, in
            // whichever module uses it.
            let into = if dz_mono::is_template(table, &body.owner) {
                templates.extend_from_slice(answers.as_bytes());
                &mut templates
            } else {
                match module_of.get(&body.file) {
                    Some(m) => {
                        guards.entry(*m).or_default().extend_from_slice(answers.as_bytes());
                        by_module.entry(*m).or_default()
                    }
                    None => continue,
                }
            };
            into.extend_from_slice(placed.as_bytes());
            into.push(0);
        }
        // Which methods of generic structs the program calls, which is which methods every
        // instance outside `std` has, in every header that holds one (T-0199). So, as with a
        // generic body's placement, a change redoes every module: the first call anywhere to
        // a method nothing called before, or the last call gone.
        templates.extend(dz_mono::called_methods(res, table, hir).fingerprint(res));
        // Which `Rc`s count with atomics, in every module holding an instance of one (spec
        // §22.4): a `parallel for` that reaches one more, or one fewer, redoes every module.
        templates.extend(dz_check::SharedCounts::of(table, hir).fingerprint(res));
        Facts {
            placement: by_module.into_iter().map(|(m, bytes)| (m, fnv1a(&bytes))).collect(),
            guards: guards.into_iter().map(|(m, bytes)| (m, fnv1a(&bytes))).collect(),
            templates: fnv1a(&templates),
        }
    }

    fn placement_of(&self, m: ModuleId) -> u64 {
        self.placement.get(&m).copied().unwrap_or(0)
    }

    fn guards_of(&self, m: ModuleId) -> u64 {
        self.guards.get(&m).copied().unwrap_or(0)
    }
}

/// A module's interface, in three hashes (T-0650): what it declares; that and where each
/// positioned piece is that may reach any module above it; and where each piece is whose
/// lines reach only the C of the modules that copy its bodies (`dz_c::Lowered::cites`).
#[derive(Clone, Copy, Default, PartialEq, Eq)]
struct Hashed {
    declared: u64,
    positioned: u64,
    copied: u64,
}

/// What of module `m` other modules' C can be made from (see the module's comment).
fn interface(
    ws: &Workspace,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    m: ModuleId,
) -> Hashed {
    let module = ws.module(m);
    if module.foreign.is_some() {
        let source = source_hash(ws, map, files, m);
        return Hashed { declared: source, positioned: source, copied: source };
    }
    let mut out = Interface {
        bytes: Vec::new(),
        lines: Vec::new(),
        copied: Vec::new(),
        file: map.get(module.manifest),
    };
    out.whole(dz_span::Span::new(0, out.file.text().len()), At::Nowhere);
    for pf in files.get(&m).into_iter().flatten() {
        out.file = map.get(pf.file);
        out.bytes.extend_from_slice(out.file.path().to_string_lossy().as_bytes());
        out.bytes.push(0);
        for import in &pf.ast.imports {
            out.whole(import.span, At::Nowhere);
        }
        for item in &pf.ast.items {
            out.item(item);
        }
    }
    let declared = fnv1a(&out.bytes);
    out.bytes.push(0xff);
    out.bytes.extend_from_slice(&out.lines);
    Hashed { declared, positioned: fnv1a(&out.bytes), copied: fnv1a(&out.copied) }
}

/// Whether where a piece of the interface is counts, and for which modules.
#[derive(Clone, Copy)]
enum At {
    Nowhere,
    /// Its line may reach the C of any module above: what is not known to reach it only
    /// through an instance, a macro or a `#if` among a type's members.
    Here,
    /// Its line reaches only the C of the modules whose functions reach the instances made
    /// of it (`dz_c::Pieces::cites`): a generic item or a trait, and a default argument, a
    /// field's default or a constant, a type's or not, each computed by a function of its own, an
    /// instance in its module's file, where it is not a literal.
    Copied,
}

/// A module's interface being written down, one piece of source text at a time.
struct Interface<'a> {
    bytes: Vec<u8>,
    /// The line of each piece at [`At::Here`], in order.
    lines: Vec<u8>,
    /// The line of each piece at [`At::Copied`], in order.
    copied: Vec<u8>,
    file: &'a dz_span::SourceFile,
}

impl Interface<'_> {
    /// The text at `span`, and where it is as `at` says: the line it starts on. A span that
    /// is not in the file, as an expansion's may not be, is written as its numbers, so
    /// anything about it that changes still counts.
    fn whole(&mut self, span: dz_span::Span, at: At) {
        match self.file.text().get(span.start as usize..span.end as usize) {
            Some(text) => self.bytes.extend_from_slice(text.as_bytes()),
            None => self.bytes.extend_from_slice(format!("{span:?}").as_bytes()),
        }
        self.bytes.push(0);
        self.at(span, at);
    }

    /// Where `span` is, as `at` says, and nothing of its text.
    fn at(&mut self, span: dz_span::Span, at: At) {
        let lines = match at {
            At::Nowhere => return,
            At::Here => &mut self.lines,
            At::Copied => &mut self.copied,
        };
        let line = self.file.line_index(span.start as usize);
        lines.extend_from_slice(format!("@{line}").as_bytes());
        lines.push(0);
    }

    fn item(&mut self, item: &dz_ast::Item) {
        use dz_ast::ItemKind;
        self.bytes.extend_from_slice(format!("{:?}", item.vis).as_bytes());
        for attr in &item.attrs {
            self.whole(attr.span, At::Nowhere);
        }
        match &item.kind {
            ItemKind::Fn(f) if f.generics.is_empty() && f.body.is_some() => {
                self.signature(item.span, f)
            }
            ItemKind::Struct(s) if s.generics.is_empty() => self.members(item.span, &s.members),
            ItemKind::Union(u) if u.generics.is_empty() => {
                self.members(item.span, &u.methods);
                // A default written for a payload is a function too; what its type starts as is none.
                let fields = u.variants.iter().flat_map(|v| &v.fields);
                for field in fields.filter(|f| f.default.is_some()) {
                    self.at(field.span, At::Copied);
                }
            }
            ItemKind::Impl(i) if i.generics.is_empty() => self.members(item.span, &i.items),
            ItemKind::Enum(_) | ItemKind::Static(_) => self.whole(item.span, At::Nowhere),
            // Its value is a function in the C of whatever module uses it (T-1554).
            ItemKind::Const(_) => self.whole(item.span, At::Copied),
            // Generic items and traits, whose bodies other modules instantiate or inherit,
            // and macros: all of it, where it is.
            kind => {
                let at = if copied_only(kind) { At::Copied } else { At::Here };
                self.whole(item.span, at)
            }
        }
    }

    /// A function whose body only its own module's C holds: everything before the body.
    /// A default argument is evaluated where the function is called, so with one, where it
    /// is counts too.
    fn signature(&mut self, outer: dz_span::Span, f: &dz_ast::FnDecl) {
        let Some(body) = &f.body else { return self.whole(outer, At::Here) };
        if body.span.start < outer.start || body.span.start > outer.end {
            return self.whole(outer, At::Here);
        }
        let defaults = f.params.iter().any(|p| p.default.is_some());
        let at = if defaults { At::Copied } else { At::Nowhere };
        self.whole(dz_span::Span::new(outer.start as usize, body.span.start as usize), at);
    }

    /// What a field starts as is made for whatever builds its struct, by a function with the field's
    /// line: its default, or what its type starts as, which is no function for a type of the
    /// language's own (T-1648).
    fn made_at(&self, field: &dz_ast::Field) -> At {
        let span = field.ty.span;
        let ty = self.file.text().get(span.start as usize..span.end as usize).unwrap_or_default();
        let own = dz_resolve::BUILTIN_TYPES.contains(&ty) && ty.starts_with(char::is_lowercase);
        let plain = own || ty.starts_with(['&', '^']);
        if field.default.is_none() && plain {
            At::Nowhere
        } else {
            At::Copied
        }
    }

    /// A struct, union or implementation that is not generic: what is around its members,
    /// and each member.
    fn members(&mut self, outer: dz_span::Span, members: &[dz_ast::Member]) {
        use dz_ast::MemberKind;
        let mut cursor = outer.start;
        // A method copied into a struct from an `impl World { … }` block is counted with the
        // block, in its own file (spec §7.3, D-0139).
        for m in members.iter().filter(|m| m.file.is_none()) {
            if m.span.start < cursor || m.span.end > outer.end {
                return self.whole(outer, At::Here);
            }
            self.whole(dz_span::Span::new(cursor as usize, m.span.start as usize), At::Nowhere);
            cursor = m.span.end;
            for attr in &m.attrs {
                self.whole(attr.span, At::Nowhere);
            }
            self.bytes.extend_from_slice(format!("{:?}", m.vis).as_bytes());
            match &m.kind {
                MemberKind::Fn(f) | MemberKind::Ctor(f) if f.generics.is_empty() => {
                    self.signature(m.span, f)
                }
                MemberKind::Field(field) => self.whole(m.span, self.made_at(field)),
                // A generic method, instantiated where it is called, and a constant.
                MemberKind::Fn(_) | MemberKind::Ctor(_) | MemberKind::Const(_) => {
                    self.whole(m.span, At::Copied)
                }
                _ => self.whole(m.span, At::Here),
            }
        }
        self.whole(dz_span::Span::new(cursor as usize, outer.end as usize), At::Nowhere);
    }
}

/// Whether an item's lines reach only the C of the modules whose functions reach its
/// instances (T-0650): a generic item, or a trait, with no `#if` among its members.
fn copied_only(kind: &dz_ast::ItemKind) -> bool {
    use dz_ast::{ItemKind, MemberKind};
    let members =
        |ms: &[dz_ast::Member]| ms.iter().all(|m| !matches!(m.kind, MemberKind::CfgIf(_)));
    match kind {
        ItemKind::Fn(f) => !f.generics.is_empty() && f.body.is_some(),
        ItemKind::Struct(s) => !s.generics.is_empty() && members(&s.members),
        ItemKind::Union(u) => !u.generics.is_empty() && members(&u.methods),
        ItemKind::Impl(i) => !i.generics.is_empty() && members(&i.items),
        ItemKind::Trait(t) => members(&t.items),
        _ => false,
    }
}

/// Whether `m`, or anything it depends on however indirectly, is in `changed`.
fn depends_on_any(ws: &Workspace, m: ModuleId, changed: &HashSet<ModuleId>) -> bool {
    let mut seen = HashSet::new();
    let mut pending = vec![m];
    while let Some(m) = pending.pop() {
        if !seen.insert(m) {
            continue;
        }
        if changed.contains(&m) {
            return true;
        }
        pending.extend(ws.module(m).deps.iter().map(|d| d.module));
    }
    false
}
