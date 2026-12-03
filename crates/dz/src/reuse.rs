//! An edit re-runs ownership, instantiation and emission only for the modules it can affect
//! (T-0197), stage 2a of the incremental build.
//!
//! The front end still reads the whole program every build: manifests, parsing, macros,
//! names, types, and placement, whose whole-program passes read every function's body. What
//! is left per module is checking its bodies for ownership, instantiating the generics it
//! uses, and writing its C++, which was 1.2 s of every build of a 100-module project. A
//! module none of whose inputs changed would come out the same, so its files in `build/cpp`
//! are kept as they are, and its ownership warnings are printed from its record.
//!
//! **A record per module**, in `build/obj/dz/modules-<key>/`, written after a build that
//! succeeded, under the same key as the build stamp (`fresh::key`): another `dz`, option or
//! setting starts with none. It holds a hash of the module's sources and manifest (an
//! imported header's declarations, for one of those), the files it wrote with their sizes
//! and times, the instance bodies it placed and which it defines, whether it read the type
//! table, and its ownership warnings.
//!
//! **A module is affected** when its own record is missing or differs, or one of its files
//! was changed or removed, or what placement decided for its bodies changed, or what it was
//! decided for any generic body; and when the *interface* of any module it depends on,
//! however indirectly, changed (T-0198). Everything else keeps its files.
//!
//! **The interface** is what of a module other modules' C++ can be made from: its
//! declarations and signatures, constants, statics, macros, field defaults and default
//! arguments, and the whole of every generic item and trait, whose bodies are copied into
//! the modules that use them. The body of a plain function or method is not in it, so an
//! edit inside one leaves the modules above as they were, as a `.cpp` edit does in C++.
//! What a body's placement depends on in its callees' bodies (whether a call keeps its
//! argument, whether a function builds its result whole) is caught by comparing every
//! body's placement instead. Where an item's position can reach another module's C++ (a
//! generic's `#line`s, a default's), its line is part of the interface too.
//!
//! **Instance bodies** are defined by the first module in order to need them (T-0185), so a
//! module emitted now can take over a body a kept module defined, or leave one to it. After
//! emitting, the owner of each body is worked out again from every module's needs, the
//! emitted ones' new and the kept ones' recorded; a kept module whose bodies changed hands is
//! emitted too. Needs do not depend on ownership, so that settles at once.
//!
//! **Reflection** numbers types in the order modules first name them, across the program, so
//! a program that reads the type table is emitted whole.
//!
//! **The C build** (T-0349) selects modules the same way, in `build/c/obj/dz/`, but keeps no
//! files: every file is put together again from pieces (`dz_c::Pieces`). The pieces of the
//! last build are one store beside the records, and the modules not lowered take theirs from
//! it. Each record of a lowered module also holds its *facts*, a hash of what other modules'
//! C reads of it beyond its signatures (`dz_c::Emitted::facts`); when they change, the kept
//! modules above it are lowered too.
//!
//! `DZ_INCREMENTAL=0` turns this off. `DZ_INCREMENTAL=verify` also emits the whole program
//! and fails the build if any file differs from what was kept and written, which is how the
//! edit corpus (`crates/dz/tests/incremental.rs`) holds this to a clean build.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use dz_project::{ModuleId, Workspace};
use dz_resolve::ParsedFile;
use dz_span::SourceMap;

use crate::native::{fnv1a, nanos};

const FORMAT: &str = "dz module record 1";

/// What one module's last build left.
#[derive(Default)]
struct Record {
    source: u64,
    interface: u64,
    /// What placement decided for the module's bodies, and for every generic body.
    placement: u64,
    templates: u64,
    /// Each file it wrote in `build/cpp`: name, size, time.
    outputs: Vec<(String, u64, u128)>,
    /// Each instance body it placed, by `_DEF` guard, and whether it defines it.
    claims: Vec<(String, bool)>,
    reflects: bool,
    /// `std`'s alone: the shared folder its files were compiled from (T-0182), which their
    /// contents name, so a build that keeps them must be told where it is.
    shared: Option<PathBuf>,
    /// The C build's: what its callers' C reads of it beyond its signatures (`dz_c::emit`).
    facts: u64,
    warnings: String,
}

