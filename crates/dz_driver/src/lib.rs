//! The analysis pipeline, from a manifest to checked, instantiated code (spec §17.2).
//!
//! A library of its own because two front ends drive it: the `dz` CLI and the language
//! server (spec §17.4). The server is "the compiler with a different front end", so it must
//! run exactly this function rather than a copy of it that could drift.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::time::{Duration, Instant};

use dz_diag::{codes, Diagnostic, Diagnostics};
use dz_project::{ModuleId, Workspace};
use dz_resolve::{ParsedFile, Resolution};
use dz_span::{FileId, SourceMap};

pub mod cfg;
pub use cfg::BuildOptions;

/// How long each phase of one build took, in the order they ran: what `--timings` prints.
///
/// Measured, never read back: nothing in the pipeline depends on a duration, so every
/// phase stays a pure function of its input (invariant 3) and two analyses of the same
/// program differ here and nowhere else.
#[derive(Clone, Debug, Default)]
pub struct Timings {
    pub phases: Vec<(&'static str, Duration)>,
}

impl Timings {
    /// Record `name` as having run from `since` until now, and return now, which is where
    /// the next phase starts.
    pub fn lap(&mut self, name: &'static str, since: Instant) -> Instant {
        let now = Instant::now();
        self.add(name, now - since);
        now
    }

    /// Add `time` to `name`, which may already have some: `parse` is timed per file.
    pub fn add(&mut self, name: &'static str, time: Duration) {
        match self.phases.iter_mut().find(|(n, _)| *n == name) {
            Some((_, t)) => *t += time,
            None => self.phases.push((name, time)),
        }
    }

    pub fn total(&self) -> Duration {
        self.phases.iter().map(|(_, t)| *t).sum()
    }
}

/// How far analysis goes past a phase that failed.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Mode {
    /// Stop at the first phase with errors: what `dz check` and `dz build` do.
    Build,
    /// Resolve and check whatever parsed, however broken, so an editor can still answer
    /// "what is this?" around a syntax error — which is most of the time while typing.
    ///
    /// The *diagnostics* are exactly [`Mode::Build`]'s. A phase is dropped when an earlier
    /// failure made its answers meaningless — everything after a parse error, since the
    /// tree itself is then a guess, and ownership after a resolution error, since it needs
    /// types it can trust. Only the tree, the symbols and the types are kept.
    ///
    /// **Type checking is not dropped for a name that did not resolve.** Such an expression
    /// has type `Ty::Error` and the checker already declines to say anything more about it,
    /// so suppressing the phase wholesale only threw away the diagnostics that had nothing
    /// to do with it — in a file being typed into, which is nearly always one with a name
    /// not yet written, that was most of them.
    Editor,
}

pub struct Analysis {
    pub map: SourceMap,
    /// `None` when the root manifest could not be loaded at all, in which case `diags`
    /// says why and no later phase ran.
    pub ws: Option<Workspace>,
    /// The files as resolution saw them: every macro invocation replaced by its expansion
    /// (spec §12.5), and every `#if` by its active branch.
    pub files: HashMap<ModuleId, Vec<ParsedFile>>,
    /// Every invocation that was expanded, and where its macro is declared.
    pub expansions: Vec<dz_macro::Record>,
    pub resolution: Option<Resolution>,
    /// The typed tree, when checking ran (spec §17.1). `dz hir` prints it, and from M5 on
    /// flow analysis and codegen consume it.
    pub hir: Option<dz_hir::Hir>,
    /// Signatures, which the HIR does not carry: it has bodies but no items, so anything
    /// asking what a struct's fields are called goes here (spec §17.1).
    pub table: Option<dz_check::TypeTable>,
    /// Which generic instantiations each module needs, with a concrete copy of every body
    /// (spec §8.4). `None` when checking failed, since there is nothing sound to instantiate.
    /// In [`Mode::Editor`], the standard library's own instances are left out: the editor
    /// reads only the diagnostics, and those instances have none to give.
    pub mono: Option<dz_mono::Mono>,
    /// Where each allocation goes, region or heap, and why (spec §14.6): the one answer
    /// `dz placements` and codegen read. `None` when ownership did not run, and in
    /// [`Mode::Editor`], which places memory only when asked: see [`Analysis::placements`].
    pub placements: Option<dz_flow::placement::Placements>,
    /// The editor's placement, made the first time something asks for it.
    placed_later: std::cell::OnceCell<dz_flow::placement::Placements>,
    /// Everything type-checked cleanly, so memory can be placed.
    placeable: bool,
    pub diags: Diagnostics,
    /// Every file lexed and parsed without an error. In [`Mode::Editor`] the later phases
    /// run either way; this says whether what they saw was the whole program.
    pub parsed_cleanly: bool,
    /// How long each phase took. A build adds its own (emitting and compiling the C++).
    pub timings: Timings,
    /// The modules ownership and instantiation ran for, when a build chose which (see
    /// [`analyse_selecting`]); `None` when they ran for every module. `std` is always
    /// instantiated, since its C++ is written every build.
    pub finished: Option<HashSet<ModuleId>>,
    /// What ownership and instantiation said, also in `diags`: what a build that skips a
    /// module next time has to say again for it (T-0197).
    pub flow_diags: Diagnostics,
}

