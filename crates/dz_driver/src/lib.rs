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
pub mod load;
pub use cfg::{BuildOptions, Log};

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
    /// Each file before the declarations inside its functions were lifted to the module, under
    /// names no program can write, as they are in `files`. Only for
    /// [`BuildOptions::keep_expanded`].
    pub expanded: HashMap<FileId, std::sync::Arc<dz_ast::SourceFileAst>>,
    /// Every invocation that was expanded, and where its macro is declared.
    pub expansions: Vec<dz_macro::Record>,
    /// Each use of a declaration made inside a function, and the name it has in `files`.
    pub local_uses: HashMap<(FileId, dz_span::Span), String>,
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
    /// The modules whose bodies were placed, when a build placed only some (T-0291); `None`
    /// when every body was. Every generic body is placed either way.
    pub placed: Option<HashSet<ModuleId>>,
    /// What ownership and instantiation said, also in `diags`: what a build that skips a
    /// module next time has to say again for it (T-0197).
    pub flow_diags: Diagnostics,
    /// `--profile`: the program is built with its functions timed (T-0510).
    pub profile: bool,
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

/// How a build chooses what to do again. It answers from what its last build recorded, so a
/// module an edit cannot affect is not placed (T-0291), checked for ownership or
/// instantiated again (T-0197).
pub trait Selector {
    /// Which modules' bodies to place, asked once every module is type-checked: `None` for
    /// every body. Every generic body is placed either way.
    fn plan(&self, _c: &Planning<'_>) -> Option<Plan> {
        None
    }

    /// Which modules to finish, asked once memory is placed: `None` for all of them. When
    /// only some modules were placed, `None` places every body and asks again.
    fn select(&self, c: &Checked<'_>) -> Option<HashSet<ModuleId>>;
}

/// The [`Selector`] that does everything again.
pub struct Everything;

impl Selector for Everything {
    fn select(&self, _: &Checked<'_>) -> Option<HashSet<ModuleId>> {
        None
    }
}

/// Which modules' bodies a build places (see [`Selector::plan`]).
pub struct Plan {
    pub modules: HashSet<ModuleId>,
    /// Of the functions whose bodies are not placed, the ones the last build found build
    /// their result whole, each as its owner prints with `{:?}`
    /// (`dz_flow::placement::Partly`).
    pub whole: HashSet<String>,
}

/// What a build plans from (see [`Selector::plan`]): every module checked.
pub struct Planning<'a> {
    pub ws: &'a Workspace,
    pub map: &'a SourceMap,
    pub files: &'a HashMap<ModuleId, Vec<ParsedFile>>,
    pub res: &'a dz_resolve::Resolution,
    pub hir: &'a dz_hir::Hir,
    pub table: &'a dz_check::TypeTable,
    /// The flags `std` is built with, sorted (spec §12.10).
    pub std_flags: &'a [String],
}

impl<'a> Planning<'a> {
    /// What a build chooses from once memory is placed.
    fn placed<'b>(
        &'b self,
        placements: &'b dz_flow::placement::Placements,
        placed: Option<&'b HashSet<ModuleId>>,
    ) -> Checked<'b> {
        Checked {
            ws: self.ws,
            map: self.map,
            files: self.files,
            res: self.res,
            hir: self.hir,
            table: self.table,
            std_flags: self.std_flags,
            placements,
            placed,
        }
    }
}

/// What a build chooses from (see [`Selector::select`]): every module checked, and placed.
pub struct Checked<'a> {
    pub ws: &'a Workspace,
    pub map: &'a SourceMap,
    pub files: &'a HashMap<ModuleId, Vec<ParsedFile>>,
    pub res: &'a dz_resolve::Resolution,
    pub hir: &'a dz_hir::Hir,
    pub table: &'a dz_check::TypeTable,
    /// The flags `std` is built with, sorted (spec §12.10).
    pub std_flags: &'a [String],
    pub placements: &'a dz_flow::placement::Placements,
    /// The modules whose bodies were placed, when not all were ([`Selector::plan`]).
    pub placed: Option<&'a HashSet<ModuleId>>,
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
    prepare: &mut dyn FnMut(&mut Workspace, &mut Diagnostics),
) -> Analysis {
    analyse_selecting(entry, overlay, mode, options, prepare, &Everything)
}