/// Every module's record, by module name.
pub struct Records {
    dir: PathBuf,
    by_name: HashMap<String, Record>,
    /// The C build's records (T-0349): a module's files are put together again each build
    /// from the pieces its record holds, beside it, so there are no files of its own to keep.
    c: bool,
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
    /// The records of the last build with `key` under `build_root`; none if there are none.
    pub fn load(build_root: &Path, key: &str) -> Records {
        Records::load_for(build_root, key, false)
    }

    /// The C build's records under its `build/c` (T-0349).
    pub fn load_c(c_dir: &Path, key: &str) -> Records {
        Records::load_for(c_dir, key, true)
    }

    fn load_for(build_root: &Path, key: &str, c: bool) -> Records {
        let dir = build_root
            .join("obj")
            .join("dz")
            .join(format!("modules-{:016x}", fnv1a(key.as_bytes())));
        let mut by_name = HashMap::new();
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
            if let Some((name, record)) = parse(&text) {
                by_name.insert(name, record);
            }
        }
        Records { dir, by_name, c }
    }

    /// The C build's store of every piece its last files were put together from (T-0349).
    fn store_path(&self) -> PathBuf {
        self.dir.join("pieces")
    }

    /// The modules whose ownership, instances and C++ this build must work out again, or
    /// `None` for every module.
    pub fn select(&self, cpp_dir: &Path, c: &dz_driver::Checked<'_>) -> Option<HashSet<ModuleId>> {
        let (ws, map, files) = (c.ws, c.map, c.files);
        if self.by_name.is_empty() || self.by_name.values().any(|r| r.reflects) {
            return None;
        }
        let facts = Facts::of(c.files, c.res, c.hir, c.table, c.placements);
        // The modules whose interface changed, which every module above them must follow.
        let mut reached: HashSet<ModuleId> = HashSet::new();
        let mut changed: HashSet<ModuleId> = HashSet::new();
        for m in ws.modules() {
            let Some(record) = self.by_name.get(&m.name) else {
                changed.insert(m.id);
                continue;
            };
            let outputs_hold = record.outputs.iter().all(|(name, len, time)| {
                std::fs::metadata(cpp_dir.join(name)).is_ok_and(|meta| {
                    meta.len() == *len && meta.modified().ok().and_then(nanos) == Some(*time)
                })
            });
            // `std`'s files are compiled from the shared folder, which another build may have
            // pruned since (`shared::prune`): then they are emitted again, and it is made again.
            // The C build has no shared folder yet (T-0350), but the store of pieces beside the records.
            let shared_holds = if self.c {
                m.foreign.is_some() || self.store_path().is_file()
            } else {
                m.id != ws.prelude
                    || record.shared.as_ref().is_some_and(|dir| {
                        record.outputs.iter().all(|(name, len, _)| {
                            std::fs::metadata(dir.join("cpp").join(name))
                                .is_ok_and(|meta| meta.len() == *len)
                        })
                    })
            };
            if record.interface != facts.interface(ws, map, files, m.id) {
                reached.insert(m.id);
            }
            if record.source != source_hash(ws, map, files, m.id)
                || !outputs_hold
                || !shared_holds
                || record.placement != facts.placement_of(m.id)
                || record.templates != facts.templates
            {
                changed.insert(m.id);
            }
        }
        // A module is affected when it changed, or the interface of anything beneath it did.
        // `std` is one like any other: it was emitted in every build, since its files name
        // the shared folder, until the folder was kept in its record (T-0025). Unchanged, it
        // was 14 ms of a small program's 20 ms of emitting.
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

    /// The shared folder of `std`'s files when `selection` keeps them, as its last build
    /// recorded it.
    pub fn kept_shared(&self, ws: &Workspace, selection: &dz_cpp::Selection) -> Option<&Path> {
        if selection.modules.contains(&ws.prelude) {
            return None;
        }
        self.by_name.get(&ws.module(ws.prelude).name)?.shared.as_deref()
    }

    /// What `select`'s modules emit around: the instance bodies the kept modules define.
    pub fn selection(&self, ws: &Workspace, modules: &HashSet<ModuleId>) -> dz_cpp::Selection {
        let emit = modules.clone();
        let mut claimed = HashMap::new();
        for m in ws.modules().filter(|m| m.foreign.is_none() && !emit.contains(&m.id)) {
            if let Some(record) = self.by_name.get(&m.name) {
                for (guard, defines) in &record.claims {
                    if *defines {
                        claimed.insert(guard.clone(), m.id);
                    }
                }
            }
        }
        dz_cpp::Selection { modules: emit, claimed }
    }

    /// After emitting `selection`: the kept modules whose instance bodies changed hands, which
    /// must be emitted too. `None` when even the emitted ones disagree with the rule, or the
    /// program reads the type table: emit the whole program.
    pub fn reconcile(
        &self,
        ws: &Workspace,
        selection: &dz_cpp::Selection,
        claims: &HashMap<ModuleId, Vec<(String, bool)>>,
        reflects: &HashSet<ModuleId>,
    ) -> Option<HashSet<ModuleId>> {
        if !reflects.is_empty() {
            return None;
        }
        let modules: Vec<ModuleId> =
            ws.modules().filter(|m| m.foreign.is_none()).map(|m| m.id).collect();
        let claims_of = |m: ModuleId| -> Option<&Vec<(String, bool)>> {
            if selection.modules.contains(&m) {
                claims.get(&m)
            } else {
                self.by_name.get(&ws.module(m).name).map(|r| &r.claims)
            }
        };
        // Each body's owner: the first module in order that needs it.
        let mut owner: HashMap<&str, ModuleId> = HashMap::new();
        for &m in &modules {
            for (guard, _) in claims_of(m).into_iter().flatten() {
                owner.entry(guard.as_str()).or_insert(m);
            }
        }
        let mut extra = HashSet::new();
        for &m in &modules {
            let Some(placed) = claims_of(m) else { continue };
            let want: BTreeSet<&str> = placed
                .iter()
                .filter(|(g, _)| owner[g.as_str()] == m)
                .map(|(g, _)| g.as_str())
                .collect();
            let has: BTreeSet<&str> =
                placed.iter().filter(|(_, d)| *d).map(|(g, _)| g.as_str()).collect();
            if want != has {
                if selection.modules.contains(&m) {
                    return None;
                }
                extra.insert(m);
            }
        }
        Some(extra)
    }

    /// The files the kept modules wrote, which this build compiles as they are.
    pub fn kept_files(&self, ws: &Workspace, selection: &dz_cpp::Selection) -> Vec<String> {
        ws.modules()
            .filter(|m| m.foreign.is_none() && !selection.modules.contains(&m.id))
            .filter_map(|m| self.by_name.get(&m.name))
            .flat_map(|r| r.outputs.iter().map(|(name, _, _)| name.clone()))
            .collect()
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

    /// Record what this build did, once it has succeeded: every module emitted, and every
    /// imported header's declarations.
    pub fn write(
        &self,
        analysis: &crate::build::Analysis,
        out: &crate::build::BuildOutput,
    ) -> Option<()> {
        let ws = analysis.ws.as_ref()?;
        let facts = Facts::of_analysis(analysis)?;
        std::fs::create_dir_all(&self.dir).ok()?;
        for m in ws.modules() {
            let emitted = out.claims.get(&m.id);
            if m.foreign.is_none() && emitted.is_none() {
                continue;
            }
            let mut text = self.head(analysis, &facts, m.id, out.reflects.contains(&m.id));
            for name in out.module_files.get(&m.id).into_iter().flatten() {
                let meta = std::fs::metadata(out.cpp_dir.join(name)).ok()?;
                let time = meta.modified().ok().and_then(nanos)?;
                text.push_str(&format!("output {} {time} {name}\n", meta.len()));
            }
            for (guard, defines) in emitted.into_iter().flatten() {
                text.push_str(&format!("claim {} {guard}\n", u8::from(*defines)));
            }
            if m.id == ws.prelude {
                text.push_str(&format!("shared {}\n", out.shared.dir.display()));
            }
            self.finish(analysis, m.id, text)?;
        }
        Some(())
    }

    /// The C build's [`Records::write`] (T-0349): every piece the files were put together
    /// from, in one store beside the records, then each module lowered, and every imported
    /// header's declarations.
    pub fn write_c(
        &self,
        analysis: &crate::build::Analysis,
        pieces: &dz_c::Pieces,
        lowered: &[(ModuleId, u64)],
        reflects: bool,
    ) -> Option<()> {
        let ws = analysis.ws.as_ref()?;
        let facts = Facts::of_analysis(analysis)?;
        std::fs::create_dir_all(&self.dir).ok()?;
        crate::shared::write(&self.store_path(), pieces.to_text().as_bytes()).ok()?;
        for m in ws.modules().filter(|m| m.foreign.is_some()) {
            let text = self.head(analysis, &facts, m.id, false);
            self.finish(analysis, m.id, text)?;
        }
        for (m, c_facts) in lowered {
            let mut text = self.head(analysis, &facts, *m, reflects);
            text.push_str(&format!("facts {c_facts:016x}\n"));
            self.finish(analysis, *m, text)?;
        }
        Some(())
    }

    /// What every record begins with: what the module is made from.
    fn head(
        &self,
        analysis: &crate::build::Analysis,
        facts: &Facts,
        m: ModuleId,
        reflects: bool,
    ) -> String {
        let (ws, map, files) =
            (analysis.ws.as_ref().expect("a workspace"), &analysis.map, &analysis.files);
        let mut text = format!("{FORMAT}\nname {}\n", ws.module(m).name);
        text.push_str(&format!("source {:016x}\n", source_hash(ws, map, files, m)));
        text.push_str(&format!("interface {:016x}\n", facts.interface(ws, map, files, m)));
        text.push_str(&format!("placement {:016x}\n", facts.placement_of(m)));
        text.push_str(&format!("templates {:016x}\n", facts.templates));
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
        dz_c::Pieces::from_text(&std::fs::read_to_string(self.store_path()).ok()?)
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
            "reflects" => r.reflects = rest == "true",
            "output" => {
                let mut parts = rest.splitn(3, ' ');
                let len = parts.next()?.parse().ok()?;
                let time = parts.next()?.parse().ok()?;
                r.outputs.push((parts.next()?.to_owned(), len, time));
            }
            "claim" => {
                let (defines, guard) = rest.split_once(' ')?;
                r.claims.push((guard.to_owned(), defines == "1"));
            }
            "shared" => r.shared = Some(PathBuf::from(rest)),
            "facts" => r.facts = u64::from_str_radix(rest, 16).ok()?,
            _ => return None,
        }
    }
    Some((name, r))
}