impl Analysis {
    /// Where each allocation goes (spec §14.6), placed now if this analysis left it for
    /// later. The editor shows it only on hover, so it is not worked out on every pause in
    /// typing: placement reads every body, and on the roguelike took about as long as type
    /// checking the whole program (T-0023).
    pub fn placements(&self) -> Option<&dz_flow::placement::Placements> {
        if let Some(p) = &self.placements {
            return Some(p);
        }
        if !self.placeable {
            return None;
        }
        let (hir, table, res) =
            (self.hir.as_ref()?, self.table.as_ref()?, self.resolution.as_ref()?);
        Some(self.placed_later.get_or_init(|| dz_flow::placement::place(hir, table, res)))
    }
}

/// Which modules to finish, asked once every module is type-checked and placed: `None` for
/// all of them.
/// A build answers from what its last build recorded, so a module an edit cannot affect is
/// not checked for ownership or instantiated again (T-0197).
pub type Select<'a> = &'a dyn Fn(&Checked<'_>) -> Option<HashSet<ModuleId>>;

/// What a build chooses from (see [`Select`]): every module checked and placed.
pub struct Checked<'a> {
    pub ws: &'a Workspace,
    pub map: &'a SourceMap,
    pub files: &'a HashMap<ModuleId, Vec<ParsedFile>>,
    pub res: &'a dz_resolve::Resolution,
    pub hir: &'a dz_hir::Hir,
    pub table: &'a dz_check::TypeTable,
    pub placements: &'a dz_flow::placement::Placements,
}

/// Load a project from disk and run every analysis phase that the previous one left viable.
pub fn analyse(entry: &Path) -> Analysis {
    analyse_with(entry, &|_| None, Mode::Build)
}

/// [`analyse`], reading a source file's text from `overlay` whenever it has one.
///
/// This is how an editor's unsaved buffers get checked: the server passes the text it was
/// sent, and every file it has no buffer for comes from disk as usual. Spans are then
/// offsets into the buffer, which is exactly what the editor is showing.
pub fn analyse_with(
    entry: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
    mode: Mode,
) -> Analysis {
    analyse_for(entry, overlay, mode, &BuildOptions::default())
}

/// [`analyse_with`] for one build: its mode and flags decide which `#if` branches exist
/// (spec §12.10), so they are an input to analysis rather than something applied after it.
pub fn analyse_for(
    entry: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
    mode: Mode,
    options: &BuildOptions,
) -> Analysis {
    analyse_prepared(entry, overlay, mode, options, &mut |_, _| {})
}

