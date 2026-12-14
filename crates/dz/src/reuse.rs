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
//! what its bodies answer other bodies' placement, whether it read the type table, its
//! *facts*, and its ownership warnings.
//!
//! **Only the modules whose sources changed are placed** (T-0291), with every generic body,
//! while every module's interface is as its record says ([`Records::plan`]). Placing a body
//! reads of other bodies only a few answers (`dz_flow::release::answers`): whether a function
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
//! decided for its bodies changed, or what it was decided for any generic body; and when the
//! *interface* of any module it depends on, however indirectly, changed (T-0198). Everything
//! else keeps its pieces.
//!
//! **The interface** is what of a module other modules' C can be made from: its
//! declarations and signatures, constants, statics, macros, field defaults and default
//! arguments, and the whole of every generic item and trait, whose bodies are copied into
//! the modules that use them. The body of a plain function or method is not in it, so an
//! edit inside one leaves the modules above as they were, as a `.c` edit does in C. What a
//! body's placement depends on in its callees' bodies (whether a call keeps its argument,
//! whether a function builds its result whole) is caught by comparing every body's placement
//! instead. Where an item's position can reach another module's C (a generic's `#line`s, a
//! default's), its line is part of the interface too.
//!
//! **Facts** are a hash of what other modules' C reads of a lowered module beyond its
//! signatures (`dz_c::Emitted::facts`); when they change, the kept modules above it are
//! lowered too.
//!
//! **Reflection** numbers types in the order modules first name them, across the program, so
//! a program that reads the type table is lowered whole.
//!
//! `DZ_INCREMENTAL=0` turns this off. `DZ_INCREMENTAL=verify` also places every body, and
//! fails the build if a module not placed would have been placed differently, and lowers the
//! whole program and fails the build if any file differs from what was put together, which
//! is how the edit corpus (`crates/dz/tests/incremental.rs`) holds this to a clean build.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use dz_project::{ModuleId, Workspace};
use dz_resolve::ParsedFile;
use dz_span::SourceMap;

use crate::native::fnv1a;

const FORMAT: &str = "dz module record 2";

/// What one module's last build left.
#[derive(Default)]
struct Record {
    source: u64,
    interface: u64,
    /// What placement decided for the module's bodies, and for every generic body.
    placement: u64,
    templates: u64,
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

/// Every module's record, by module name.
pub struct Records {
    dir: PathBuf,
    by_name: HashMap<String, Record>,
    /// `DZ_INCREMENTAL=verify`: placing only some modules is checked against placing all.
    verify: bool,
    /// What verifying found placed differently, to fail the build with.
    failure: std::cell::RefCell<Option<String>>,
    /// Each module's interface this build, worked out once for planning, choosing and
    /// recording.
    interfaces: std::cell::RefCell<HashMap<ModuleId, u64>>,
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
    pub fn load(c_dir: &Path, key: &str) -> Records {
        let dir =
            c_dir.join("obj").join("dz").join(format!("modules-{:016x}", fnv1a(key.as_bytes())));
        let mut by_name = HashMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            if let Some((name, record)) = parse(&text) {
                by_name.insert(name, record);
            }
        }
        Records {
            dir,
            by_name,
            verify: mode() == Some(true),
            failure: Default::default(),
            interfaces: Default::default(),
        }
    }

    /// Module `m`'s interface, worked out the first time it is asked for.
    fn interface(
        &self,
        ws: &Workspace,
        map: &SourceMap,
        files: &HashMap<ModuleId, Vec<ParsedFile>>,
        m: ModuleId,
    ) -> u64 {
        *self.interfaces.borrow_mut().entry(m).or_insert_with(|| interface(ws, map, files, m))
    }

    /// What `DZ_INCREMENTAL=verify` found placing only some modules decided differently from
    /// placing them all, if anything.
    pub fn failure(&self) -> Option<String> {
        self.failure.borrow().clone()
    }