/// [`analyse_prepared`], with `select` choosing which modules ownership and instantiation
/// run for.
pub fn analyse_selecting(
    entry: &Path,
    overlay: &dyn Fn(&Path) -> Option<String>,
    mode: Mode,
    options: &BuildOptions,
    prepare: &mut dyn FnMut(&mut Workspace, &mut Diagnostics),
    select: &dyn Selector,
) -> Analysis {
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();
    let mut timings = Timings::default();
    let started = Instant::now();

    // Loading includes `prepare`, the CMake builds, and importing every C and C++ header
    // with libclang (spec §15.1); the workspace says how long each of those took.
    // Only a build fetches a git source; the editor reads what is already in the cache.
    let online = mode == Mode::Build;
    let loaded = dz_project::load_for(
        entry,
        &mut map,
        &mut diags,
        options.optimize,
        options.target,
        online,
        prepare,
    );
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
    let Some(mut ws) = loaded else {
        return Analysis {
            map,
            ws: None,
            files: HashMap::new(),
            expanded: HashMap::new(),
            expansions: Vec::new(),
            local_uses: HashMap::new(),
            resolution: None,
            hir: None,
            table: None,
            mono: None,
            placements: None,
            placed_later: std::cell::OnceCell::new(),
            placeable: false,
            finished: None,
            placed: None,
            flow_diags: Diagnostics::new(),
            diags,
            parsed_cleanly: false,
            timings,
            profile: options.profile,
        };
    };
    ws.hot = options.hot;

    let mut files: HashMap<ModuleId, Vec<ParsedFile>> = HashMap::new();
    let mut std_trees = std_trees();
    // An imported header has no Dazzle source, and a module with an entry here is one
    // codegen writes files for: an empty `raylib.cpp` for the header would overwrite the
    // one generated for a module itself called `raylib` (spec §15.1).
    //
    // `std` comes last: which parts of it the program names is known once the rest is read.
    let own = ws.modules().filter(|m| m.foreign.is_none() && !m.is_prelude());
    let mut std_unused = Vec::new();
    // Each file's text says nothing of another's tree, so a build parses them all at once when every
    // one is read (T-1616).
    let at_once = mode != Mode::Editor && !again();
    let mut unparsed: Vec<(ModuleId, usize, FileId)> = Vec::new();
    for module in own.chain([ws.module(ws.prelude)]) {
        let mut parsed = Vec::new();
        if options.trim_std && module.is_prelude() {
            let texts = files.values().flatten().map(|f| map.get(f.file).text());
            std_unused = dz_project::std_parts_unused(texts);
        }
        for (n, path) in module.sources.iter().enumerate() {
            // The standard library's text never changes within a process, so its tree is
            // parsed once and shared by each analysis — the editor analyses on every
            // pause in typing, and `std` is most of what a small program parses (§14.4).
            // Its files are already in the map, put there first by `dz_project::load`.
            if let Some(&id) = module.embedded_files.get(n) {
                let key = path.to_string_lossy().replace('\\', "/");
                if dz_project::std_part(&key).is_some_and(|p| std_unused.contains(&p)) {
                    continue;
                }
                let ast = std_trees.remove(key.as_str()).unwrap_or_else(|| {
                    let text = map.get(id).text().to_owned();
                    let lexed = dz_lex::lex(id, &text);
                    let parsed_file = dz_parse::parse(id, &text, &lexed.tokens);
                    diags.extend(lexed.diagnostics);
                    diags.extend(parsed_file.diagnostics);
                    parsed_file.ast.into()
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
            let ast = if at_once {
                unparsed.push((module.id, parsed.len(), id));
                Default::default()
            } else {
                parsed_kept(path, map.get(id).text(), id, &mut diags)
            };
            parsed.push(ParsedFile { file: id, ast });
        }
        files.insert(module.id, parsed);
    }
    for (&(module, at, _), (ast, said)) in unparsed.iter().zip(parse_all(&map, &unparsed)) {
        diags.extend(said);
        files.get_mut(&module).expect("a module read")[at].ast = ast.into();
    }
    ws.std_unused = std_unused;
    lap = timings.lap("lex and parse", lap);

    // Only the active branch of each `#if` goes on to resolution (spec §12.10). Skipped
    // when parsing failed: a broken `#if` has no branches worth choosing between. The editor
    // still chooses, saying nothing, as it still expands macros below: half-typed text must
    // not take away what `std` declares under `#if`, as `String` is, by pointer width.
    let mut quiet = Diagnostics::new();
    let unparsed = diags.has_errors();
    let flags = if !unparsed {
        Some(cfg::resolve_flags(&ws, options, &mut diags))
    } else if mode == Mode::Editor {
        Some(cfg::resolve_flags(&ws, options, &mut quiet))
    } else {
        None
    };
    let mut dropped = Vec::new();
    if let Some(flags) = &flags {
        let to = if unparsed { &mut quiet } else { &mut diags };
        for (id, parsed) in files.iter_mut() {
            dropped.extend(cfg::strip(&ws, flags, *id, parsed, to));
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
        let to = if unparsed { &mut quiet } else { &mut diags };
        for (id, parsed) in files.iter_mut() {
            dropped.extend(cfg::strip(&ws, flags, *id, parsed, to));
        }
    }

    let expanded = if options.keep_expanded {
        files.values().flatten().map(|pf| (pf.file, pf.ast.clone())).collect()
    } else {
        HashMap::new()
    };

    // A library's events, and what handles them, become the traits and functions they are.
    if !diags.has_errors() {
        dz_macro::write_events(&ws, &mut files, &mut diags);
    } else if mode == Mode::Editor {
        dz_macro::write_events(&ws, &mut files, &mut quiet);
    }

    // Declarations in a body go to module level, once `#if` and macros have written every
    // one there will be, so resolution and everything after see them only there (D-0172).
    let lifted = if mode == Mode::Editor || !diags.has_errors() {
        let to = if diags.has_errors() { &mut quiet } else { &mut diags };
        dz_macro::hoist(&mut files, to)
    } else {
        dz_macro::Lifted::default()
    };

    lap = timings.lap("#if and macros", lap);

    // What `#load` names is read once the trees are final, before anything checks them.
    load::read(&mut files, &mut map);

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
    let mut placed_modules = None;
    let mut flow_diags = Diagnostics::new();
    if parsed_cleanly || tolerant {
        // A struct's methods written in `impl World { … }` blocks join its body before any
        // name is resolved (spec §7.3, D-0139).
        let mut joined = Diagnostics::new();
        dz_resolve::join_methods(&mut files, &mut joined);
        if parsed_cleanly {
            diags.extend(joined);
        }
        // What the modules below each layer end are made of: what a layer kept from an
        // earlier analysis on this thread is found by. A process that analyses once keeps
        // nothing.
        let keys = (!ONCE.load(std::sync::atomic::Ordering::Relaxed))
            .then(|| layer_keys(&ws, &files, &map, flags.as_ref()));
        let r = resolve(&ws, &files, keys.as_deref());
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
            let editor = (mode == Mode::Editor || again()).then_some(entry);
            let checked = check(&ws, &r, &files, &map, flags.as_ref(), editor, keys.as_deref());
            let checked_cleanly = resolved_cleanly && !checked.diagnostics.has_errors();
            if parsed_cleanly {
                diags.extend(checked.diagnostics);
                withdraw_used_dependencies(&r, &checked.hir, &map, &dropped, &mut diags);
            }
            // A mistake found and not told of is the compiler's: `dz check` said that all was well,
            // and only a build that nothing could be made of it (T-1517).
            let untold = checked_cleanly.then(|| checked.hir.first_error()).flatten();
            if let Some((file, span)) = untold {
                let at = map.get(file);
                debug_assert!(
                    false,
                    "a program was told of no mistake, and one was found at {}: {:?}",
                    at.name(),
                    at.text().get(span.range())
                );
                diags.push(
                    Diagnostic::error(
                        codes::INTERNAL_ERROR,
                        "the compiler makes no sense of this, and has no error that says why",
                    )
                    .at(file, span, "in here")
                    .with_help(
                        "the program has a mistake here that the compiler fails to explain: please report it, with this code",
                    ),
                );
            }
            let checked_cleanly = checked_cleanly && untold.is_none();
            lap = timings.lap("type check", lap);
            // Ownership runs on the typed tree (spec §17.2). Skipped when anything before
            // it failed: a body whose types are unknown moves values of unknown kinds, and
            // every answer this pass gave would be a guess.
            placeable = checked_cleanly;
            // The editor places memory only when hover asks (`Analysis::placements`), and
            // never chooses which modules to finish; nor does a command that makes no code.
            let no_code = NO_CODE.load(std::sync::atomic::Ordering::Relaxed);
            if checked_cleanly && mode != Mode::Editor && !no_code {
                // Placement reads the same bodies, one at a time, as the editor can (§14.6).
                // Before the choice: what each body's placement decided is part of what a
                // build compares to choose (T-0198). Only the bodies of the modules an edit
                // reached are placed, and every generic body (T-0291); `#[no_heap]` is held
                // to every body's placement, so a program that marks one places them all.
                let (hir, table) = (&checked.hir, &checked.table);
                let std_flags = flags.as_ref().map(|f| f.on_for(ws.prelude)).unwrap_or_default();
                let planning = Planning {
                    ws: &ws,
                    map: &map,
                    files: &files,
                    res: &r,
                    hir,
                    table,
                    std_flags: &std_flags,
                };
                let plan =
                    select.plan(&planning).filter(|_| !dz_flow::no_heap::any_marked(hir, table));
                let first = match &plan {
                    Some(plan) => {
                        let files_placed: HashSet<FileId> = plan
                            .modules
                            .iter()
                            .flat_map(|m| files.get(m).into_iter().flatten().map(|f| f.file))
                            .collect();
                        let places = |b: &dz_hir::Body| {
                            files_placed.contains(&b.file)
                                || dz_mono::is_template(table, &b.owner)
                                || dz_mono::is_emitted_elsewhere(b)
                        };
                        let whole = |o: &dz_hir::BodyOwner| plan.whole.contains(&format!("{o:?}"));
                        let partly = dz_flow::placement::Partly { places: &places, whole: &whole };
                        dz_flow::placement::place_partly(hir, table, &r, Some(&partly))
                    }
                    None => dz_flow::placement::place(hir, table, &r),
                };
                let modules = plan.as_ref().map(|p| &p.modules);
                finished = select.select(&planning.placed(&first, modules));
                let placed = match modules {
                    None => first,
                    Some(m) if finished.as_ref().is_some_and(|f| f.is_subset(m)) => {
                        placed_modules = Some(m.clone());
                        first
                    }
                    // A module not placed is to be finished, or what the placed ones answer
                    // changed: every body is placed, and the choice made again.
                    Some(_) => {
                        let all = dz_flow::placement::place(hir, table, &r);
                        finished = select.select(&planning.placed(&all, None));
                        all
                    }
                };
                lap = timings.lap("placement", lap);
                placements = Some(placed);
            }
            // `#[no_heap]` is held to placement's decisions wherever the program is checked,
            // the editor and `dz check` included, which place nothing otherwise (D-0144).
            if checked_cleanly && dz_flow::no_heap::any_marked(&checked.hir, &checked.table) {
                let (hir, table) = (&checked.hir, &checked.table);
                let placed_here;
                let placed = match &placements {
                    Some(p) => p,
                    // Only the bodies the check reads: placing every body took the
                    // roguelike's keystroke from 25 ms to 155 ms (T-0653).
                    None => {
                        let reached = dz_flow::no_heap::reached(hir, table, &r);
                        let places = |b: &dz_hir::Body| reached.contains(&b.owner);
                        // The check reads no body's drops, which is all `whole` decides.
                        let whole = |_: &dz_hir::BodyOwner| false;
                        let partly = dz_flow::placement::Partly { places: &places, whole: &whole };
                        placed_here =
                            dz_flow::placement::place_partly(hir, table, &r, Some(&partly));
                        &placed_here
                    }
                };
                let regions = ws.module(ws.root).build.regions;
                diags.extend(dz_flow::no_heap::check(hir, table, &r, placed, regions));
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
                // Instantiation runs here rather than at codegen so that `dz check`
                // reports a runaway instantiation (DZ0536) too; it is a property of the
                // program, not of the C++ (spec §8.4).
                let instantiate = finished.clone();
                // The editor, and a command that makes no code, read instantiation only for
                // its diagnostics, and the standard library's own instances start from its
                // own bodies alone, so they are the same in every analysis and say nothing:
                // about a quarter of what instantiation took (T-0023, T-0025). A `std`
                // generic at one of the program's types is the program's module's instance,
                // found there.
                let diagnostics_only = mode == Mode::Editor || no_code;
                let instantiate = instantiate.or_else(|| {
                    diagnostics_only.then(|| {
                        ws.modules().map(|m| m.id).filter(|m| !ws.in_prelude_layer(*m)).collect()
                    })
                });
                let (table, hir) = (&checked.table, &checked.hir);
                // What instances build that only the main thread may (spec §22.5, T-1160), asked
                // where the checker has not already said it of what they are made from.
                let told = |d: &dz_diag::Diagnostic| {
                    d.code.is_some_and(|c| {
                        [
                            codes::MAIN_THREAD_NOT_DECLARED,
                            codes::MAIN_THREAD_FN_VALUE,
                            codes::MAIN_THREAD_NOT_IN_TRAIT,
                            codes::PARALLEL_MAIN_THREAD,
                        ]
                        .contains(&c)
                    })
                };
                let concerned = dz_mono::instances_concerned(&r, table);
                if concerned {
                    diags.extend(dz_mono::check_constructors(&r, table, hir));
                }
                let asks_instances = concerned
                    && !diags.iter().any(told)
                    && (!diagnostics_only || dz_mono::instances_suspected(&r, table, hir));
                let only_made = instantiate.as_ref();
                let making = || {
                    // Its instances are kept only where code is made from them.
                    let mut made = (diagnostics_only && asks_instances)
                        .then(|| dz_mono::monomorphize_only(&r, table, hir, only_made));
                    let m = if mode == Mode::Editor {
                        instantiation_kept(entry, &r, table, hir, only_made, &map)
                    } else if no_code {
                        // Making the instances asks for all that looking for what is wrong does,
                        // so where it had nothing to say, neither has that (T-1442).
                        made.take_if(|m| m.diagnostics.is_empty()).unwrap_or_else(|| {
                            let mut memo = dz_mono::Memo::default();
                            dz_mono::diagnose_only(&r, table, hir, only_made, &mut memo, None)
                        })
                    } else {
                        dz_mono::monomorphize_only(&r, table, hir, only_made)
                    };
                    let of_instances = asks_instances.then(|| {
                        let made = made.as_ref().unwrap_or(&m);
                        dz_mono::check_instances(&r, table, hir, made, only_made)
                    });
                    (m, of_instances)
                };
                let (flow, (m, of_instances)) = std::thread::scope(|scope| {
                    // At once with the check of the bodies: neither reads what the other finds
                    // (T-1501). What the editor keeps is this thread's.
                    let at_once = (mode != Mode::Editor).then(|| {
                        let thread = std::thread::Builder::new().stack_size(WORKER_STACK);
                        thread.spawn_scoped(scope, making).ok()
                    });
                    let flow = match only {
                        // The editor checks the same program again on every pause in typing, so
                        // it keeps each body's findings for the next time (T-0023).
                        None if mode == Mode::Editor => {
                            let (hir, table) = (&checked.hir, &checked.table);
                            ownership_kept(entry, &ws, hir, table, &r, &map, flags.as_ref())
                        }
                        _ => dz_flow::check_files(
                            &checked.hir,
                            &checked.table,
                            &r,
                            &map,
                            only.as_ref(),
                        ),
                    };
                    lap = timings.lap("ownership", lap);
                    let made = match at_once.flatten() {
                        Some(thread) => {
                            thread.join().unwrap_or_else(|p| std::panic::resume_unwind(p))
                        }
                        None => making(),
                    };
                    (flow, made)
                });
                let told_by_flow = flow.iter().any(told);
                flow_diags.extend(flow.iter().cloned());
                diags.extend(flow);
                let mut said = m.diagnostics.clone();
                if !told_by_flow {
                    said.extend(of_instances.into_iter().flatten());
                }
                timings.lap("instantiate generics", lap);
                flow_diags.extend(said.iter().cloned());
                diags.extend(said);
                mono = Some(m);
            }
            hir = Some(checked.hir);
            table = Some(checked.table);
        }
        resolution = Some(r);
    }

    // Names as written first, so `annotate`'s dedup also catches a mistake in a bound that
    // lifting copied onto a local declaration (D-0172).
    dz_macro::show_as_written(&lifted.names, &mut diags);
    dz_macro::show_as_written(&lifted.names, &mut flow_diags);
    dz_macro::annotate(&expansions, &map, &mut diags);
    diags.sort_by_position();
    let this = dz_project::compat::Version::this();
    dz_project::compat::note_older_modules(&ws, &map, this, &mut diags);
    Analysis {
        map,
        ws: Some(ws),
        files,
        expanded,
        expansions,
        local_uses: lifted.uses,
        resolution,
        hir,
        table,
        mono,
        placements,
        placed_later: std::cell::OnceCell::new(),
        placeable,
        finished,
        placed: placed_modules,
        flow_diags,
        diags,
        parsed_cleanly,
        timings,
        profile: options.profile,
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
    instances: dz_mono::Memo,
    /// When this project was last analysed on this thread, by [`KEPT_CLOCK`]: which one goes
    /// when the thread holds more than [`KEPT_PROJECTS`].
    used: u64,
}

/// How many projects a thread keeps. An editor has a few open; a test thread analyses every
/// program in `tests/run`, and kept them all: half a gigabyte a thread, eight gigabytes for
/// `tolerant.rs` on sixteen cores, which ran the machine out of memory.
const KEPT_PROJECTS: usize = 8;

/// `entry`'s kept project, made if this thread has none, dropping the one analysed longest
/// ago when the thread already holds [`KEPT_PROJECTS`].
fn with_kept<R>(entry: &Path, f: impl FnOnce(&mut Kept) -> R) -> R {
    let now = KEPT_CLOCK.get() + 1;
    KEPT_CLOCK.set(now);
    KEPT.with_borrow_mut(|projects| {
        if !projects.contains_key(entry) && projects.len() >= KEPT_PROJECTS {
            let oldest = projects.iter().min_by_key(|(_, k)| k.used).map(|(p, _)| p.clone());
            if let Some(oldest) = oldest {
                projects.remove(&oldest);
            }
        }
        let kept = projects.entry(entry.to_owned()).or_default();
        kept.used = now;
        f(kept)
    })
}

/// How many walks of `std`'s templates and the program's bodies the last editor instantiation
/// of `entry` asked again from what an earlier one kept, and how many it made (T-0023, T-0428).
#[doc(hidden)]
pub fn editor_instantiation_reuse(entry: &Path) -> (usize, usize) {
    KEPT.with_borrow(|projects| {
        projects.get(entry).map_or((0, 0), |k| (k.instances.replayed, k.instances.walked))
    })
}

/// Instantiation, for the editor: only its diagnostics, with what walks of `std`'s templates
/// and of the program's bodies asked for kept under the interface type checking found
/// (`dz_mono::Memo`, T-0023, T-0428).
fn instantiation_kept(
    entry: &Path,
    r: &Resolution,
    table: &dz_check::TypeTable,
    hir: &dz_hir::Hir,
    only: Option<&HashSet<ModuleId>>,
    map: &SourceMap,
) -> dz_mono::Mono {
    // Type checking keeps nothing for a process that analyses once, so there is no
    // interface to key on: nothing is kept here either.
    if ONCE.load(std::sync::atomic::Ordering::Relaxed) {
        return dz_mono::diagnose_only(r, table, hir, only, &mut dz_mono::Memo::default(), None);
    }
    with_kept(entry, |kept| {
        kept.instances.begin(kept.bodies.interface());
        dz_mono::diagnose_only(r, table, hir, only, &mut kept.instances, Some(map))
    })
}

thread_local! {
    static REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static KEPT: std::cell::RefCell<HashMap<std::path::PathBuf, Kept>> =
        std::cell::RefCell::new(HashMap::new());
    static KEPT_CLOCK: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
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
    LAYERS.with_borrow_mut(Vec::clear);
    SEEN.with_borrow_mut(HashMap::clear);
    PARSES.with_borrow_mut(HashMap::clear);
    WALKS.with_borrow_mut(Vec::clear);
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
    with_kept(entry, |kept| {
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

/// How many files' trees editor analyses on this thread have taken from an earlier one, and
/// how many name resolutions started from a layer an earlier one walked (T-0023): for the
/// tests that hold those to what parsing and resolving afresh give.
#[doc(hidden)]
pub fn parse_and_walk_reuses() -> (usize, usize) {
    (PARSES_REUSED.get(), WALKS_REUSED.get())
}

static ONCE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

static NO_CODE: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Say that this process generates no code, as `dz check` does: memory is placed only if
/// something asks ([`Analysis::placements`]), and no build chooses what to rebuild. Placement
/// reads every body, `std`'s included: 11 of a small program's ~90 ms (T-0025).
pub fn generates_no_code() {
    NO_CODE.store(true, std::sync::atomic::Ordering::Relaxed);
}

/// Say that this process analyses one program and exits, as `dz build` does. The standard
/// library's checked layer is then handed to that analysis rather than kept for a next one
/// on the thread, which never comes, and copied out of the cache: 5 ms of a small program's
/// build (T-0025). The language server, which analyses on every pause in typing, does not.
pub fn analyse_once() {
    ONCE.store(true, std::sync::atomic::Ordering::Relaxed);
}

static AGAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Say that this process builds one program each time it is edited, as `dz dev`'s compiler does
/// (T-1596). A build then keeps what the editor does on its thread for the next: the tree of each
/// file whose text is the same, and what type checking made of each body, while the interface is.
pub fn analyse_again() {
    AGAIN.store(true, std::sync::atomic::Ordering::Relaxed);
}

fn again() -> bool {
    AGAIN.load(std::sync::atomic::Ordering::Relaxed)
}

/// A layer the checker made on this thread, kept for the next analysis whose modules below
/// its end are the same (T-0023): the key says what they were made of, and the headers are
/// held so that an address in the key cannot be reused by another while the layer lives.
struct KeptLayer {
    end: u32,
    key: u64,
    layer: std::sync::Arc<dz_check::Layer>,
    _headers: Vec<std::sync::Arc<dz_project::cppimport::Header>>,
}

/// How many layers a thread keeps: a project's three and the standard library's alone, for
/// the editor; a test thread analysing many programs keeps those last made.
const KEPT_LAYERS: usize = 8;

thread_local! {
    static LAYERS: std::cell::RefCell<Vec<KeptLayer>> = const { std::cell::RefCell::new(Vec::new()) };
    /// The key each project's layer ends had in the last analysis of it on this thread, by
    /// its root manifest's path: what tells a layer being edited from one editing has left.
    static SEEN: std::cell::RefCell<HashMap<(u64, u32), u64>> =
        std::cell::RefCell::new(HashMap::new());
}

/// Where each layer kept on this thread ends, oldest first: for the tests that hold the
/// editor to keeping only layers editing has left (T-0023).
#[doc(hidden)]
pub fn kept_layer_ends() -> Vec<u32> {
    LAYERS.with_borrow(|kept| kept.iter().map(|k| k.end).collect())
}

/// How many layer ends [`SEEN`] remembers before it starts again: a test thread analyses
/// thousands of projects, the editor a handful.
const SEEN_ENDS: usize = 1024;

/// A layer end, what the modules below it are made of (see [`layer_keys`]), and the headers
/// among them.
type LayerKey = (u32, u64, Vec<std::sync::Arc<dz_project::cppimport::Header>>);

/// What resolving the uses below a layer end found, kept on this thread for the next
/// analysis whose modules below it are the same (T-0023), with the headers it was made from
/// held as [`KeptLayer`] holds them.
struct KeptWalk {
    key: u64,
    walked: std::sync::Arc<dz_resolve::WalkedLayer>,
    _headers: Vec<std::sync::Arc<dz_project::cppimport::Header>>,
}

thread_local! {
    static WALKS: std::cell::RefCell<Vec<KeptWalk>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Name resolution, starting from the deepest layer this thread resolved before for modules
/// made of the same things ([`layer_keys`]): `std` for every project, and every module but
/// the root while only the root is edited. Its bodies are then not walked again: on a
/// keystroke in hello, walking `std`'s was a third of the analysis. Each layer walked is
/// kept for the next; one costs a copy of its diagnostics and its files' imports, so even a
/// layer being edited is kept.
fn resolve(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    keys: Option<&[LayerKey]>,
) -> Resolution {
    let Some(keys) = keys else {
        return dz_resolve::resolve(ws, files);
    };
    let start = WALKS.with_borrow(|kept| {
        keys.iter().rev().find_map(|(end, key, _)| {
            kept.iter().find(|k| k.walked.end() == *end && k.key == *key).map(|k| k.walked.clone())
        })
    });
    if start.is_some() {
        WALKS_REUSED.set(WALKS_REUSED.get() + 1);
    }
    let mut made = Vec::new();
    let mut keep = |walked: dz_resolve::WalkedLayer| made.push(walked);
    let r = dz_resolve::resolve_from(ws, files, start.as_deref(), Some(&mut keep));
    WALKS.with_borrow_mut(|kept| {
        for walked in made {
            let Some((_, key, headers)) = keys.iter().find(|(e, _, _)| *e == walked.end()) else {
                continue;
            };
            kept.retain(|k| !(k.walked.end() == walked.end() && k.key == *key));
            kept.push(KeptWalk {
                key: *key,
                walked: std::sync::Arc::new(walked),
                _headers: headers.clone(),
            });
        }
        let over = kept.len().saturating_sub(KEPT_LAYERS);
        kept.drain(..over);
    });
    r
}

/// For each of `ws`'s layer ends, what the modules below it are made of, hashed, and the
/// headers among them: every module's name, manifest and dependencies, its `#if` flags, each
/// of its files (number, path and text), and for an imported header which import it is and
/// what its recipe vouches for. The same key means the same modules, files and symbols,
/// numbered the same, so a layer kept under it stands for checking them again.
fn layer_keys(
    ws: &Workspace,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    flags: Option<&cfg::Flags>,
) -> Vec<LayerKey> {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    format!("{:?}", ws.module(ws.root).build.type_info).hash(&mut h);
    let mut headers = Vec::new();
    let mut out = Vec::new();
    let ends = ws.layer_ends();
    for m in ws.modules() {
        m.name.hash(&mut h);
        m.manifest.0.hash(&mut h);
        map.try_get(m.manifest).map(|f| f.text()).hash(&mut h);
        flags.map(|f| f.on_for(m.id)).hash(&mut h);
        for d in &m.deps {
            (d.module.0, &d.alias, d.open, d.public, d.implicit).hash(&mut h);
        }
        if let Some(f) = &m.foreign {
            std::sync::Arc::as_ptr(&f.header).hash(&mut h);
            f.files.iter().map(|f| f.0).collect::<Vec<_>>().hash(&mut h);
            format!("{:?}", f.trust).hash(&mut h);
            headers.push(f.header.clone());
        }
        for pf in files.get(&m.id).into_iter().flatten() {
            pf.file.0.hash(&mut h);
            if let Some(source) = map.try_get(pf.file) {
                source.path().hash(&mut h);
                source.text().hash(&mut h);
            }
            // What its `#load`s read is part of what it says (spec §12.7).
            for l in map.loaded_by(pf.file) {
                l.path.hash(&mut h);
                l.bytes.as_deref().ok().hash(&mut h);
            }
        }
        if ends.contains(&(m.id.0 + 1)) {
            out.push((m.id.0 + 1, h.clone().finish(), headers.clone()));
        }
    }
    out
}

/// Type check in the workspace's layers, starting from the deepest one this thread checked
/// before for modules made of the same things (see [`dz_check::Layer`], [`layer_keys`]):
/// the standard library for every project, a project's imported headers until one of their
/// files changes on disk, and every module but the root while only the root is edited.
/// Each layer this check makes past where it started is kept for the next.
///
/// Per thread, not per process, because the checker's types share names through `Rc`; an
/// editor analyses on one thread, and a test running thousands of analyses on every core
/// pays for one standard library per core.
///
/// For the editor (`editor` is the project's entry), each function body whose text is
/// unchanged is also put back as the last analysis on this thread checked it, while the
/// program's interface is unchanged too (`dz_check::reuse`, T-0023).
fn check(
    ws: &Workspace,
    r: &Resolution,
    files: &HashMap<ModuleId, Vec<ParsedFile>>,
    map: &SourceMap,
    flags: Option<&cfg::Flags>,
    editor: Option<&Path>,
    keys: Option<&[LayerKey]>,
) -> dz_check::CheckResult {
    // One analysis and out: nothing is kept, and nothing is copied to be.
    let Some(keys) = keys else {
        return dz_check::check_from(ws, r, files, map, None);
    };
    let start = LAYERS.with_borrow(|kept| {
        keys.iter().rev().find_map(|(end, key, _)| {
            kept.iter().find(|k| k.end == *end && k.key == *key).map(|k| k.layer.clone())
        })
    });
    if start.is_some() {
        REUSED.set(REUSED.get() + 1);
    }
    // A layer whose modules changed since the last analysis of this project is being
    // edited: the next keystroke would change it again, and copying one out costs about
    // what checking `std` does, so the one made now is not kept, and one kept at that end
    // is dropped. It is kept again once an analysis finds it as the last one left it,
    // which is when editing has moved on. (Telling "being edited" by a layer that is
    // missing instead kept it on every other keystroke, since dropping one makes it so.)
    let project = {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        map.try_get(ws.module(ws.root).manifest).map(|f| f.path().to_owned()).hash(&mut h);
        h.finish()
    };
    let edited: Vec<u32> = SEEN.with_borrow_mut(|seen| {
        if seen.len() > SEEN_ENDS {
            seen.clear();
        }
        keys.iter()
            .filter(|(end, key, _)| seen.insert((project, *end), *key).is_some_and(|k| k != *key))
            .map(|(end, _, _)| *end)
            .collect()
    });
    LAYERS.with_borrow_mut(|kept| {
        kept.retain(|k| {
            !edited.contains(&k.end) || keys.iter().any(|(e, key, _)| *e == k.end && *key == k.key)
        })
    });
    let wanted = |end: u32| !edited.contains(&end);
    let mut made: Vec<dz_check::Layer> = Vec::new();
    let mut push = |layer: dz_check::Layer| made.push(layer);
    let keep: dz_check::Keep<'_> = (&wanted, &mut push);
    let result = match editor {
        Some(entry) => {
            let (salt, headers) = editor_salt(ws, flags);
            with_kept(entry, |kept| {
                kept.headers = headers;
                dz_check::check_from_reusing(
                    ws,
                    r,
                    files,
                    map,
                    start.as_deref(),
                    keep,
                    &mut kept.bodies,
                    salt,
                )
            })
        }
        None => dz_check::check_keeping(ws, r, files, map, start.as_deref(), keep),
    };
    LAYERS.with_borrow_mut(|kept| {
        for layer in made {
            let Some((end, key, headers)) = keys.iter().find(|(e, _, _)| *e == layer.end()) else {
                continue;
            };
            kept.retain(|k| !(k.end == *end && k.key == *key));
            kept.push(KeptLayer {
                end: *end,
                key: *key,
                layer: std::sync::Arc::new(layer),
                _headers: headers.clone(),
            });
        }
        let over = kept.len().saturating_sub(KEPT_LAYERS);
        kept.drain(..over);
    });
    result
}

/// The parsed tree of every standard-library file, by pseudo-path, from a process-wide cache,
/// shared by every analysis.
///
/// A tree holds byte offsets and no file ids, so one parse serves every source map it is
/// added to. A file that lexed or parsed with a diagnostic is not cached — those carry the
/// id they were reported against — and falls back to being parsed where it is used, where
/// the mistake is reported as usual (it would be a compiler bug either way).
///
/// Parsing runs on every core: the files are independent, and parsing them one after
/// another was 7 of the 10 ms a small program's build spent lexing and parsing. Each
/// analysis used to copy every tree, since the phases after parsing rewrite them in place;
/// they now copy only a file they rewrite (see [`ParsedFile::ast`]), which spared a sixth
/// of a `dz check` of hello and a twelfth of a keystroke on the roguelike (T-0025).
///
/// A process that analyses once keeps no cache, so the trees are that analysis's alone, and a
/// file rewritten is not copied first.
fn std_trees() -> HashMap<&'static str, std::sync::Arc<dz_ast::SourceFileAst>> {
    use std::sync::OnceLock;
    type Trees = HashMap<&'static str, std::sync::Arc<dz_ast::SourceFileAst>>;
    fn parse_all() -> Trees {
        on_every_core(dz_project::STD_SOURCES, |(path, text)| {
            let file = FileId(0);
            let lexed = dz_lex::lex(file, text);
            let parsed = dz_parse::parse(file, text, &lexed.tokens);
            (lexed.diagnostics.is_empty() && parsed.diagnostics.is_empty())
                .then(|| (*path, std::sync::Arc::new(parsed.ast)))
        })
        .into_iter()
        .collect()
    }
    if ONCE.load(std::sync::atomic::Ordering::Relaxed) {
        return parse_all();
    }
    static TREES: OnceLock<Trees> = OnceLock::new();
    TREES.get_or_init(parse_all).clone()
}

/// The tree of each file, with what is wrong in it: on every core, where there is text enough to be
/// worth the threads.
fn parse_all(
    map: &SourceMap,
    files: &[(ModuleId, usize, FileId)],
) -> Vec<(dz_ast::SourceFileAst, Diagnostics)> {
    let one = |id: FileId| {
        let mut diags = Diagnostics::new();
        let ast = parse(map.get(id).text(), id, &mut diags).0;
        (ast, diags)
    };
    let size: usize = files.iter().map(|(_, _, id)| map.get(*id).text().len()).sum();
    if files.len() < 2 || size < 100_000 {
        return files.iter().map(|(_, _, id)| one(*id)).collect();
    }
    let ids: Vec<(usize, FileId)> = files.iter().map(|(_, _, id)| *id).enumerate().collect();
    let mut made = on_every_core(&ids, |(n, id)| Some((*n, one(*id))));
    made.sort_unstable_by_key(|(n, _)| *n);
    made.into_iter().map(|(_, m)| m).collect()
}

/// `text` lexed and parsed, its mistakes added to `diags`; and whether it had none.
fn parse(text: &str, id: FileId, diags: &mut Diagnostics) -> (dz_ast::SourceFileAst, bool) {
    let lexed = dz_lex::lex(id, text);
    let parsed = dz_parse::parse(id, text, &lexed.tokens);
    let clean = lexed.diagnostics.is_empty() && parsed.diagnostics.is_empty();
    diags.extend(lexed.diagnostics);
    diags.extend(parsed.diagnostics);
    (parsed.ast, clean)
}

/// How many files' trees the editor keeps on a thread before it starts again: a project is
/// a few hundred files at most, a test thread analyses thousands.
const PARSES_KEPT: usize = 4096;

thread_local! {
    static PARSES_REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    static WALKS_REUSED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// The tree each file parsed to without a mistake, by its path, with the text it was.
    static PARSES: std::cell::RefCell<HashMap<std::path::PathBuf, (String, std::sync::Arc<dz_ast::SourceFileAst>)>> =
        std::cell::RefCell::new(HashMap::new());
}

/// `text`'s tree, for the editor: the one the last analysis on this thread parsed it to,
/// when the file at `path` is unchanged since, and otherwise parsed. A keystroke changes one
/// file, and every other is the same text, so the same tree (T-0023): a tree holds no file
/// id, and only one without a mistake is kept, since a mistake names the file it is in.
fn parsed_kept(
    path: &Path,
    text: &str,
    id: FileId,
    diags: &mut Diagnostics,
) -> std::sync::Arc<dz_ast::SourceFileAst> {
    let kept = PARSES.with_borrow(|kept| {
        kept.get(path).filter(|(was, _)| was == text).map(|(_, ast)| ast.clone())
    });
    if let Some(ast) = kept {
        PARSES_REUSED.set(PARSES_REUSED.get() + 1);
        return ast;
    }
    let (ast, clean) = parse(text, id, diags);
    let ast = std::sync::Arc::new(ast);
    PARSES.with_borrow_mut(|kept| {
        if !clean {
            kept.remove(path);
            return;
        }
        if kept.len() >= PARSES_KEPT {
            kept.clear();
        }
        kept.insert(path.to_owned(), (text.to_owned(), ast.clone()));
    });
    ast
}

/// Resolution reports a dependency no `::` path names (DZ0313), but a call can reach one
/// without a path: `value.show()`, where `show` is a trait the dependency declares, or a
/// method of a type it declares whose value came from elsewhere. The checker resolved every
/// call, so a module whose bodies call into the dependency's declarations uses it, and its
/// warning is withdrawn (spec §3.2, T-0026). Read from the checked tree, so resolution and
/// checking stay pure functions of their input (invariant 3).
///
/// One named in a branch this build leaves out, `#if OS_WEB` on the desktop, is used by the
/// build that has it, so it is no dependency to remove (T-1104).
fn withdraw_used_dependencies(
    r: &Resolution,
    hir: &dz_hir::Hir,
    map: &SourceMap,
    dropped: &[cfg::Dropped],
    diags: &mut Diagnostics,
) {
    if r.unused_deps.is_empty() {
        return;
    }
    let elsewhere = |u: &dz_resolve::UnusedDep| {
        let key = map.get(u.manifest).text().get(u.span.range()).unwrap_or_default();
        let key = key.trim_matches('"');
        dropped.iter().filter(|(module, ..)| *module == u.module).any(|(_, file, span)| {
            let text = map.get(*file).text().get(span.range()).unwrap_or_default();
            let tokens = dz_lex::lex(*file, text).tokens;
            tokens.windows(2).any(|w| {
                w[0].kind == dz_lex::TokenKind::Ident
                    && w[1].kind == dz_lex::TokenKind::ColonColon
                    && text.get(w[0].span.range()) == Some(key)
            })
        })
    };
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
        .filter(|u| used.contains(&(u.module, u.target)) || elsewhere(u))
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
                // A file that stopped its parser is not one the project does without.
                Ok(thread) => thread.join().unwrap_or_else(|p| std::panic::resume_unwind(p)),
                Err(done) => done,
            })
            .collect()
    })
}