/// [`analyse_for`], with `prepare` run once the manifests are read and before any header
/// is (see [`dz_project::load_for`]). The CLI builds the libraries that have a CMake build
/// there; the editor never does (spec §15.1, D-0090).
pub fn analyse_prepared(
    entry: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
    mode: Mode,
    options: &BuildOptions,
    prepare: &mut dyn FnMut(&Workspace, &mut Diagnostics),
) -> Analysis {
    analyse_selecting(entry, overlay, mode, options, prepare, &|_| None)
}

/// [`analyse_prepared`], with `select` choosing which modules ownership and instantiation
/// run for.
pub fn analyse_selecting(
    entry: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
    mode: Mode,
    options: &BuildOptions,
    prepare: &mut dyn FnMut(&Workspace, &mut Diagnostics),
    select: Select<'_>,
) -> Analysis {
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();
    let mut timings = Timings::default();
    let started = Instant::now();

    // Loading includes `prepare`, the CMake builds, and importing every C and C++ header
    // with libclang (spec §15.1); the workspace says how long each of those took.
    // Only a build fetches a git source; the editor reads what is already in the cache.
    let online = mode == Mode::Build;
    let loaded =
        dz_project::load_for(entry, &mut map, &mut diags, options.optimize, online, prepare);
    let loaded_at = Instant::now();
    if let Some(ws) = &loaded {
        let t = ws.load_times;
        timings.add("manifests", (loaded_at - started).saturating_sub(t.headers + t.prepare));
        // A workspace with nothing to build with CMake spends microseconds finding that out.
        if t.prepare >= Duration::from_millis(1) {
            timings.add("CMake builds", t.prepare);
        }
        timings.add("C and C++ headers", t.headers);
    } else {
        timings.add("manifests", loaded_at - started);
    }
    let mut lap = loaded_at;
    let Some(ws) = loaded else {
        return Analysis {
            map,
            ws: None,
            files: HashMap::new(),
            expansions: Vec::new(),
            resolution: None,
            hir: None,
            table: None,
            mono: None,
            placements: None,
            placed_later: std::cell::OnceCell::new(),
            placeable: false,
            finished: None,
            flow_diags: Diagnostics::new(),
            diags,
            parsed_cleanly: false,
            timings,
        };
    };

    let mut files: HashMap<ModuleId, Vec<ParsedFile>> = HashMap::new();
    let mut std_trees = std_trees();
    // An imported header has no Dazzle source, and a module with an entry here is one
    // codegen writes files for: an empty `raylib.cpp` for the header would overwrite the
    // one generated for a module itself called `raylib` (spec §15.1).
    for module in ws.modules().filter(|m| m.foreign.is_none()) {
        let mut parsed = Vec::new();
        for (n, path) in module.sources.iter().enumerate() {
            // The standard library's text never changes within a process, so its tree is
            // parsed once and copied into each analysis — the editor analyses on every
            // pause in typing, and `std` is most of what a small program parses (§14.4).
            // Its files are already in the map, put there first by `dz_project::load`.
            if let Some(&id) = module.embedded_files.get(n) {
                let key = path.to_string_lossy().replace('\\', "/");
                let ast = std_trees.remove(key.as_str()).unwrap_or_else(|| {
                    let text = map.get(id).text().to_owned();
                    let lexed = dz_lex::lex(id, &text);
                    let parsed_file = dz_parse::parse(id, &text, &lexed.tokens);
                    diags.extend(lexed.diagnostics);
                    diags.extend(parsed_file.diagnostics);
                    parsed_file.ast
                });
                parsed.push(ParsedFile { file: id, ast });
                continue;
            }
            // The prelude is carried by the compiler, so no editor buffer can stand in for it.
            let buffered = if module.is_prelude() { None } else { overlay(path) };
            let bytes = match buffered {
                Some(text) => Ok(text.into_bytes()),
                None => module.read_source(path),
            };
            let bytes = match bytes {
                Ok(b) => b,
                Err(e) => {
                    diags.push(Diagnostic::error(
                        codes::MANIFEST_MISSING,
                        format!("cannot read {}: {e}", path.display()),
                    ));
                    continue;
                }
            };
            let id = match map.add_bytes(path, &bytes) {
                Ok(id) => id,
                Err(e) => {
                    diags.push(Diagnostic::error(
                        codes::BAD_ENCODING,
                        format!("{}: {e}", path.display()),
                    ));
                    continue;
                }
            };
            let text = map.get(id).text().to_owned();
            let lexed = dz_lex::lex(id, &text);
            let parsed_file = dz_parse::parse(id, &text, &lexed.tokens);
            diags.extend(lexed.diagnostics);
            diags.extend(parsed_file.diagnostics);
            parsed.push(ParsedFile { file: id, ast: parsed_file.ast });
        }
        files.insert(module.id, parsed);
    }
    lap = timings.lap("lex and parse", lap);

    // Only the active branch of each `#if` goes on to resolution (spec §12.10). Skipped
    // when parsing failed: a broken `#if` has no branches worth choosing between.
    let flags = (!diags.has_errors()).then(|| cfg::resolve_flags(&ws, options, &mut diags));
    if let Some(flags) = &flags {
        for (id, parsed) in files.iter_mut() {
            cfg::strip(&ws, flags, *id, parsed, &mut diags);
        }
    }

    // Macros expand after `#if`, so an invocation in a branch not built is never expanded,
    // and before resolution, which sees only what they expanded to (spec §12.11). What an
    // expansion wrote may hold an `#if` of its own, decided the same way.
    // After a parse error the editor still expands, so what was typed inside an invocation
    // can be answered for, but says nothing more than a build would (see `Mode::Editor`).
    let expansions = if !diags.has_errors() {
        dz_macro::expand(&ws, &mut files, &mut diags)
    } else if mode == Mode::Editor {
        dz_macro::expand(&ws, &mut files, &mut Diagnostics::new())
    } else {
        Vec::new()
    };
    if let Some(flags) = flags.as_ref().filter(|_| !expansions.is_empty()) {
        for (id, parsed) in files.iter_mut() {
            cfg::strip(&ws, flags, *id, parsed, &mut diags);
        }
    }

    lap = timings.lap("#if and macros", lap);

    // Each flag says whether the phase's diagnostics are still worth showing: true until
    // some earlier phase has reported an error.
    let parsed_cleanly = !diags.has_errors();
    let tolerant = mode == Mode::Editor;
    let mut resolution = None;
    let mut hir = None;
    let mut table = None;
    let mut mono = None;
    let mut placements = None;
    let mut placeable = false;
    let mut finished = None;
    let mut flow_diags = Diagnostics::new();
    if parsed_cleanly || tolerant {
        // A struct's methods written in `impl World { … }` blocks join its body before any
        // name is resolved (spec §7.3, D-0139).
        let mut joined = Diagnostics::new();
        dz_resolve::join_methods(&mut files, &mut joined);
        if parsed_cleanly {
            diags.extend(joined);
        }
        let r = dz_resolve::resolve(&ws, &files);
        lap = timings.lap("resolve names", lap);
        let resolved_cleanly = parsed_cleanly && !r.diagnostics.has_errors();
        if parsed_cleanly {
            diags.extend(r.diagnostics.clone());
        }
        // The checker runs, and its diagnostics are kept, whenever the program *parsed* —
        // a name that failed to resolve no longer silences the rest of the file.
        //
        // It used to take `resolved_cleanly`, which is `has_errors()` over the whole
        // workspace, so one unresolved name anywhere discarded every type error
        // everywhere: a `dazzle.toml` missing its `std` dependency left `Iterator`
        // unresolved and, with it, a non-exhaustive `switch` on a locally declared enum in
        // another function went unreported. The work was done and thrown away — `hir` and
        // `table` were kept either way, which is why hover went on working.
        //
        // What that blanket gate was for is real but narrower: an expression built from a
        // name that did not resolve has type `Ty::Error`, and anything said about it is
        // noise. That is suppressed where it arises instead — the checker's `is_error()`
        // guards — which leaves the diagnostics that never touched the unresolved name.
        //
        // A *parse* error still suppresses, and must: the tree itself is then a guess.
        if parsed_cleanly || tolerant {
            let editor = (mode == Mode::Editor).then_some(entry);
            let checked = check(&ws, &r, &files, &map, flags.as_ref(), editor);
            lap = timings.lap("type check", lap);
            let checked_cleanly = resolved_cleanly && !checked.diagnostics.has_errors();
            if parsed_cleanly {
                diags.extend(checked.diagnostics);
                withdraw_used_dependencies(&r, &checked.hir, &mut diags);
            }
            // Ownership runs on the typed tree (spec §17.2). Skipped when anything before
            // it failed: a body whose types are unknown moves values of unknown kinds, and
            // every answer this pass gave would be a guess.
            placeable = checked_cleanly;
            // The editor places memory only when hover asks (`Analysis::placements`), and
            // never chooses which modules to finish.
            if checked_cleanly && mode != Mode::Editor {
                // Placement reads the same bodies, one at a time, as the editor can (§14.6).
                // Before the choice: what each body's placement decided is part of what a
                // build compares to choose (T-0198).
                let placed = dz_flow::placement::place(&checked.hir, &checked.table, &r);
                lap = timings.lap("placement", lap);
                finished = select(&Checked {
                    ws: &ws,
                    map: &map,
                    files: &files,
                    res: &r,
                    hir: &checked.hir,
                    table: &checked.table,
                    placements: &placed,
                });
                placements = Some(placed);
            }
            if checked_cleanly {
                // The files of the modules chosen; `std`'s own bodies are never checked
                // again, since nothing in a project changes them.
                let only: Option<HashSet<FileId>> = finished.as_ref().map(|chosen| {
                    chosen
                        .iter()
                        .flat_map(|m| files.get(m).into_iter().flatten().map(|f| f.file))
                        .collect()
                });
                let flow = match only {
                    // The editor checks the same program again on every pause in typing, so
                    // it keeps each body's findings for the next time (T-0023).
                    None if mode == Mode::Editor => {
                        let (hir, table) = (&checked.hir, &checked.table);
                        ownership_kept(entry, &ws, hir, table, &r, &map, flags.as_ref())
                    }
                    _ => {
                        dz_flow::check_files(&checked.hir, &checked.table, &r, &map, only.as_ref())
                    }
                };
                flow_diags.extend(flow.iter().cloned());
                diags.extend(flow);
                lap = timings.lap("ownership", lap);
                // Instantiation runs here rather than at codegen so that `dz check`
                // reports a runaway instantiation (DZ0536) too; it is a property of the
                // program, not of the C++ (spec §8.4).
                let instantiate = finished.as_ref().map(|chosen| {
                    let mut chosen = chosen.clone();
                    chosen.insert(ws.prelude);
                    chosen
                });
                // The editor reads instantiation only for its diagnostics, and the standard
                // library's own instances start from its own bodies alone, so they are the
                // same in every analysis and say nothing: about a quarter of what
                // instantiation took on each keystroke (T-0023). A `std` generic at one of
                // the program's types is the program's module's instance, found there.
                let instantiate = instantiate.or_else(|| {
                    (mode == Mode::Editor).then(|| {
                        ws.modules().map(|m| m.id).filter(|m| !ws.in_prelude_layer(*m)).collect()
                    })
                });
                let m = dz_mono::monomorphize_only(
                    &r,
                    &checked.table,
                    &checked.hir,
                    instantiate.as_ref(),
                );
                timings.lap("instantiate generics", lap);
                flow_diags.extend(m.diagnostics.iter().cloned());
                diags.extend(m.diagnostics.clone());
                mono = Some(m);
            }
            hir = Some(checked.hir);
            table = Some(checked.table);
        }
        resolution = Some(r);
    }

    dz_macro::annotate(&expansions, &map, &mut diags);
    diags.sort_by_position();
    Analysis {
        map,
        ws: Some(ws),
        files,
        expansions,
        resolution,
        hir,
        table,
        mono,
        placements,
        placed_later: std::cell::OnceCell::new(),
        placeable,
        finished,
        flow_diags,
        diags,
        parsed_cleanly,
        timings,
    }
}