/// What a module's C++ is made from that is its own: its manifest and the text of each of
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
    }
    fnv1a(&all)
}

/// What placement decided, by module, and for every generic body; and what makes up each
/// module's interface.
struct Facts {
    placement: HashMap<ModuleId, u64>,
    templates: u64,
}

impl Facts {
    fn of_analysis(analysis: &crate::build::Analysis) -> Option<Facts> {
        Some(Facts::of(
            &analysis.files,
            analysis.resolution.as_ref()?,
            analysis.hir.as_ref()?,
            analysis.table.as_ref()?,
            analysis.placements.as_ref()?,
        ))
    }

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
        // Whether the program runs anything at the same time, which makes every `Rc`'s counts
        // atomic, in `std` and in every module holding an instance of one (spec §22.4): the
        // first `parallel` anywhere, or the last gone, redoes every module.
        templates.push(u8::from(dz_check::runs_in_parallel(res, hir)));
        Facts {
            placement: by_module.into_iter().map(|(m, bytes)| (m, fnv1a(&bytes))).collect(),
            templates: fnv1a(&templates),
        }
    }

    fn placement_of(&self, m: ModuleId) -> u64 {
        self.placement.get(&m).copied().unwrap_or(0)
    }

    /// What of module `m` other modules' C++ can be made from (see the module's comment).
    fn interface(
        &self,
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