    /// Which modules this build places (T-0291): the ones whose sources changed since their
    /// record, or `None` for every module. Every module's interface must be as its record
    /// says, so the program's declarations, and the ids they are numbered by, are the last
    /// build's: a record's answers name functions by those ids. A function of a module not
    /// placed builds whole as its record says.
    pub fn plan(&self, c: &dz_driver::Planning<'_>) -> Option<dz_driver::Plan> {
        let (ws, map, files) = (c.ws, c.map, c.files);
        if self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return None;
        }
        let mut modules = HashSet::new();
        let mut whole = HashSet::new();
        for m in ws.modules() {
            let record = self.by_name.get(&m.name)?;
            if record.interface != self.interface(ws, map, files, m.id) {
                return None;
            }
            if m.foreign.is_some() {
                continue;
            }
            if record.source == source_hash(ws, map, files, m.id) {
                whole.extend(record.whole.iter().cloned());
            } else {
                modules.insert(m.id);
            }
        }
        Some(dz_driver::Plan { modules, whole })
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
    /// `None` for every module.
    pub fn select(&self, c: &dz_driver::Checked<'_>) -> Option<HashSet<ModuleId>> {
        let (ws, map, files) = (c.ws, c.map, c.files);
        if self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return None;
        }
        let facts = Facts::of(c.files, c.res, c.hir, c.table, c.placements);
        if let Some(placed) = c.placed {
            // Only some modules were placed: the others would be placed as they were only if
            // what they read of the placed ones, and of the whole program, is as it was.
            let answers = Answers::of(c.files, c.res, c.hir, c.table, c.placements, placed);
            let same = placed.iter().all(|m| {
                let record = self.by_name.get(&ws.module(*m).name);
                record.is_some_and(|r| r.answers == answers.of_module(*m))
            }) && self.by_name.values().all(|r| r.shared == answers.shared);
            if !same {
                return None;
            }
            if self.verify {
                self.verify_placed(c, placed, &facts);
                c.place_all.set(true);
            }
        }
        // The modules whose interface changed, which every module above them must follow.
        let mut reached: HashSet<ModuleId> = HashSet::new();
        let mut changed: HashSet<ModuleId> = HashSet::new();
        for m in ws.modules() {
            let Some(record) = self.by_name.get(&m.name) else {
                changed.insert(m.id);
                continue;
            };
            // A foreign module has no pieces; every other one's are in the store.
            let pieces_hold = m.foreign.is_some()
                || (self.store_path().is_file() && self.lowered_path().is_file());
            if record.interface != self.interface(ws, map, files, m.id) {
                reached.insert(m.id);
            }
            // A module not placed was placed as it was last time.
            let placed = c.placed.map_or(true, |p| p.contains(&m.id));
            if record.source != source_hash(ws, map, files, m.id)
                || !pieces_hold
                || (placed && record.placement != facts.placement_of(m.id))
                || record.templates != facts.templates
            {
                changed.insert(m.id);
            }
        }
        // A module is affected when it changed, or the interface of anything beneath it did.
        // `std` is one like any other.
        let mut affected = HashSet::new();
        for m in ws.modules().filter(|m| m.foreign.is_none()) {
            let beneath: Vec<ModuleId> = ws.module(m.id).deps.iter().map(|d| d.module).collect();
            if changed.contains(&m.id) || beneath.iter().any(|&d| depends_on_any(ws, d, &reached)) {
                affected.insert(m.id);
            }
        }
        let all = ws.modules().filter(|m| m.foreign.is_none()).count();
        (affected.len() < all).then_some(affected)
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
            let Some(record) = self.by_name.get(&m.name) else { continue };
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
            .filter_map(|m| self.by_name.get(&m.name))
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
        let facts = Facts::of(&analysis.files, res, hir, table, placements);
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
        // The layout goes first and comes back last: one beside a store it does not describe
        // would be taken for it.
        let _ = std::fs::remove_file(self.layout_path());
        if let Some(rest) = &store.rest {
            crate::shared::write(&self.store_path(), rest.to_text().as_bytes()).ok()?;
        }
        crate::shared::write(&self.lowered_path(), store.lowered.to_text().as_bytes()).ok()?;
        if let Some(layout) = layout {
            crate::shared::write(&self.layout_path(), layout.to_text().as_bytes()).ok()?;
        }
        for m in ws.modules().filter(|m| m.foreign.is_some()) {
            let text = self.head(analysis, &facts, &answers, m.id, false);
            self.finish(analysis, m.id, text)?;
        }
        for (m, c_facts) in written {
            // A module not lowered keeps the facts its last lowering gave.
            let c_facts = match c_facts {
                Some(f) => f,
                None => match self.by_name.get(&ws.module(m).name) {
                    Some(r) => r.facts,
                    None => continue,
                },
            };
            let mut text = self.head(analysis, &facts, &answers, m, reflects);
            text.push_str(&format!("facts {c_facts:016x}\n"));
            self.finish(analysis, m, text)?;
        }
        Some(())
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
        let mut text = format!("{FORMAT}\nname {}\n", ws.module(m).name);
        text.push_str(&format!("source {:016x}\n", source_hash(ws, map, files, m)));
        text.push_str(&format!("interface {:016x}\n", self.interface(ws, map, files, m)));
        text.push_str(&format!("placement {:016x}\n", facts.placement_of(m)));
        text.push_str(&format!("templates {:016x}\n", facts.templates));
        text.push_str(&format!("answers {:016x}\n", answers.of_module(m)));
        text.push_str(&format!("shared {:016x}\n", answers.shared));
        for owner in answers.whole(m) {
            text.push_str(&format!("whole {owner}\n"));
        }
        text.push_str(&format!("reflects {reflects}\n"));
        text
    }

    /// Ends a record with the module's ownership warnings, and writes it.
    fn finish(
        &self,
        analysis: &crate::build::Analysis,
        m: ModuleId,
        mut text: String,
    ) -> Option<()> {
        let ws = analysis.ws.as_ref()?;
        let name = &ws.module(m).name;
        text.push_str("warnings\n");
        // A module emitted again only because its instance bodies changed hands, or what its
        // callees' C says of them did, was not checked again: what it warned about is what it
        // warned about before.
        let checked = analysis.finished.as_ref().map_or(true, |f| f.contains(&m));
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
        let path = self.dir.join(format!("{:016x}.rec", fnv1a(name.as_bytes())));
        crate::shared::write(&path, text.as_bytes()).ok()
    }

    /// Every piece the last C build's files were put together from; `None` if it cannot be
    /// read, and the whole program must be lowered.
    pub fn store(&self) -> Option<dz_c::Pieces> {
        let rest = dz_c::Pieces::from_text(&std::fs::read_to_string(self.store_path()).ok()?)?;
        Some(rest.overlaid(self.lowered_store()?))
    }

    /// The pieces the last build lowered, which a splice compares this build's with.
    pub fn lowered_store(&self) -> Option<dz_c::Pieces> {
        dz_c::Pieces::from_text(&std::fs::read_to_string(self.lowered_path()).ok()?)
    }

    /// Where the last build put the pieces it lowered, if it could say.
    pub fn layout(&self) -> Option<dz_c::Layout> {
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
            .filter(|(m, f)| self.by_name.get(&ws.module(*m).name).map_or(true, |r| r.facts != *f))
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
            "interface" => r.interface = u64::from_str_radix(rest, 16).ok()?,
            "placement" => r.placement = u64::from_str_radix(rest, 16).ok()?,
            "templates" => r.templates = u64::from_str_radix(rest, 16).ok()?,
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
        for (_, body) in hir.bodies() {
            let placed = placements.body(&body.owner).map(|p| p.fingerprint()).unwrap_or_default();
            // A generic body's placement is what every instance of it is emitted with, in
            // whichever module uses it.
            let into = if dz_mono::is_template(table, &body.owner) {
                &mut templates
            } else {
                match module_of.get(&body.file) {
                    Some(m) => by_module.entry(*m).or_default(),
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
            templates: fnv1a(&templates),
        }
    }

    fn placement_of(&self, m: ModuleId) -> u64 {
        self.placement.get(&m).copied().unwrap_or(0)
    }
}

/// What of module `m` other modules' C can be made from (see the module's comment).
fn interface(
    ws: &Workspace,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    m: ModuleId,
) -> u64 {
    let module = ws.module(m);
    if module.foreign.is_some() {
        return source_hash(ws, map, files, m);
    }
    let mut out = Interface { bytes: Vec::new(), file: map.get(module.manifest) };
    out.whole(dz_span::Span::new(0, out.file.text().len()), false);
    for pf in files.get(&m).into_iter().flatten() {
        out.file = map.get(pf.file);
        out.bytes.extend_from_slice(out.file.path().to_string_lossy().as_bytes());
        out.bytes.push(0);
        for import in &pf.ast.imports {
            out.whole(import.span, false);
        }
        for item in &pf.ast.items {
            out.item(item);
        }
    }
    fnv1a(&out.bytes)
}

/// A module's interface being written down, one piece of source text at a time.
struct Interface<'a> {
    bytes: Vec<u8>,
    file: &'a dz_span::SourceFile,
}