/// What the editor keeps of a project from its last analysis on this thread (T-0023): each
/// function body's checked tree and each body's ownership findings, and the headers they
/// were made with, held so that a header's address in their key cannot be reused by another
/// while they live.
#[derive(Default)]
struct Kept {
    headers: Vec<std::sync::Arc<dz_project::cppimport::Header>>,
    bodies: dz_check::reuse::BodyReuse,
    ownership: dz_flow::cache::BodyCache,
}

thread_local! {
    static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static KEPT: std::cell::RefCell<HashMap<std::path::PathBuf, Kept>> =
        std::cell::RefCell::new(HashMap::new());
}

/// How many bodies the last editor analysis on this thread put back from what an earlier
/// one kept, and how many it checked, for type checking and for ownership: for the tests
/// that hold the caches to what checking afresh says, which would pass without the caches
/// ever being used if they could not ask.
#[doc(hidden)]
pub fn editor_reuse(entry: &Path) -> ((usize, usize), (usize, usize)) {
    KEPT.with_borrow(|projects| {
        projects.get(entry).map_or(((0, 0), (0, 0)), |k| {
            ((k.bodies.reused, k.bodies.checked), (k.ownership.reused, k.ownership.checked))
        })
    })
}

/// Drop everything the editor keeps on this thread, so the next analysis checks every
/// body afresh: what the tests compare the kept answers with.
#[doc(hidden)]
pub fn forget_editor_caches() {
    KEPT.with_borrow_mut(HashMap::clear);
}

/// What decides what a program's text means, besides the text: every module's `#if`
/// flags, the headers imported, and the root's type-info setting. Salts the editor's
/// caches' keys, with the headers it was made from.
fn editor_salt(
    ws: &Workspace,
    flags: Option<&cfg::Flags>,
) -> (u64, Vec<std::sync::Arc<dz_project::cppimport::Header>>) {
    use std::hash::{Hash, Hasher};
    let headers: Vec<_> =
        ws.modules().filter_map(|m| m.foreign.as_ref().map(|f| f.header.clone())).collect();
    let mut h = std::collections::hash_map::DefaultHasher::new();
    for m in ws.modules() {
        flags.map(|f| f.on_for(m.id)).hash(&mut h);
    }
    for header in &headers {
        std::sync::Arc::as_ptr(header).hash(&mut h);
    }
    format!("{:?}", ws.module(ws.root).build.type_info).hash(&mut h);
    (h.finish(), headers)
}

/// Ownership, for the editor: each body answered from what the last analysis of this
/// project on this thread found for it, where its text and the program's interface are
/// unchanged (`dz_flow::cache`).
fn ownership_kept(
    entry: &Path,
    ws: &Workspace,
    hir: &dz_hir::Hir,
    table: &dz_check::TypeTable,
    r: &Resolution,
    map: &SourceMap,
    flags: Option<&cfg::Flags>,
) -> Diagnostics {
    let (salt, headers) = editor_salt(ws, flags);
    KEPT.with_borrow_mut(|projects| {
        let kept = projects.entry(entry.to_owned()).or_default();
        kept.headers = headers;
        dz_flow::check_files_cached(hir, table, r, map, &mut kept.ownership, salt)
    })
}