impl Interface<'_> {
    /// The text at `span`, and with `positioned` the line it starts on. A span that is not
    /// in the file, as an expansion's may not be, is written as its numbers, so anything
    /// about it that changes still counts.
    fn whole(&mut self, span: dz_span::Span, positioned: bool) {
        match self.file.text().get(span.start as usize..span.end as usize) {
            Some(text) => self.bytes.extend_from_slice(text.as_bytes()),
            None => self.bytes.extend_from_slice(format!("{span:?}").as_bytes()),
        }
        if positioned {
            let line = self.file.line_index(span.start as usize);
            self.bytes.extend_from_slice(format!("@{line}").as_bytes());
        }
        self.bytes.push(0);
    }

    fn item(&mut self, item: &dz_ast::Item) {
        use dz_ast::ItemKind;
        self.bytes.extend_from_slice(format!("{:?}", item.vis).as_bytes());
        for attr in &item.attrs {
            self.whole(attr.span, false);
        }
        match &item.kind {
            ItemKind::Fn(f) if f.generics.is_empty() && f.body.is_some() => {
                self.signature(item.span, f)
            }
            ItemKind::Struct(s) if s.generics.is_empty() => self.members(item.span, &s.members),
            ItemKind::Union(u) if u.generics.is_empty() => self.members(item.span, &u.methods),
            ItemKind::Impl(i) if i.generics.is_empty() => self.members(item.span, &i.items),
            ItemKind::Enum(_) | ItemKind::Const(_) | ItemKind::Static(_) => {
                self.whole(item.span, false)
            }
            // Generic items and traits, whose bodies other modules instantiate or inherit,
            // and macros: all of it, where it is.
            _ => self.whole(item.span, true),
        }
    }

    /// A function whose body only its own module's C++ holds: everything before the body.
    /// A default argument is evaluated where the function is called, so with one, where it
    /// is counts too.
    fn signature(&mut self, outer: dz_span::Span, f: &dz_ast::FnDecl) {
        let Some(body) = &f.body else { return self.whole(outer, true) };
        if body.span.start < outer.start || body.span.start > outer.end {
            return self.whole(outer, true);
        }
        let defaults = f.params.iter().any(|p| p.default.is_some());
        self.whole(dz_span::Span::new(outer.start as usize, body.span.start as usize), defaults);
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
                return self.whole(outer, true);
            }
            self.whole(dz_span::Span::new(cursor as usize, m.span.start as usize), false);
            cursor = m.span.end;
            for attr in &m.attrs {
                self.whole(attr.span, false);
            }
            self.bytes.extend_from_slice(format!("{:?}", m.vis).as_bytes());
            match &m.kind {
                MemberKind::Fn(f) | MemberKind::Ctor(f) if f.generics.is_empty() => {
                    self.signature(m.span, f)
                }
                // A field's default is written into the C++ of whatever builds the struct.
                MemberKind::Field(field) => self.whole(m.span, field.default.is_some()),
                _ => self.whole(m.span, true),
            }
        }
        self.whole(dz_span::Span::new(cursor as usize, outer.end as usize), false);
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