/// How many analyses on this thread have started from a standard library checked by an
/// earlier one. For the test that holds reuse to giving what checking afresh gives, which
/// would pass without ever reusing anything if it could not ask.
#[doc(hidden)]
pub fn prelude_reuses() -> usize {
    REUSED.get()
}

static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Say that this process analyses one program and exits, as `dz build` does. The standard
/// library's checked layer is then handed to that analysis rather than kept for a next one
/// on the thread, which never comes, and copied out of the cache: 5 ms of a small program's
/// build (T-0025). The language server, which analyses on every pause in typing, does not.
pub fn analyse_once() {
    ONCE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Type check, starting from the standard library already checked when this thread has
/// checked one like it before (see [`dz_check::PreludeLayer`]).
///
/// What can make one checked standard library differ from another is all in the key: which
/// of its `#if` branches exist (`None` when a parse error left every `#if` in place), the
/// headers it imports — the same `Arc` for as long as none of their files changes on disk,
/// and held here so its address cannot be reused by another — and the one root setting the
/// checker reads. Its modules, files and symbols are numbered the same in every workspace,
/// which `dz_project::load` sees to.
///
/// Per thread, not per process, because the checker's types share names through `Rc`; an
/// editor analyses on one thread, and a test running thousands of analyses on every core
/// pays for one standard library per core.
///
/// For the editor (`editor` is the project's entry), each of the program's function bodies
/// whose text is unchanged is put back as the last analysis on this thread checked it,
/// while the program's interface is unchanged too (`dz_check::reuse`, T-0023).
fn check(
    ws: &Workspace,
    r: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    flags: Option<&cfg::Flags>,
    editor: Option<&Path>,
) -> dz_check::CheckResult {
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::Arc;

    struct Key {
        flags: Option<Vec<String>>,
        headers: Vec<Arc<dz_project::cppimport::Header>>,
        type_info: dz_project::TypeInfo,
    }
    impl PartialEq for Key {
        fn eq(&self, other: &Key) -> bool {
            self.flags == other.flags
                && self.type_info == other.type_info
                && self.headers.len() == other.headers.len()
                && self.headers.iter().zip(&other.headers).all(|(a, b)| Arc::ptr_eq(a, b))
        }
    }
    thread_local! {
        static PRELUDE: RefCell<Option<(Key, Rc<dz_check::PreludeLayer>)>> =
            const { RefCell::new(None) };
    }

    if ONCE.load(std::sync::atomic::Ordering::Relaxed) {
        let layer = dz_check::check_prelude(ws, r, files, map);
        return dz_check::check_with(ws, r, files, map, layer);
    }
    let key = Key {
        flags: flags.map(|f| f.on_for(ws.prelude)),
        headers: ws
            .modules()
            .filter(|m| ws.in_prelude_layer(m.id))
            .filter_map(|m| m.foreign.as_ref().map(|f| f.header.clone()))
            .collect(),
        type_info: ws.module(ws.root).build.type_info,
    };
    let cached = PRELUDE.with_borrow(|cell| {
        cell.as_ref().filter(|(k, _)| *k == key).map(|(_, layer)| layer.clone())
    });
    if cached.is_some() {
        REUSED.set(REUSED.get() + 1);
    }
    let layer = cached.unwrap_or_else(|| {
        let layer = Rc::new(dz_check::check_prelude(ws, r, files, map));
        PRELUDE.set(Some((key, layer.clone())));
        layer
    });
    let Some(entry) = editor else {
        return dz_check::check_from(ws, r, files, map, Some(&layer));
    };
    let (salt, headers) = editor_salt(ws, flags);
    KEPT.with_borrow_mut(|projects| {
        let kept = projects.entry(entry.to_owned()).or_default();
        kept.headers = headers;
        dz_check::check_from_reusing(ws, r, files, map, Some(&layer), &mut kept.bodies, salt)
    })
}

/// The parsed tree of every standard-library file, by pseudo-path, from a process-wide cache,
/// copied for one analysis to own.
///
/// A tree holds byte offsets and no file ids, so one parse serves every source map it is
/// added to. A file that lexed or parsed with a diagnostic is not cached — those carry the
/// id they were reported against — and falls back to being parsed where it is used, where
/// the mistake is reported as usual (it would be a compiler bug either way).
///
/// Parsing and copying both run on every core: the files are independent, and doing them one
/// after another was 7 of the 10 ms a small program's build spent lexing and parsing.
fn std_trees() -> HashMap<&'static str, dz_ast::SourceFileAst> {
    use std::sync::OnceLock;
    static TREES: OnceLock<Vec<(&'static str, dz_ast::SourceFileAst)>> = OnceLock::new();
    let trees = TREES.get_or_init(|| {
        on_every_core(dz_project::STD_SOURCES, |(path, text)| {
            let file = FileId(0);
            let lexed = dz_lex::lex(file, text);
            let parsed = dz_parse::parse(file, text, &lexed.tokens);
            (lexed.diagnostics.is_empty() && parsed.diagnostics.is_empty())
                .then_some((*path, parsed.ast))
        })
    });
    on_every_core(trees, |(path, ast)| Some((*path, ast.clone()))).into_iter().collect()
}

/// Resolution reports a dependency no `::` path names (DZ0313), but a call can reach one
/// without a path: `value.show()`, where `show` is a trait the dependency declares, or a
/// method of a type it declares whose value came from elsewhere. The checker resolved every
/// call, so a module whose bodies call into the dependency's declarations uses it, and its
/// warning is withdrawn (spec §3.2, T-0026). Read from the checked tree, so resolution and
/// checking stay pure functions of their input (invariant 3).
fn withdraw_used_dependencies(r: &Resolution, hir: &dz_hir::Hir, diags: &mut Diagnostics) {
    if r.unused_deps.is_empty() {
        return;
    }
    let mut used: HashSet<(ModuleId, ModuleId)> = HashSet::new();
    for (_, body) in hir.bodies() {
        let Some(&module) = r.file_module.get(&body.file) else { continue };
        for e in &body.exprs {
            let dz_hir::ExprKind::Call { callee, .. } = &e.kind else { continue };
            let owner = match callee {
                dz_hir::Callee::Fn { sym, .. } => *sym,
                dz_hir::Callee::Method { owner, .. }
                | dz_hir::Callee::BaseMethod { owner, .. }
                | dz_hir::Callee::Assoc { owner, .. }
                | dz_hir::Callee::Ctor { owner, .. }
                | dz_hir::Callee::TraitFn { trait_sym: owner, .. } => *owner,
                dz_hir::Callee::Value(_) => continue,
            };
            used.insert((module, r.symbol(owner).module));
        }
    }
    let withdrawn: HashSet<(FileId, dz_span::Span)> = r
        .unused_deps
        .iter()
        .filter(|u| used.contains(&(u.module, u.target)))
        .map(|u| (u.manifest, u.span))
        .collect();
    if withdrawn.is_empty() {
        return;
    }
    diags.retain(|d| {
        d.code != Some(codes::UNUSED_DEPENDENCY)
            || !d.primary_span().is_some_and(|at| withdrawn.contains(&at))
    });
}

/// The stack of each thread [`on_every_core`] starts: as large as the one `dz` runs every
/// command on (T-0270).
const WORKER_STACK: usize = 256 << 20;

/// `f` of each of `items` that gives something, on up to eight threads. Each takes every n-th
/// item, so large ones spread out. The web build has no threads, and runs them in turn.
fn on_every_core<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> Option<R> + Sync) -> Vec<R> {
    let threads = if cfg!(target_family = "wasm") {
        1
    } else {
        std::thread::available_parallelism().map_or(1, |n| n.get()).min(8)
    };
    if threads <= 1 {
        return items.iter().filter_map(f).collect();
    }
    let f = &f;
    std::thread::scope(|scope| {
        let parts: Vec<_> = (0..threads)
            .map(|i| {
                let work =
                    move || items.iter().skip(i).step_by(threads).filter_map(f).collect::<Vec<_>>();
                // A parser recurses into parentheses, so a file's worker gets the stack the
                // command itself runs on (T-0270), reserved and committed only as touched.
                // Where no thread can be had, this part runs here instead.
                std::thread::Builder::new()
                    .stack_size(WORKER_STACK)
                    .spawn_scoped(scope, work)
                    .map_err(|_| work())
            })
            .collect();
        parts
            .into_iter()
            .flat_map(|p| match p {
                Ok(thread) => thread.join().unwrap_or_default(),
                Err(done) => done,
            })
            .collect()
    })
}
