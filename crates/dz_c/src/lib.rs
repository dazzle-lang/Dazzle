//! C11 code generation, Dazzle's output (T-0338, D-0145).
//!
//! It replaced the C++ backend, `dz_cpp` (removed in T-0342), without copying it: almost
//! every line there was shaped by what C++ does by itself (destructors, references, methods,
//! templates), so `dz_c` reads the checked and instantiated program and does those things
//! itself.
//!
//! **What it emits.** Every function each module declares, `std`'s included, called or not,
//! and each generic one at each set of arguments a call reaches it with, from the concrete
//! bodies `dz_mono` made. Standard C11 with no GNU extensions, so that any C compiler takes
//! it, TCC and MSVC included.
//!
//! **How it is laid out** (T-0348): a file per module of the functions it declares,
//! `<module>.c`, and one of the generic instances its code is the first, in a fixed order of
//! modules, to need, `<module>.inst.c`; `dz_glue.c` for what is made per type and keeps state,
//! the trait tables, the statics and `main`. There is no header of the program's: each file
//! declares the functions, tables and statics it names, and defines the types it names, and
//! names a string literal by its text. So each module's files are a pure function of its own
//! code, what it uses and the build's options: an edit to one body changes that module's
//! file and nothing else.
//!
//! **What it leaves out** (the prototype's limits, T-0338): whatever it meets that it does
//! not handle yet is listed by [`Emitted::unsupported`], and the build stops there.

use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::fmt::Write;

use dz_check::{ItemSig, TypeTable};
use dz_hir::ty::Ty;
use dz_hir::{Body, BodyOwner, Hir};
use dz_project::{ModuleId, Workspace};
use dz_resolve::{Resolution, SymbolId};
use dz_span::SourceMap;

mod dyns;
mod effects;
mod events;
mod fast;
mod glue;
mod header;
mod hot;
mod ir;
mod layout;
mod lower;
mod moved;
mod names;
mod notes;
mod num;
mod pieces;
mod poly;
mod reflect;
mod reload;
mod runtime;
mod shape;
pub mod sizes;
mod types;
mod wrap;

pub use layout::Layout;
pub use lower::OUT_SUFFIX;
pub use names::{foreign_field, is_temporary};
pub use pieces::prelude;
use pieces::Program;
pub use pieces::{location_line, FnPiece, Helper, Pieces, Program as ProgramText};
pub use types::TypeDef;
use types::Types;
pub use wrap::{units as wrapper_units, wrapped_elsewhere, Unit as WrapperUnit};

/// The runtime's header and its source, which the Cranelift backend reads and has compiled
/// (T-0343, `dz_clif`).
pub fn runtime_header() -> &'static str {
    runtime::RT_H
}

/// See [`runtime_header`].
pub fn runtime_source() -> &'static str {
    runtime::RT_C
}

/// A region's site, as the region stack sees it (`ScopeArena::m_site`): a hash of `key`,
/// `module:path/in/module:line:column` of where the region's block starts, odd so it is never
/// 0. Public so a test can say which of a program's sites share a slot of the stack's table
/// (`tests/region_sites.rs`, T-0554).
pub fn region_site(key: &str) -> u64 {
    let hash = key
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325u64, |h, b| (h ^ b as u64).wrapping_mul(0x0100_0000_01b3));
    (hash & 0xffff_ffff) | 1
}

pub struct Emitted {
    /// Each file's name, relative to the output directory, and its text.
    pub files: Vec<(String, String)>,
    /// The `.c` files to compile.
    pub sources: Vec<String>,
    /// Why the program cannot be built: no `main` (DZ0802), or what it uses that the C
    /// backend does not build yet (DZ0801), once each.
    pub diagnostics: dz_diag::Diagnostics,
    /// Every piece the files were put together from, which the next build that lowers only
    /// some modules takes the others' from (T-0349).
    pub store: Store,
    /// Each module lowered, and a fingerprint of what its callers' C reads of it beyond its
    /// signatures.
    pub facts: Vec<(ModuleId, u64)>,
    /// The program reads the type table, whose numbering is the whole program's: a build
    /// lowers every module of it.
    pub reflects: bool,
    /// Where each piece lowered is in the files, for the next build to put its texts in alone
    /// (T-0424); none when the next build could not.
    pub layout: Option<Layout>,
    /// A library's header for C, its file's name and its text (spec §15.5, T-0083). Not one of
    /// `files`, which the C the build compiles is made of.
    pub header: Option<(String, String)>,
}

/// The pieces as the store keeps them (T-0424): those lowered, and the rest, which a build
/// that put only its texts in leaves as the last build wrote them (`None`).
#[derive(Default)]
pub struct Store {
    pub rest: Option<Pieces>,
    pub lowered: Pieces,
    /// The functions lowered whose C holds a type's number in the type table, which is this
    /// program's: every other piece is the same in a program that numbers types otherwise.
    pub type_readers: HashSet<String>,
}

/// What is being built (spec §19 M14, M15): the program, or the binary `dz test` or
/// `dz bench` drives. They share every declaration and body; they differ at the edges, where
/// a program must not carry its tests and a test binary has no use for the program's `main`.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// The program: `#[test]` and `#[bench]` functions left out, the root's `main` the entry.
    #[default]
    Program,
    /// The test binary: `#[test]` functions kept, and a runner over them as the entry.
    Tests,
    /// The benchmark binary, the same way for `#[bench]`.
    Benches,
}

/// A body to lower: the checker's or an instance's, borrowed, or one made here, shared.
/// Never a copy: a body is asked for, looked up by every call to it and lowered, and copying
/// it each time was a third of emitting a large program's C from clean (T-0403).
#[derive(Clone)]
pub(crate) enum BodyRef<'a> {
    Borrowed(&'a Body),
    Made(std::rc::Rc<Body>),
}

impl std::ops::Deref for BodyRef<'_> {
    type Target = Body;
    fn deref(&self) -> &Body {
        match self {
            BodyRef::Borrowed(b) => b,
            BodyRef::Made(b) => b,
        }
    }
}

impl<'a> From<&'a Body> for BodyRef<'a> {
    fn from(b: &'a Body) -> Self {
        BodyRef::Borrowed(b)
    }
}

impl From<Body> for BodyRef<'_> {
    fn from(b: Body) -> Self {
        BodyRef::Made(std::rc::Rc::new(b))
    }
}

/// A function to emit: its C name and the concrete body it is made from.
struct Request<'a> {
    name: String,
    body: BodyRef<'a>,
    /// The file it goes in: its module's, or its module's instances file.
    file: String,
    /// The body is a method whose receiver is passed by pointer.
    kind: FnKind,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum FnKind {
    Plain,
}

/// What was answered of each type, by its name.
type Answers = HashMap<Option<SymbolId>, Vec<(Ty, bool)>>;

pub struct Gen<'a> {
    ws: &'a Workspace,
    res: &'a Resolution,
    table: &'a TypeTable,
    hir: &'a Hir,
    mono: &'a dz_mono::Mono,
    map: &'a SourceMap,
    types: Types,
    queue: VecDeque<Request<'a>>,
    /// The functions asked for, by C name, and what each is ([`Gen::what`]).
    requested: HashMap<String, u64>,
    /// Every body asked for, by C name, so a call can read its callee's parameters.
    bodies: HashMap<String, BodyRef<'a>>,
    /// Prototypes of every function, so any may call any.
    protos: Vec<String>,
    /// Each function's file, name, definition and prototype.
    defs: Vec<(String, String, String, String)>,
    /// The bodies written `#[inline]`, by file and span (spec §12.8).
    inline_spans: HashSet<(dz_span::FileId, dz_span::Span)>,
    /// The C names of the functions each file that calls one has a `static inline` copy of:
    /// those written `#[inline]`, and in an optimised build those the C++ output defines in
    /// its headers (see `copied_body`).
    inline_names: HashSet<String>,
    /// The bodies written `#[inline]` that an optimised build forces inline, and the C names
    /// of the functions lowered from them.
    forced_spans: HashSet<(dz_span::FileId, dz_span::Span)>,
    forced_names: HashSet<String>,
    /// The functions and methods small as written (`lower::small_body`), which an optimised
    /// build copies into each file that calls them (`copied_body`, T-0523). Judged on the body
    /// written, not on each instance, whose packs are expanded: `seek` of the ECS query is 29
    /// expressions written and 45 in a two-component instance.
    small_spans: HashSet<(dz_span::FileId, dz_span::Span)>,
    /// An optimised build: each file has copies of more than `#[inline]` functions.
    optimized: bool,
    /// Whether a sum that does not fit its type stops the program, whoever wrote it: in a debug
    /// build, and in any with the root's `check_overflow` (spec §5.1, D-0063). Without it a
    /// module's own may still say so of its code.
    checks_overflow: bool,
    /// A shipping build: each file has copies of the generic instances it calls too.
    copy_instances: bool,
    /// Where the compiler placed each allocating call's memory (spec §14.6), when regions
    /// are on: `None` builds everything on the heap.
    placements: Option<&'a dz_flow::placement::Placements>,
    /// The natives (`extern fn` of `std`) the program calls, by name.
    natives: HashSet<String>,
    /// Which `Rc`s count with atomics, for `counted_across_threads(T)` (spec §22.4).
    shared_counts: dz_check::SharedCounts,
    /// Which functions may replace an `Rc` handle that is not their own, for the guards left out
    /// (spec §14.5, T-1365).
    handle_writes: std::sync::Arc<dz_flow::rc_writes::RcWrites>,
    /// Drop glue and other helpers made per type, by name.
    helpers: HashSet<String>,
    /// The drop glue of types whose drop runs only `std`'s code (`drop_is_std_only`): on a
    /// reset value it does nothing a program can see, so `moved` may leave it out.
    silent_drops: HashSet<String>,
    /// The root project's folder as the disk names it, asked once; `None` within for none there.
    root_on_disk: Option<Option<std::path::PathBuf>>,
    /// What `drop_is_std_only` answered of each type it was asked of: it goes through all a type
    /// holds, and is asked at every write (T-1505). By the type's name, `None` for one with none.
    std_drops: std::cell::RefCell<Answers>,
    /// The default functions of large structs, `dz_default__T()`, which also have a form
    /// that builds the default in place, `dz_default__T__o(T*)` (`glue::default_except`).
    pub in_place_defaults: HashSet<String>,
    /// Functions made from one expression of another body, a default argument's: their
    /// value is their root, as a constant's is.
    value_fns: HashSet<String>,
    helper_protos: String,
    helper_defs: String,
    /// The trait tables, after the functions they point at are declared.
    vtable_defs: String,
    /// What the backend does not build yet, and where, when it knows.
    unsupported: Vec<(String, Option<(dz_span::FileId, dz_span::Span)>)>,
    /// The root module, when it has no `main` to build a program around.
    no_start: Option<String>,
    /// String literals, deduplicated.
    strings: HashMap<Vec<u8>, String>,
    /// Each file's path as a location names it (`Gen::location_path`).
    location_paths: HashMap<dz_span::FileId, String>,
    /// Each literal's name and its text as C writes it.
    string_texts: HashMap<String, String>,
    /// Source locations, by name, each as its initialiser (`Gen::location`).
    locations: HashMap<String, String>,
    /// Each C function's locations so far, by what each says (`Gen::location`).
    location_names: HashMap<String, HashMap<String, String>>,
    line_directives: bool,
    /// The program's `static`s, and the statements that set them before `main`.
    statics: String,
    /// Every static: its getter, and what drops it at exit, if anything does.
    static_list: Vec<(SymbolId, String, Option<String>)>,
    /// What reloads each static that has anything to, in a program whose code can be swapped.
    static_reloads: Vec<(SymbolId, String)>,
    /// The statics C sets itself, to constants (`lower::constant_static`): their C names,
    /// their definitions in `dz_glue.c`, and their declarations in the header.
    constant_statics: HashSet<String>,
    static_globals: String,
    static_externs: Vec<String>,
    /// The types `typeof` has named, for the type table (spec §13).
    reflect: reflect::Reflection,
    /// The C types whose values hold a `const` member of a C header's, and the function that
    /// stores each (`Gen::put`).
    const_stores: HashMap<String, String>,
    /// Resets being made, and those found to be all zero (`reset_fn`).
    resets_zero: HashSet<String>,
    /// `Allocator`, whose handle is one word (D-0103, `dyns.rs`), and the structs that
    /// implement it, each holding its table as its first field.
    thin: Option<SymbolId>,
    thin_impls: HashSet<SymbolId>,
    /// What C++ headers declare, by symbol: their module and index there (`wrap.rs`).
    wrapped: HashMap<SymbolId, (ModuleId, usize)>,
    /// The structs C sees in the header of the library being built (spec §15.5), which keep
    /// no owner arena (`arena_fields`). Empty for a program.
    crossing: HashSet<SymbolId>,
    /// The `#[test]` and `#[bench]` functions this build leaves out (`Mode`).
    excluded: HashSet<SymbolId>,
    /// The modules whose own bodies are lowered, when not all: another's are asked for by
    /// name, and their text is in the module's record (T-0349).
    lower_only: Option<HashSet<ModuleId>>,
    /// What fills bytes a correct program never reads again, a union's old payload and a
    /// moved-from local's, with `0xDD` (T-0371): `DZ_SCRUB`, which only the checking build
    /// defines to do it, or `DZ_SCRUB_TRACKED`, which always does, under memory tracking.
    scrub: &'static str,
    /// `dz build --profile` (T-0510): where the report goes, and that every function but an
    /// `#[inline]` one is timed.
    profile: Option<String>,
    /// Each static of literals in a build whose code can be swapped, by its name: its C type, and
    /// whether each thread has its own (`hot.rs`).
    hot_places: HashMap<String, (String, bool)>,
    /// Those statics, and the others, as the library says them.
    hot_statics: Vec<hot::HotStatic>,
    /// Each function that is a value, with its type, and each table of functions.
    hot_fns: Vec<(String, Ty)>,
    hot_tables: Vec<hot::HotTable>,
}

/// `text` as the inside of a C string literal: quotes and backslashes escaped, and every byte
/// outside printable ASCII as an octal escape, a digit after one starting a literal of its
/// own, as `Gen::string_literal` does (`cl.exe`'s C4125).
fn c_string_text(text: &str) -> String {
    let mut out = String::new();
    let mut octal = false;
    for b in text.bytes() {
        if octal && b.is_ascii_digit() {
            out.push_str("\" \"");
        }
        octal = false;
        match b {
            b'"' => out.push_str("\\\""),
            b'\\' => out.push_str("\\\\"),
            0x20..=0x7e => out.push(b as char),
            _ => {
                out.push_str(&format!("\\{b:03o}"));
                octal = true;
            }
        }
    }
    out
}

impl<'a> Gen<'a> {
    /// A generator that has read nothing of the program's bodies: what [`lower`] starts
    /// from, and all that laying out a type needs (`sizes`, T-0071).
    fn new(
        ws: &'a Workspace,
        res: &'a Resolution,
        table: &'a TypeTable,
        hir: &'a Hir,
        mono: &'a dz_mono::Mono,
        map: &'a SourceMap,
        placements: Option<&'a dz_flow::placement::Placements>,
    ) -> Gen<'a> {
        // The checker lets only a plain struct implement `Allocator` (DZ0587): never generic,
        // with no base and no `virtual`.
        let thin = res.lookup(res.prelude, "Allocator");
        let thin_impls = table
            .impls()
            .iter()
            .filter(|imp| Some(imp.trait_ref.trait_sym) == thin)
            .filter_map(|imp| match &imp.self_ty {
                Ty::Named { sym, args } if args.is_empty() => Some(*sym),
                _ => None,
            })
            .collect();
        Gen {
            ws,
            res,
            table,
            hir,
            mono,
            map,
            types: Types::default(),
            queue: VecDeque::new(),
            requested: HashMap::new(),
            bodies: HashMap::new(),
            protos: Vec::new(),
            defs: Vec::new(),
            inline_spans: HashSet::new(),
            inline_names: HashSet::new(),
            forced_spans: HashSet::new(),
            forced_names: HashSet::new(),
            small_spans: HashSet::new(),
            optimized: false,
            checks_overflow: true,
            copy_instances: false,
            placements,
            natives: HashSet::new(),
            shared_counts: Default::default(),
            handle_writes: Default::default(),
            helpers: HashSet::new(),
            silent_drops: HashSet::new(),
            in_place_defaults: HashSet::new(),
            value_fns: HashSet::new(),
            helper_protos: String::new(),
            helper_defs: String::new(),
            vtable_defs: String::new(),
            unsupported: Vec::new(),
            no_start: None,
            strings: HashMap::new(),
            location_paths: HashMap::new(),
            string_texts: HashMap::new(),
            locations: HashMap::new(),
            location_names: HashMap::new(),
            line_directives: false,
            statics: String::new(),
            static_list: Vec::new(),
            static_reloads: Vec::new(),
            constant_statics: HashSet::new(),
            static_globals: String::new(),
            static_externs: Vec::new(),
            reflect: Default::default(),
            resets_zero: HashSet::new(),
            const_stores: HashMap::new(),
            root_on_disk: None,
            std_drops: std::cell::RefCell::default(),
            thin,
            thin_impls,
            wrapped: wrap::wrapped_symbols(ws, res),
            crossing: if ws.module(ws.root).is_library() {
                let own: Vec<SymbolId> = (table.exports.iter().copied())
                    .filter(|s| res.symbol(*s).module == ws.root)
                    .collect();
                dz_check::crossing(table, res, &own)
            } else {
                HashSet::new()
            },
            excluded: HashSet::new(),
            lower_only: None,
            // `std` declares its tracker only under `TRACK_MEMORY` (spec §14.2), the one sign
            // here that the build tracks memory: a flag on the command line or the manifest.
            scrub: if res.lookup(res.prelude, "TRACKER").is_some() {
                "DZ_SCRUB_TRACKED"
            } else {
                "DZ_SCRUB"
            },
            profile: None,
            hot_places: HashMap::new(),
            hot_statics: Vec::new(),
            hot_fns: Vec::new(),
            hot_tables: Vec::new(),
        }
    }
}

/// Lowers the modules `lower_only` holds, or every module, to pieces (T-0349); the files
/// are put together from them by [`put_together`] or [`Lowered::spliced`]. `kept_hot` is
/// [`Pieces::kept_hot`] of the modules it does not hold.
#[allow(clippy::too_many_arguments)]
pub fn lower(
    ws: &Workspace,
    res: &Resolution,
    table: &TypeTable,
    hir: &Hir,
    mono: &dz_mono::Mono,
    map: &SourceMap,
    files: &HashMap<ModuleId, Vec<dz_resolve::ParsedFile>>,
    line_directives: bool,
    optimized: bool,
    copy_instances: bool,
    placements: Option<&dz_flow::placement::Placements>,
    mode: Mode,
    lower_only: Option<&HashSet<ModuleId>>,
    profile: Option<&str>,
    kept_hot: &BTreeMap<String, String>,
) -> Lowered {
    // Those of the project's own modules: a library's run in its own project (spec §17.3).
    let harnessed: Vec<SymbolId> = match mode {
        Mode::Program => &[][..],
        Mode::Tests => &table.tests,
        Mode::Benches => &table.benches,
    }
    .iter()
    .filter(|s| ws.is_the_projects(res.symbol(**s).module))
    .copied()
    .collect();
    let excluded = table
        .tests
        .iter()
        .chain(&table.benches)
        .filter(|s| !harnessed.contains(s))
        // One with parameters is called by the test that `dz test` wrote for it.
        .chain(
            table
                .value_tests
                .iter()
                .filter(|s| mode != Mode::Tests || !ws.is_the_projects(res.symbol(**s).module)),
        )
        .copied()
        .collect();
    // A body with a `#for` over a type's fields is read as instantiation wrote it out.
    let written: Hir;
    let mut unrolled = mono.by_module.values().flat_map(|m| &m.unrolled).peekable();
    let hir = if unrolled.peek().is_some() {
        written = hir.with(unrolled);
        &written
    } else {
        hir
    };
    let mut g = Gen::new(ws, res, table, hir, mono, map, placements);
    g.excluded = excluded;
    g.line_directives = line_directives;
    g.optimized = optimized;
    g.checks_overflow = !optimized || ws.module(ws.root).build.check_overflow;
    g.copy_instances = copy_instances;
    g.lower_only = lower_only.cloned();
    g.profile = profile.map(str::to_owned);
    g.inline_spans = inline_fns(files.values().flatten());
    g.small_spans = hir
        .bodies()
        .filter(|(_, b)| {
            lower::small_body(b)
                && matches!(
                    b.owner,
                    BodyOwner::Fn(_)
                        | BodyOwner::Method { .. }
                        | BodyOwner::Ctor { .. }
                        | BodyOwner::ImplMethod { .. }
                )
        })
        .map(|(_, b)| (b.file, b.span))
        .collect();
    g.shared_counts = dz_check::SharedCounts::of(table, hir);
    g.handle_writes =
        std::sync::Arc::new(dz_flow::rc_writes::RcWrites::of_handles(hir, table, res));
    let root = ws.root;
    let all_types = ws.module(root).build.type_info == dz_project::TypeInfo::All;
    g.reflect.by_name = ws.hot;
    reflect::read_facts(&mut g, files, all_types);
    // The program's events, or each test or benchmark with the name it is run by, qualified
    // by its module so two modules may each have a `roundtrips` (spec §3.2).
    let mut harness: Vec<(String, String)> = Vec::new();
    let entry = if mode == Mode::Program {
        let entry = res.lookup(root, dz_ast::EVENT_START).and_then(|sym| g.fn_name(sym, &[]));
        if entry.is_none() && !ws.module(root).is_library() {
            g.no_start = Some(ws.module(root).name.clone());
        }
        entry
    } else {
        for &sym in &harnessed {
            let name = g.path_of(sym);
            if let Some(c) = g.fn_name(sym, &[]) {
                harness.push((name, c));
            }
        }
        if mode == Mode::Benches {
            g.natives.insert("monotonic_nanos".to_owned());
        }
        None
    };
    // Every module is emitted whole, as the C++ build emits it: every function it declares,
    // called or not, so that a module's file is the same size under either backend and an edit
    // is measured like for like (T-0338). `std` too, so that its files depend on nothing in
    // the program and can be kept, and shared, from one build to the next (T-0348). Only the
    // modules `lower_only` chooses are lowered; the others' pieces are `kept` (T-0349).
    let lowered: Vec<ModuleId> = (0..ws.modules().count())
        .map(|i| ModuleId(i as u32))
        .filter(|&m| ws.module(m).foreign.is_none())
        .filter(|m| lower_only.is_none_or(|l| l.contains(m)))
        .collect();
    g.request_modules(&lowered);
    // Every static of the program is built and dropped, read or not: its value may run
    // code, a `drop` that reports at exit, say (spec §7.7).
    let order = static_order(ws, res, hir);
    for &sym in &order {
        let ty = match table.get(sym) {
            Some(ItemSig::Static(t)) => t.clone(),
            _ => continue,
        };
        let _ = g.static_place(sym, &ty);
    }
    g.build_constants();
    g.forced_spans = forced_inline(hir, &g.inline_spans);
    let runs = mode == Mode::Program && !ws.module(root).is_library();
    let events = if runs { g.events() } else { None };
    // What reloads the state, asked for while there are functions still to lower (`hot_tail`).
    if let Some(e) = events.as_ref().filter(|_| ws.hot) {
        g.reload_glue(&e.state);
    }
    let shapes = events.as_ref().filter(|_| ws.hot).map(|e| g.hot_shapes(&e.state));
    // As they were asked for, and those they ask for after them; all there are at a time, so that
    // what is found of a body alone is found on several threads (T-1505).
    while !g.queue.is_empty() {
        let asked: Vec<Request<'_>> = std::mem::take(&mut g.queue).into();
        let bodies: Vec<&Body> = asked.iter().map(|r| &*r.body).collect();
        let unguarded = lower::unguarded(&g, &bodies);
        for (req, unguarded) in asked.into_iter().zip(unguarded) {
            g.function(req, unguarded);
            g.define_pending();
        }
    }
    let mut hot_notes: BTreeMap<String, String> = BTreeMap::new();
    for (f, ty) in &g.hot_fns {
        hot_notes.insert(hot::slot_of(f), g.note_of_fn(f, ty));
    }
    for t in &g.hot_tables {
        hot_notes.insert(t.name.clone(), g.note_of_table(t));
    }
    let noted = g.read_notes(kept_hot);
    // What the runtime asks a library whose code can be swapped for names more of the program.
    let hot = events
        .as_ref()
        .filter(|_| ws.hot)
        .map(|e| g.hot_tail(e, shapes.unwrap_or_default()))
        .unwrap_or_default();
    // The type table, once every `typeof` is known; the types it holds are defined with the
    // rest.
    let type_table = reflect::table(&mut g);
    g.define_pending();

    // What lowering made, by name (`pieces.rs`): the files are put together from it alone.
    let mut fresh = Pieces { hot: hot_notes, ..Pieces::default() };
    let defs = std::mem::take(&mut g.defs);
    // Finding a text's words is most of making its piece, so the threads share it (T-1505): a
    // few bytes of C are about what an expression is.
    let words = dz_span::share::on_each(
        &defs,
        |(_, _, def, _)| def.len() / 16,
        |(_, _, def, proto)| pieces::words_of(proto, def),
    );
    for ((file, name, def, proto), words) in defs.into_iter().zip(words) {
        let inline = if !g.inline_names.contains(&name) {
            0
        } else if g.forced_names.contains(&name) {
            2
        } else {
            1
        };
        let instance = file.ends_with(".inst.c");
        let module = file.trim_end_matches(".c").trim_end_matches(".inst").to_owned();
        fresh.fns.insert(name, FnPiece { module, instance, proto, def, inline, words });
    }
    let mut helper_protos: BTreeMap<String, String> = BTreeMap::new();
    for line in g.helper_protos.lines() {
        if let Some(n) = declared_name(line) {
            helper_protos.insert(n.to_owned(), line.to_owned());
        }
    }
    for (name, def, copied) in split_helpers(&g.helper_defs, &g.statics) {
        let proto = helper_protos.remove(&name).unwrap_or_default();
        fresh.helpers.insert(name, Helper::new(proto, def, copied));
    }
    for (name, proto) in helper_protos {
        fresh.helpers.insert(name, Helper::new(proto, String::new(), false));
    }
    for line in g.vtable_defs.lines() {
        let line = line.strip_prefix("static ").unwrap_or(line);
        let decl = line.split_once(" = ").map(|(d, _)| format!("{d};"));
        if let Some(name) = decl.as_deref().and_then(declared_name) {
            fresh.tables.insert(name.to_owned(), line.to_owned());
        }
    }
    for n in &g.natives {
        match runtime::native_proto(n) {
            Some(p) => {
                fresh.natives.insert(format!("dz_native_{n}"), p.to_owned());
            }
            None => g.unsupported.push((format!("the native function `{n}`"), None)),
        }
    }
    fresh.types = std::mem::take(&mut g.types.defs).into_iter().collect();
    fresh.strings = std::mem::take(&mut g.string_texts).into_iter().collect();
    fresh.locations = std::mem::take(&mut g.locations).into_iter().collect();

    // What a module's callers' C reads of it beyond its signatures (T-0349): each function's
    // out form, whether it takes a result placement, and the text of the ones copied into
    // their callers. A module lowered again whose facts changed has every kept module above
    // it lowered again too.
    let mut records = Vec::new();
    for &m in &lowered {
        let stem = module_stem(&ws.module(m).name);
        let mut facts = String::new();
        for (name, f) in fresh.fns.iter().filter(|(_, f)| f.module == stem && !f.instance) {
            let out = match g.out_form(name) {
                None => 0u8,
                Some(lower::OutKind::Value) => 1,
                Some(lower::OutKind::Fallible) => 2,
            };
            let _ = writeln!(facts, "{name} {out} {}", u8::from(g.named_takes_result(name)));
            if f.inline != 0 {
                facts.push_str(&f.def);
            }
        }
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for b in facts.bytes() {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01B3);
        }
        records.push((m, h));
    }

    // Built in `static_order`; dropped in reverse, after `main` returns or on `exit`.
    let rank: HashMap<SymbolId, usize> = order.iter().enumerate().map(|(i, s)| (*s, i)).collect();
    let mut list = g.static_list.clone();
    list.sort_by_key(|(sym, ..)| rank.get(sym).copied().unwrap_or(usize::MAX));
    // A thread's own statics, dropped as it ends (spec §7.7): the runtime calls this from
    // every thread that built one, but the main thread, whose go with the rest at exit.
    let of_library = if ws.hot { "static " } else { "" };
    let mut tail = format!("\n{of_library}void dz_thread_statics_drop(void) {{\n");
    for (sym, _, drop) in list.iter().rev() {
        if let (true, Some(d)) = (g.table.is_thread_local(*sym), drop) {
            let _ = writeln!(tail, "    {d}");
        }
    }
    tail.push_str("}\n");
    let library = mode == Mode::Program && ws.module(root).is_library();
    if entry.is_some() || library || ws.hot || mode != Mode::Program {
        tail.push_str("\nstatic void dz_statics_init(void) {\n");
        for (_, get, _) in &list {
            let _ = writeln!(tail, "    (void){get}();");
        }
        tail.push_str(
            "}\n\nstatic void dz_statics_drop(void) {\n    if (!dz_statics_unused()) { return; }\n",
        );
        for (_, _, drop) in list.iter().rev() {
            if let Some(d) = drop {
                let _ = writeln!(tail, "    {d}");
            }
        }
        tail.push_str("}\n");
    }
    if ws.hot && mode == Mode::Program {
        let mut reloads = g.static_reloads.clone();
        reloads.sort_by_key(|(sym, _)| rank.get(sym).copied().unwrap_or(usize::MAX));
        let reloads: String = reloads.iter().map(|(_, r)| format!("    {r}\n")).collect();
        if !reloads.is_empty() {
            let _ = write!(tail, "\nstatic void dz_statics_reload(void) {{\n{reloads}}}\n");
        }
        tail.push_str(&hot);
    } else if library {
        let text = g.library_tail(entry.as_deref());
        tail.push_str(&text);
    } else if let Some(events) = &events {
        // A program that names `files` starts in its own folder, where they are (spec §3.1).
        let home = if g.ws.module(g.ws.root).build.files.is_empty() {
            ""
        } else {
            "    dz_process_start_at_home();\n"
        };
        // The profiler's report is written after everything registered later has run (T-0511).
        let profile = if g.profile.is_some() { "    dz_prof_begin();\n" } else { "" };
        let (above, run) = Gen::run_events(events);
        let _ = write!(
            tail,
            "{above}\nint main(int argc, char** argv) {{\n    dz_process_start(argc, argv);\n{home}{profile}    dz_statics_init();\n    atexit(dz_statics_drop);\n{run}}}\n"
        );
        // A Windows program of no console (`console = false`, spec §3.1, T-0538) is linked for
        // the GUI subsystem, whose C runtime enters through `WinMain`: it runs `main`, which
        // reads its arguments from `GetCommandLineW` itself. Declared as `<windows.h>` does,
        // `HINSTANCE` being `struct HINSTANCE__*`, so the two agree where both are seen. The
        // struct is declared first, at file scope: one first named in a parameter list is
        // scoped to it, which cl (C4115), clang and GCC each warn of.
        if !g.ws.module(g.ws.root).build.console {
            tail.push_str(
                "\n#if defined(_WIN32)\nstruct HINSTANCE__;\nint __stdcall WinMain(struct HINSTANCE__* instance, \
                 struct HINSTANCE__* previous, char* line, int show) {\n    (void)instance;\n    \
                 (void)previous;\n    (void)line;\n    (void)show;\n    return main(0, NULL);\n}\n\
                 #endif\n",
            );
        }
    } else if mode != Mode::Program {
        tail.push_str(&harness_main(&harness, mode == Mode::Benches, g.profile.is_some()));
    }
    let header = library.then(|| g.library_header(files));
    let program = Program {
        entry,
        globals: format!("{}{}", g.statics, g.static_globals),
        externs: g.static_externs.clone(),
        type_table,
        tail,
        profiled: g.profile.is_some(),
    };

    let reflects = !g.reflect.is_empty();
    let type_readers = std::mem::take(&mut g.reflect.readers);
    let mut diagnostics = dz_diag::Diagnostics::new();
    if let Some(m) = g.no_start {
        diagnostics.push(
            dz_diag::Diagnostic::error(
                dz_diag::codes::NO_ENTRY_POINT,
                format!("module `{m}` has no `on start`"),
            )
            .with_help(
                "a program begins at `on start() { … }`; for a library C can link, set `output = \
                 \"static-lib\"` or `\"shared-lib\"` under `[build]` in dazzle.toml (spec §15.5)",
            ),
        );
    }
    let mut seen = HashSet::new();
    for (u, at) in g.unsupported.into_iter().filter(|(u, _)| seen.insert(u.clone())) {
        let mut d = dz_diag::Diagnostic::error(
            dz_diag::codes::CODEGEN_UNSUPPORTED,
            format!("{u}: the C backend does not build this yet"),
        );
        // Where it is, so a user can find the line (T-0546): a gap had no label at all.
        if let Some((file, span)) = at {
            d = d.with_label(dz_diag::Label::primary(file, span, "not built yet"));
        }
        diagnostics.push(d.with_help(
            "this is a gap in the compiler, not a mistake in the program: please report it",
        ));
    }
    let mut stems: Vec<String> = lowered.iter().map(|m| module_stem(&ws.module(*m).name)).collect();
    stems.sort();
    let order = module_order(ws);
    // Everything the files are put together from that is not a piece (T-0424).
    let context = {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        for m in &order {
            ws.module(*m).name.hash(&mut h);
        }
        pieces::prelude(ws).hash(&mut h);
        (&program.entry, &program.globals, &program.externs).hash(&mut h);
        (&program.type_table, &program.tail, &g.profile).hash(&mut h);
        h.finish()
    };
    let functions = fresh.fns.len();
    Lowered {
        fresh,
        program,
        profile: g.profile,
        diagnostics,
        facts: records,
        reflects,
        noted,
        functions,
        type_readers,
        whole: lower_only.is_none(),
        stems,
        order,
        context,
        c_header: header,
    }
}

/// A build's files with only an edit's texts put in: what is to be built, and every file the
/// edit changed, by its index, as it is to be written ([`Lowered::spliced`]).
pub type Spliced = (Emitted, Vec<(usize, String)>);

/// What lowering made of the modules it lowered, before the files are put together from it
/// (T-0424): [`put_together`] does, with the last build's pieces of the others, or
/// [`Lowered::spliced`] puts only its texts into the files of the last build.
pub struct Lowered {
    fresh: Pieces,
    program: Program,
    profile: Option<String>,
    diagnostics: dz_diag::Diagnostics,
    facts: Vec<(ModuleId, u64)>,
    reflects: bool,
    /// Whether every note the last build kept could be read (`notes.rs`).
    noted: bool,
    /// [`Store::type_readers`].
    type_readers: HashSet<String>,
    /// Every module was lowered.
    whole: bool,
    /// How many functions this lowered.
    functions: usize,
    /// The modules lowered, as their files' stems, sorted.
    stems: Vec<String>,
    order: Vec<ModuleId>,
    /// A hash of everything else the files are made of: the modules' order, the headers
    /// they include, the program's statics, type table and entry, the profiler.
    context: u64,
    /// [`Emitted::header`].
    c_header: Option<(String, String)>,
}

impl Lowered {
    pub fn functions(&self) -> usize {
        self.functions
    }

    /// Each module lowered, and a fingerprint of what its callers' C reads of it beyond its
    /// signatures.
    pub fn facts(&self) -> &[(ModuleId, u64)] {
        &self.facts
    }

    /// The program's pieces by name, with what `earlier`, the last build's, keeps of the modules
    /// not lowered now, and what the program has around them: [`put_together`] with no files.
    /// `earlier` has no more than that ([`Pieces::kept`]).
    pub fn gathered(self, earlier: Option<Pieces>) -> Gathered {
        let pieces = match earlier {
            Some(earlier) => earlier.overlaid(self.fresh.clone()),
            None => self.fresh.clone(),
        };
        Gathered {
            pieces,
            program: self.program,
            diagnostics: self.diagnostics,
            facts: self.facts,
            reflects: self.reflects,
            fresh: self.fresh,
            type_readers: self.type_readers,
        }
    }

    /// The modules lowered, as their files' stems, sorted.
    pub fn stems(&self) -> &[String] {
        &self.stems
    }

    /// The program reads the type table, whose numbering is the whole program's.
    pub fn reflects(&self) -> bool {
        self.reflects
    }

    /// Whether what the runtime is told of the modules not lowered is known: if not, the whole
    /// program is to be lowered.
    pub fn noted(&self) -> bool {
        self.noted
    }

    /// The runtime's header, with the profiler's settings in a profiled program (T-0510).
    fn header(&self) -> (String, String) {
        let (name, mut text) = pieces::runtime_files().swap_remove(0);
        if let Some(path) = &self.profile {
            let path = c_string_text(path);
            text = format!("#define DZ_PROFILE 1\n#define DZ_PROFILE_PATH \"{path}\"\n{text}");
        }
        (name, text)
    }

    /// The files of the build `layout` describes with only this lowering's texts put in, if
    /// that is what putting them together again would make (T-0424): `layout` lowered the same
    /// modules, around pieces closed under [`Pieces::kept`], from the same context, and
    /// `earlier` is what it lowered, each piece the same as one here but for its texts. Each
    /// changed text is put in for the one before it in every file that holds it, `read` giving
    /// a file's text on disk and `rename` its `#line`s' renames; a file of the glue, or a text
    /// that is not there once, and nothing is. What is given back is every file changed, by
    /// its index in `layout`, as it is to be written, and the build's files with the header's
    /// text, for the objects' keys.
    pub fn spliced(
        &self,
        layout: &Layout,
        earlier: &Pieces,
        read: &dyn Fn(&str) -> Option<String>,
        rename: &dyn Fn(&str) -> String,
    ) -> Result<Spliced, &'static str> {
        if self.whole {
            return Err("every module was lowered");
        }
        if !layout.closed {
            return Err("the last build's store was not closed");
        }
        if layout.stems != self.stems {
            return Err("other modules were lowered");
        }
        if layout.context != self.context {
            return Err("what is not a piece changed");
        }
        let header = self.header();
        // The files handed back hold no text but the header's, which is written whole: a
        // file other than a `.c` and the header would be written empty.
        if layout.files.iter().any(|(n, _, _)| !n.ends_with(".c") && *n != header.0) {
            return Err("a file is neither C nor the header");
        }
        let changed = layout::splice(layout, earlier, &self.fresh, read, rename).ok_or(
            "a piece's shape changed, or a changed text is not once in each file that holds it",
        )?;
        let files = layout
            .files
            .iter()
            .map(
                |(n, _, _)| {
                    if *n == header.0 {
                        header.clone()
                    } else {
                        (n.clone(), String::new())
                    }
                },
            )
            .collect();
        let mut next = layout.clone();
        next.files.iter_mut().for_each(|f| (f.1, f.2) = (0, 0));
        let emitted = Emitted {
            files,
            sources: layout.sources.clone(),
            diagnostics: self.diagnostics.clone(),
            store: Store {
                rest: None,
                lowered: self.fresh.clone(),
                type_readers: self.type_readers.clone(),
            },
            facts: self.facts.clone(),
            reflects: self.reflects,
            layout: Some(next),
            header: self.c_header.clone(),
        };
        Ok((emitted, changed))
    }
}

/// The pieces of the whole program: `fresh`, of the modules `stems`, and what `earlier` keeps of
/// the others.
fn merged(fresh: &Pieces, stems: &[String], earlier: Option<Pieces>) -> Pieces {
    let Some(earlier) = earlier else { return fresh.clone() };
    let only: HashSet<&str> = stems.iter().map(String::as_str).collect();
    earlier.kept(&only).overlaid(fresh.clone())
}

/// The whole program as pieces, for a backend that writes no C (T-0343): [`Lowered::gathered`].
pub struct Gathered {
    pub pieces: Pieces,
    pub program: ProgramText,
    pub diagnostics: dz_diag::Diagnostics,
    pub facts: Vec<(ModuleId, u64)>,
    pub reflects: bool,
    fresh: Pieces,
    type_readers: HashSet<String>,
}

impl Gathered {
    /// What the next build takes the pieces of the modules it does not lower from.
    pub fn store(self) -> Store {
        let rest = self.pieces.without(&self.fresh);
        Store { rest: Some(rest), lowered: self.fresh, type_readers: self.type_readers }
    }

    /// What [`Gathered::store`] has for the pieces not lowered, as text: for a build that writes it
    /// while it makes the program.
    pub fn rest_text(&self) -> String {
        self.pieces.to_text_without(&self.fresh)
    }

    /// [`Gathered::store`] of a build that has written the rest.
    pub fn lowered_store(self) -> Store {
        Store { rest: None, lowered: self.fresh, type_readers: self.type_readers }
    }
}

/// The names `text` holds that may be a piece's, each as that piece is called.
pub fn names_in(text: &str) -> impl Iterator<Item = &str> {
    layout::names(text).map(types::written_with)
}

/// What the piece `word` names is called: [`FnPiece::words`] and [`Helper::words`] hold words as
/// they are written.
pub fn piece_of(word: &str) -> &str {
    types::written_with(word)
}

/// The files put together from what `lowered` made and, when it lowered only some modules,
/// what the last build's pieces, `earlier`, keep of the others (T-0349).
pub fn put_together(ws: &Workspace, lowered: Lowered, earlier: Option<Pieces>) -> Emitted {
    let header = lowered.header();
    let Lowered {
        fresh,
        program,
        diagnostics,
        facts,
        reflects,
        type_readers,
        whole,
        stems,
        order,
        context,
        c_header,
        ..
    } = lowered;
    // What the modules not lowered now are made of, from the last build's pieces (T-0349).
    // They are closed under `kept` when what was lowered has the shape it had in them (the
    // same names, each naming the same pieces): `kept` then reaches what it did (T-0424).
    let mut closed = whole;
    if let Some(earlier) = &earlier {
        closed = layout::changed_texts(earlier, &fresh, false).is_some();
    }
    let merged = merged(&fresh, &stems, earlier);
    // Where each piece lowered is in the files: what the next build splices its texts into.
    let track = fresh.names();
    let (mut files, sources, places) = pieces::assemble(ws, &order, &merged, &program, &track);
    if let Some((_, h)) = files.iter_mut().find(|(n, _)| *n == header.0) {
        *h = header.1;
    }
    let layout = (closed && !whole).then(|| Layout {
        stems: stems.clone(),
        context,
        closed,
        renames: 0,
        files: files.iter().map(|(n, _)| (n.clone(), 0, 0)).collect(),
        sources: sources.clone(),
        places: places.iter().map(|(n, t, f)| ((*n).to_owned(), *t, *f)).collect(),
    });
    let rest = merged.without(&fresh);
    Emitted {
        files,
        sources,
        diagnostics,
        store: Store { rest: Some(rest), lowered: fresh, type_readers },
        facts,
        reflects,
        layout,
        header: c_header,
    }
}

/// The entry point of a test or benchmark binary (spec §19 M14, M15): each of `tests` (the
/// name it is run by, its C function) is run alone, named on the command line, and `--list`
/// prints their names. A failing test panics and a panic aborts (spec §9.8), so a runner that
/// called them all in a row would stop at the first failure and say nothing of the rest; one
/// process each costs a spawn and buys a full report, and keeps one that corrupts memory from
/// the ones after it. `dz test` and `dz bench` drive it (`crates/dz/src/main.rs`).
///
/// A benchmark prints "<nanoseconds per iteration> <iterations>", having chosen the count:
/// it doubles until a batch lasts 50 ms, since a cheap body timed once measures the clock,
/// and of five batches the fastest is reported, since a busy machine only ever adds time.
fn harness_main(tests: &[(String, String)], bench: bool, profile: bool) -> String {
    let profile = if profile { "    dz_prof_begin();\n" } else { "" };
    let quote = |s: &str| format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\""));
    let mut list = String::new();
    let mut dispatch = String::new();
    for (name, c) in tests {
        let q = quote(name);
        let _ = writeln!(list, "        puts({q});");
        let call = if bench { format!("dz_run_bench({c})") } else { format!("{c}()") };
        let _ = writeln!(
            dispatch,
            "    if (strcmp(argv[1], {q}) == 0) {{ {call}; dz_end_first(0); return 0; }}"
        );
    }
    let timing = if bench {
        "\nstatic void dz_run_bench(void (*body)(void)) {\n\
         \x20   const uint64_t target_ns = 50ull * 1000ull * 1000ull;\n\
         \x20   // Warm up: cold caches and first page faults belong to neither the language\n\
         \x20   // nor the benchmark.\n\
         \x20   body();\n\
         \x20   uint64_t iters = 1;\n\
         \x20   uint64_t elapsed = 0;\n\
         \x20   while (iters < (1ull << 32)) {\n\
         \x20       const uint64_t start = dz_native_monotonic_nanos();\n\
         \x20       for (uint64_t i = 0; i < iters; ++i) { body(); }\n\
         \x20       elapsed = dz_native_monotonic_nanos() - start;\n\
         \x20       if (elapsed >= target_ns) { break; }\n\
         \x20       iters *= 2;\n\
         \x20   }\n\
         \x20   double best = (double)elapsed / (double)iters;\n\
         \x20   for (int b = 1; b < 5; ++b) {\n\
         \x20       const uint64_t start = dz_native_monotonic_nanos();\n\
         \x20       for (uint64_t i = 0; i < iters; ++i) { body(); }\n\
         \x20       const double per = (double)(dz_native_monotonic_nanos() - start) / (double)iters;\n\
         \x20       if (per < best) { best = per; }\n\
         \x20   }\n\
         \x20   printf(\"%.2f %llu\\n\", best, (unsigned long long)iters);\n\
         }\n"
    } else {
        ""
    };
    format!(
        "\n#include <stdio.h>\n{timing}\n\
         int main(int argc, char** argv) {{\n\
         \x20   dz_process_start(argc, argv);\n\
         \x20   if (argc == 2 && strcmp(argv[1], \"--list\") == 0) {{\n\
         {list}\
         \x20       return 0;\n\
         \x20   }}\n\
         \x20   if (argc < 2) {{\n\
         \x20       fputs(\"usage: <binary> --list | <name>\\n\", stderr);\n\
         \x20       return 2;\n\
         \x20   }}\n\
         {profile}\
         \x20   dz_statics_init();\n\
         \x20   atexit(dz_statics_drop);\n\
         {dispatch}\
         \x20   fprintf(stderr, \"nothing named %s\\n\", argv[1]);\n\
         \x20   return 2;\n\
         }}\n"
    )
}

/// The order in which modules claim the instances their code needs (T-0348): `std` first, then
/// each module after the modules it uses, from the root, then any other by name. Fixed by the
/// program's modules and imports alone, so that an instance changes file only when what needs
/// it does.
fn module_order(ws: &Workspace) -> Vec<ModuleId> {
    fn visit(ws: &Workspace, m: ModuleId, seen: &mut HashSet<ModuleId>, order: &mut Vec<ModuleId>) {
        if !seen.insert(m) || ws.module(m).foreign.is_some() {
            return;
        }
        for dep in &ws.module(m).deps {
            visit(ws, dep.module, seen, order);
        }
        order.push(m);
    }
    let (mut seen, mut order) = (HashSet::from([ws.prelude]), vec![ws.prelude]);
    visit(ws, ws.root, &mut seen, &mut order);
    let mut rest: Vec<ModuleId> = ws
        .modules()
        .filter(|m| m.foreign.is_none() && !seen.contains(&m.id))
        .map(|m| m.id)
        .collect();
    rest.sort_by(|a, b| ws.module(*a).name.cmp(&ws.module(*b).name));
    order.extend(rest);
    order
}

/// The `#[inline]` bodies every call inlines in an optimised build (spec §12.8, r137): all
/// but those that can reach themselves through calls to `#[inline]` bodies, which no
/// compiler can inline into themselves and GCC refuses to be told to; those are `inline`,
/// the compiler's choice. The same bodies as the C++ output's (its `forced_inline`): the
/// calls are followed by what they name before instantiation, a method of an implementation
/// by its name alone, which can see a cycle where there is none and never misses one.
fn forced_inline(
    hir: &Hir,
    inline: &HashSet<(dz_span::FileId, dz_span::Span)>,
) -> HashSet<(dz_span::FileId, dz_span::Span)> {
    use dz_hir::Callee;
    let key = |b: &Body| (b.file, b.span);
    let marked: Vec<&Body> =
        hir.bodies().map(|(_, b)| b).filter(|b| inline.contains(&key(b))).collect();
    let index: HashMap<(dz_span::FileId, dz_span::Span), usize> =
        marked.iter().enumerate().map(|(i, b)| (key(b), i)).collect();
    let edges: Vec<Vec<usize>> = marked
        .iter()
        .map(|b| {
            let mut to = Vec::new();
            for e in &b.exprs {
                let dz_hir::ExprKind::Call { callee, .. } = &e.kind else { continue };
                let reached: Vec<usize> = match callee {
                    Callee::Fn { sym, .. } => hir
                        .find(&BodyOwner::Fn(*sym))
                        .and_then(|t| index.get(&key(t)))
                        .into_iter()
                        .copied()
                        .collect(),
                    Callee::Ctor { owner, index: i } => hir
                        .find(&BodyOwner::Ctor { owner: *owner, index: *i })
                        .and_then(|t| index.get(&key(t)))
                        .into_iter()
                        .copied()
                        .collect(),
                    Callee::Method { owner, name, .. }
                    | Callee::BaseMethod { owner, name, .. }
                    | Callee::Assoc { owner, name, .. }
                    | Callee::TraitFn { trait_sym: owner, name, .. } => marked
                        .iter()
                        .enumerate()
                        .filter(|(_, t)| match &t.owner {
                            BodyOwner::Method { owner: o, name: n }
                            | BodyOwner::TraitDefaults { owner: o, name: n } => {
                                o == owner && n == name
                            }
                            BodyOwner::ImplMethod { name: n, .. } => n == name,
                            _ => false,
                        })
                        .map(|(i, _)| i)
                        .collect(),
                    Callee::Value(_) => Vec::new(),
                };
                to.extend(reached);
            }
            to.sort_unstable();
            to.dedup();
            to
        })
        .collect();
    let reaches_itself = |start: usize| {
        let mut seen = vec![false; marked.len()];
        let mut stack = edges[start].clone();
        while let Some(n) = stack.pop() {
            if n == start {
                return true;
            }
            if !std::mem::replace(&mut seen[n], true) {
                stack.extend(&edges[n]);
            }
        }
        false
    };
    (0..marked.len()).filter(|&i| !reaches_itself(i)).map(|i| key(marked[i])).collect()
}

/// The `#[inline]` functions of module `m` that every call inlines, each as the file it is in,
/// counted among the module's, and where: what of its C another module can change, by an
/// implementation whose method closes a cycle ([`forced_inline`], T-1578).
pub fn inlined_always(
    hir: &Hir,
    files: &HashMap<ModuleId, Vec<dz_resolve::ParsedFile>>,
    m: ModuleId,
) -> Vec<(usize, u32)> {
    let own: HashMap<dz_span::FileId, usize> =
        files.get(&m).into_iter().flatten().enumerate().map(|(i, f)| (f.file, i)).collect();
    let mut out: Vec<(usize, u32)> = forced_inline(hir, &inline_fns(files.values().flatten()))
        .into_iter()
        .filter_map(|(f, s)| Some((*own.get(&f)?, s.start)))
        .collect();
    out.sort_unstable();
    out
}

/// The helpers' text cut into its functions: each one's name, its text, and whether a file may
/// have a copy of it. A function's head is a line of its own ending in `{` and its end a `}`
/// alone. A function with a `static` inside is not copied, and stays one, as is one that
/// names a variable of the glue's own, from `statics`. Anything between functions is blank.
fn split_helpers(text: &str, statics: &str) -> Vec<(String, String, bool)> {
    let declared: HashSet<&str> = statics
        .lines()
        .chain(text.lines().filter(|l| !l.starts_with([' ', '\t']) && l.ends_with(';')))
        .filter(|l| l.ends_with(';') && !l.contains('('))
        .filter_map(|l| idents(l.split(['=', '[', ';']).next().unwrap_or("")).last())
        .collect();
    let mut out: Vec<(String, String, bool)> = Vec::new();
    let mut current: Option<(String, String)> = None;
    // A `#line` before a function's head is that function's (T-0410).
    let mut pending = String::new();
    for line in text.lines() {
        if let Some((name, mut body)) = current.take() {
            body.push_str(line);
            body.push('\n');
            if line == "}" {
                let own_static = body
                    .lines()
                    .skip_while(|l| l.starts_with("#line "))
                    .skip(1)
                    .any(|l| l.trim_start().starts_with("static "))
                    || idents(&body).any(|w| declared.contains(w));
                out.push((name, body, !own_static));
            } else {
                current = Some((name, body));
            }
            continue;
        }
        let head =
            !line.starts_with([' ', '\t', '#', '/']) && line.ends_with('{') && line.contains('(');
        let name = line.split('(').next().and_then(|h| idents(h).last()).map(str::to_owned);
        match (head, name) {
            (true, Some(name)) => {
                current = Some((name, format!("{}{line}\n", std::mem::take(&mut pending))))
            }
            _ if line.starts_with("#line ") => {
                pending = format!("{line}\n");
            }
            _ => {
                debug_assert!(line.trim().is_empty(), "a helper's text outside a function: {line}")
            }
        }
    }
    debug_assert!(current.is_none(), "a helper not ended");
    out
}

/// The C name of the slot of the owner arena kept for field `field` (T-0120).
fn arena_slot(field: &str) -> String {
    format!("dz_arena_{field}")
}

/// The stem of the files a module's C goes in, `game.c` and `game.inst.c`.
pub fn module_stem(name: &str) -> String {
    names::file_stem(name)
}

/// Whether an optimised build copies `body`, lowered into `file`, into each file that calls
/// it: where the C++ output defines a body in a header, so that every file compiling a call
/// sees it, as a C++ compiler sees a template's or an inline function's. A generic
/// function's instance (its file is the module's `.inst.c`), a function with a parameter's
/// default, and a constructor that only stores its parameters (the C++ output's
/// `only_stores_params`, T-0214).
///
/// Instances are copied only when `instances` is set, in a shipping build. Copied, every
/// instance a module calls is compiled again in its file at each edit to it: `ecs`'s
/// `battle.c` was 375 copies around 14 functions of its own, and a one-line edit's release
/// rebuild took 0.82 s through clang, 0.64 s through C++. Left in their `.inst.c`, which an
/// edit to a body does not change, link-time optimisation inlines them across files: the
/// rebuild 0.42 s, and the programs within 1% but `words` (clang 3%), `ecs` and `astar`
/// (gcc 2%) — the "some percent" a release build gives up for its rebuild (spec §16).
///
/// A small function or method is copied in a release build too, generic or not (`small`,
/// T-0523): one of fewer than 40 expressions as written (`lower::small_body`), unless it is
/// `std`'s own and not generic. ThinLTO inlines across files more warily than a C compiler
/// within one, and a library's one-line methods are called through several layers of them:
/// an ECS query whose storage and query methods were not marked `#[inline]` took 1.59x the
/// time through clang and 1.41x through gcc until they were, and takes 1.06x and 1.10x with
/// them copied. `std` is written for speed by hand, its hot small functions marked, and the
/// rest is mostly what a program does once in a while: copied, `i32`'s formatting was
/// inlined into `game_frames`' `collide`, for the `format!` of a unit's death, and the
/// loop beside it ran 9% more instructions.
fn copied_body(body: &Body, file: &str, instances: bool, small: bool) -> bool {
    (instances && file.ends_with(".inst.c"))
        || small
        || body.param_defaults.iter().any(Option::is_some)
        || only_stores_params(body)
}

/// The name a one-line declaration declares: a function's, the identifier before its
/// parameters (`DZ_HOT void battle_main(void);`), or an object's, the last before its end
/// (`extern const dz_vt_T dz_vt_T_for_U;`, `extern int32_t xs[4];`). `None` for one shaped
/// otherwise, a function returning a function pointer, say, which every file then has.
fn declared_name(line: &str) -> Option<&str> {
    let head = match line.find('(') {
        Some(i) => &line[..i],
        None => line.trim_end().strip_suffix(';')?.split(['[', '=']).next()?,
    };
    let name = idents(head).last()?;
    head.trim_end().ends_with(name).then_some(name)
}

/// `SliceIter(slice) { m_slice = slice }`: a constructor whose body only stores its
/// parameters into fields, as the C++ output finds one.
fn only_stores_params(body: &Body) -> bool {
    use dz_hir::ExprKind as K;
    if !matches!(body.owner, BodyOwner::Ctor { .. }) {
        return false;
    }
    let is_self = |e: dz_hir::ExprId| match body.expr(e).kind {
        K::Local(l) => body.local(l).name == "self",
        K::Deref(inner) => {
            matches!(body.expr(inner).kind, K::Local(l) if body.local(l).name == "self")
        }
        _ => false,
    };
    let param = |e: dz_hir::ExprId| {
        let e = match body.expr(e).kind {
            K::Move(inner) => inner,
            _ => e,
        };
        matches!(body.expr(e).kind, K::Local(l) if body.params.contains(&l))
    };
    let stmts = &body.block(body.root).stmts;
    !stmts.is_empty()
        && stmts.iter().all(|s| match body.stmt(*s).kind {
            dz_hir::StmtKind::Assign { target, value, .. } => {
                matches!(body.expr(target).kind, K::Field { base, .. } if is_self(base))
                    && param(value)
            }
            _ => false,
        })
}

/// The identifiers of C text, in order: what names a function.
pub(crate) fn idents(text: &str) -> impl Iterator<Item = &str> {
    // By bytes: putting files together scans megabytes of C. A byte of a character beyond
    // ASCII is never part of a word, so every word starts and ends at a character boundary.
    let bytes = text.as_bytes();
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
    let mut i = 0;
    std::iter::from_fn(move || {
        while i < bytes.len() && !word(bytes[i]) {
            i += 1;
        }
        if i == bytes.len() {
            return None;
        }
        let start = i;
        while i < bytes.len() && word(bytes[i]) {
            i += 1;
        }
        Some(&text[start..i])
    })
}

/// The functions and methods written `#[inline]` in `files`, by file and name span: the
/// span the checker gives each one's body (spec §12.8), as the C++ output finds them.
fn inline_fns<'f>(
    files: impl IntoIterator<Item = &'f dz_resolve::ParsedFile>,
) -> HashSet<(dz_span::FileId, dz_span::Span)> {
    use dz_ast::{ItemKind, MemberKind};
    fn marked(attrs: &[dz_ast::Attr]) -> bool {
        attrs.iter().any(|a| a.name.name == "inline")
    }
    let mut found = HashSet::new();
    for pf in files {
        for item in &pf.ast.items {
            let members = match &item.kind {
                ItemKind::Fn(f) => {
                    if marked(&item.attrs) {
                        found.insert((pf.file, f.name.span));
                    }
                    continue;
                }
                ItemKind::Struct(s) => &s.members,
                ItemKind::Union(u) => &u.methods,
                ItemKind::Trait(t) => &t.items,
                ItemKind::Impl(i) => &i.items,
                _ => continue,
            };
            // A method copied into a struct from an `impl World { … }` block is found in the
            // block, in its own file (spec §7.3, D-0139).
            for m in members.iter().filter(|m| m.file.is_none()) {
                if let MemberKind::Fn(f) = &m.kind {
                    if marked(&m.attrs) {
                        found.insert((pf.file, f.name.span));
                    }
                }
            }
        }
    }
    found
}

/// Whether `b` names no type parameter: its parameters, locals, result and expressions.
fn concrete(b: &Body) -> bool {
    !b.ret.has_params()
        && b.locals.iter().all(|l| !l.ty.has_params())
        && b.exprs.iter().all(|e| !e.ty.has_params())
}

/// The program's statics in the order they are built (spec §7.7): `std`'s first, then a
/// module's after those of the modules it uses, and within a module in order of declaration.
fn static_order(ws: &Workspace, res: &Resolution, hir: &Hir) -> Vec<SymbolId> {
    fn visit(ws: &Workspace, m: ModuleId, seen: &mut HashSet<ModuleId>, order: &mut Vec<ModuleId>) {
        if !seen.insert(m) || ws.module(m).foreign.is_some() {
            return;
        }
        for dep in &ws.module(m).deps {
            visit(ws, dep.module, seen, order);
        }
        order.push(m);
    }
    let (mut seen, mut modules) = (HashSet::from([ws.prelude]), vec![ws.prelude]);
    visit(ws, ws.root, &mut seen, &mut modules);
    let rank: HashMap<ModuleId, usize> = modules.iter().enumerate().map(|(i, m)| (*m, i)).collect();
    let mut statics: Vec<SymbolId> = hir
        .bodies()
        .filter_map(|(_, b)| match b.owner {
            BodyOwner::Static(sym) => Some(sym),
            _ => None,
        })
        .filter(|sym| rank.contains_key(&res.symbol(*sym).module))
        .collect();
    statics.sort_by_key(|sym| {
        let s = res.symbol(*sym);
        (rank[&s.module], s.file, s.span.start)
    });
    statics
}

impl<'a> Gen<'a> {
    /// Asks for every function, method, constructor and implementation method declared in
    /// `modules` that is not generic: one with type parameters is emitted per instance, when
    /// a call reaches it.
    fn request_modules(&mut self, modules: &[ModuleId]) {
        let hir = self.hir;
        for (_, b) in hir.bodies() {
            let Some(m) = self.res.module_of_file(b.file) else { continue };
            if !modules.contains(&m) || !concrete(b) {
                continue;
            }
            // A function whose type parameters only ever name type arguments
            // (`remover<T>` calling `w.bump<T>()`) has no value of a parameter's type, so
            // its body looks concrete; it is still a template.
            if dz_mono::is_generic_method(self.table, &b.owner) {
                continue;
            }
            match &b.owner {
                BodyOwner::Fn(sym) if !self.table.is_generic(*sym) => {
                    if self.excluded.contains(sym) {
                        continue;
                    }
                    let _ = self.fn_name(*sym, &[]);
                }
                BodyOwner::Method { owner, name } if !self.table.is_generic(*owner) => {
                    // A `virtual` with no body has nothing to emit: only its overrides are
                    // ever called (spec §7.3).
                    let abstract_method = self
                        .table
                        .struct_sig(*owner)
                        .and_then(|s| s.methods.get(name))
                        .is_some_and(|m| !m.has_body);
                    if !abstract_method {
                        let _ = self.member_name(*owner, &[], &b.owner, &names::method(name));
                    }
                }
                BodyOwner::Ctor { owner, index } if !self.table.is_generic(*owner) => {
                    let _ = self.member_name(*owner, &[], &b.owner, &format!("new{index}"));
                }
                // A type's own `drop` and `copy`, called by its drop and copy glue wherever a
                // value of it is dropped or copied: in its module's file, called or not.
                BodyOwner::Drop(owner) if !self.table.is_generic(*owner) => {
                    let _ = self.member_name(*owner, &[], &b.owner, "drop");
                }
                BodyOwner::Copy(owner) if !self.table.is_generic(*owner) => {
                    let _ = self.member_name(*owner, &[], &b.owner, "copy");
                }
                BodyOwner::ImplMethod { imp, name } => {
                    let imp = *imp as usize;
                    if self.table.impls()[imp].generics.is_empty() {
                        let _ = self.impl_fn_name(imp, &HashMap::new(), name, &[]);
                    }
                }
                _ => {}
            }
        }
    }

    fn unsupported(&mut self, what: String) {
        self.unsupported.push((what, None));
    }

    /// A module's name as part of a C identifier.
    /// The first part of a declaration's C name: its module's, and its submodule's in `std`
    /// (spec §14.4).
    fn home_c(&self, sym: SymbolId) -> String {
        let s = self.res.symbol(sym);
        match self.res.submodule_of(sym) {
            Some(sub) => names::module(&format!(
                "{}::{}",
                self.ws.module(s.module).name,
                self.res.symbol(sub).name
            )),
            None => self.module_c(s.module),
        }
    }

    /// Its path from its module, `std::List`, `std::io::read_line`.
    pub(crate) fn path_of(&self, sym: SymbolId) -> String {
        let module = self.res.symbol(sym).module;
        format!("{}::{}", self.ws.module(module).name, self.res.name_in_module(sym))
    }

    fn module_c(&self, m: ModuleId) -> String {
        names::module(&self.ws.module(m).name)
    }

    /// The name of a type's functions: its module, its name and its arguments.
    fn owner_c(&self, owner: SymbolId, args: &[Ty]) -> String {
        self.mangle_exact(&Ty::Named { sym: owner, args: args.to_vec() })
    }

    /// What the function `owner` at `args` is, to tell it from another of its C name.
    fn what(owner: &BodyOwner, args: &[&[Ty]]) -> u64 {
        use std::hash::{Hash as _, Hasher as _};
        let mut h = fast::FxHasher::default();
        owner.hash(&mut h);
        for list in args {
            list.len().hash(&mut h);
            for t in *list {
                types::hash_as_named(t, &mut h);
            }
        }
        h.finish()
    }

    /// Whether the function `what` was asked for already, under `name`. Another asked for under
    /// that name is the compiler's mistake: its calls would run the first one's body (T-0790).
    fn already(&mut self, name: &str, what: u64) -> bool {
        match self.requested.get(name) {
            None => false,
            Some(before) => {
                if *before != what {
                    self.unsupported(format!("two functions the C calls `{name}`"));
                }
                true
            }
        }
    }

    /// Asks for `body`, the function `what`, to be emitted under `name`, once.
    fn request(&mut self, name: String, what: u64, body: impl Into<BodyRef<'a>>) -> String {
        if !self.already(&name, what) {
            self.requested.insert(name.clone(), what);
            let body = body.into();
            // A body the checker wrote is the module's own, emitted in its file whoever calls
            // it (`request_modules` asks for every one); one `dz_mono` made from a generic is an
            // instance. So is the value of a constant or of a field's default, made where it is
            // needed: what it is, is part of its module's interface (`reuse.rs`), so a module
            // using it is lowered again when it changes (T-0349).
            let own = self.hir.find(&body.owner).is_some_and(|b| std::ptr::eq(b, &*body))
                && matches!(
                    body.owner,
                    BodyOwner::Fn(_)
                        | BodyOwner::Method { .. }
                        | BodyOwner::Ctor { .. }
                        | BodyOwner::ImplMethod { .. }
                        | BodyOwner::Drop(_)
                        | BodyOwner::Copy(_)
                        | BodyOwner::Static(_)
                );
            let module = self.res.module_of_file(body.file).unwrap_or(self.ws.root);
            let stem = module_stem(&self.ws.module(module).name);
            let file = if own { format!("{stem}.c") } else { format!("{stem}.inst.c") };
            self.bodies.insert(name.clone(), body.clone());
            // Another module's own body, in a build that lowers only some: named, and its body
            // kept for what a call reads of it, but its text is in that module's record.
            if own && self.lower_only.as_ref().is_some_and(|l| !l.contains(&module)) {
                return name;
            }
            self.queue.push_back(Request { name: name.clone(), body, file, kind: FnKind::Plain });
        }
        name
    }

    /// The C function for free function `sym` at `args`, asking for it to be emitted.
    /// `None` when it has no body to emit.
    fn fn_name(&mut self, sym: SymbolId, args: &[Ty]) -> Option<String> {
        let s = self.res.symbol(sym);
        // A function of an imported header is the header's own, by its own name, whatever the
        // recipe's `rename` calls it (spec §15.1).
        if self.ws.module(s.module).foreign.is_some() {
            let own = self.res.cpp_path(sym).map(|p| p.trim_start_matches("::"));
            return Some(own.filter(|p| !p.contains("::")).unwrap_or(&s.name).to_owned());
        }
        if let Some(ItemSig::Fn(sig)) = self.table.get(sym) {
            if !sig.has_body {
                // An `extern fn` of `std` is a native of the runtime's (spec §7.2, §16.4);
                // any other is C's own function, by its own name.
                if s.module == self.ws.prelude {
                    self.natives.insert(s.name.clone());
                    return Some(format!("dz_native_{}", s.name));
                }
                return Some(s.name.clone());
            }
        }
        let base = format!("{}__{}", self.home_c(sym), names::item(&s.name));
        if args.is_empty() {
            let owner = BodyOwner::Fn(sym);
            let body = self.hir.find(&owner)?;
            Some(self.request(base, Self::what(&owner, &[]), body))
        } else {
            let name = format!(
                "{base}__{}",
                args.iter().map(|a| self.mangle_exact(a)).collect::<Vec<_>>().join("_")
            );
            let inst = self.mono.instance(sym, args)?;
            let owner = BodyOwner::Fn(sym);
            let body = inst.find(&owner)?;
            Some(self.request(name, Self::what(&owner, &[args]), body))
        }
    }

    /// The C function for member `owner` of type `owner_sym` at `args`: a method, a
    /// constructor, `drop` or `copy`.
    fn member_name(
        &mut self,
        owner_sym: SymbolId,
        args: &[Ty],
        member: &BodyOwner,
        suffix: &str,
    ) -> Option<String> {
        let name = format!("{}__{}", self.owner_c(owner_sym, args), suffix);
        let what = Self::what(member, &[args]);
        if self.already(&name, what) {
            return Some(name);
        }
        let body = if args.is_empty() || !self.table.is_generic(owner_sym) {
            self.hir.find(member)?
        } else {
            self.mono.instance(owner_sym, args)?.find(member)?
        };
        Some(self.request(name, what, body))
    }

    /// A method with type parameters of its own, at `method_args`.
    fn method_instance_name(
        &mut self,
        owner: SymbolId,
        owner_args: &[Ty],
        name: &str,
        method_args: &[Ty],
    ) -> Option<String> {
        let margs: Vec<String> = method_args.iter().map(|a| self.mangle_exact(a)).collect();
        let cname = format!(
            "{}__{}__{}",
            self.owner_c(owner, owner_args),
            names::method(name),
            margs.join("_")
        );
        let member = BodyOwner::Method { owner, name: name.to_owned() };
        let what = Self::what(&member, &[owner_args, method_args]);
        if self.already(&cname, what) {
            return Some(cname);
        }
        let inst = self.mono.method_instance(owner, owner_args, name, method_args)?;
        Some(self.request(cname, what, &inst.body))
    }

    /// The function implementation `imp` has for `method`, with the implementation's
    /// parameters at `map`.
    fn impl_fn_name(
        &mut self,
        imp: usize,
        map: &HashMap<u32, Ty>,
        method: &str,
        method_args: &[Ty],
    ) -> Option<String> {
        let sig = &self.table.impls()[imp];
        let self_ty = self.table.subst(&sig.self_ty, map);
        // Two modules may each have a trait of one name, and a type may implement both
        // (T-0790). `std`'s, which most are, go by their name alone.
        let tr = self.res.symbol(sig.trait_ref.trait_sym);
        let mut trait_name = names::type_part(&tr.name);
        if tr.module != self.ws.prelude {
            trait_name = format!("{}_{trait_name}", self.module_c(tr.module));
        }
        let trait_args: Vec<String> = sig
            .trait_ref
            .args
            .iter()
            .map(|a| self.mangle_exact(&self.table.subst_with(a, map, Some(&self_ty))))
            .collect();
        let impl_args: Vec<Ty> = sig
            .generics
            .iter()
            .map(|g| map.get(&g.param.id).cloned().unwrap_or(Ty::Error))
            .collect();
        let mut name = format!(
            "{}__{}{}__{}",
            self.mangle_exact(&self_ty),
            trait_name,
            if trait_args.is_empty() {
                String::new()
            } else {
                format!("_{}", trait_args.join("_"))
            },
            names::method(method)
        );
        if !method_args.is_empty() {
            let margs: Vec<String> = method_args.iter().map(|a| self.mangle_exact(a)).collect();
            let _ = write!(name, "__{}", margs.join("_"));
        }
        let owner = BodyOwner::ImplMethod { imp: imp as u32, name: method.to_owned() };
        let what = Self::what(&owner, &[&impl_args, method_args]);
        if self.already(&name, what) {
            return Some(name);
        }
        let body = if !method_args.is_empty() || self.table.inherited_per_call(imp, method) {
            let of = (imp, sig.module);
            &self.mono.impl_method_instance(of, &impl_args, method, method_args)?.body
        } else if sig.generics.is_empty() {
            let hir = self.hir;
            match hir.find(&owner) {
                // The checker's own body, so that `request` takes it for its module's.
                Some(b) => return Some(self.request(name, what, b)),
                // A default the implementation inherits from its trait (spec §7.6).
                None => self.mono.inherited(&owner)?,
            }
        } else {
            self.mono.impl_instance(imp, &impl_args)?.find(&owner)?
        };
        Some(self.request(name, what, body))
    }

    /// `std`'s `Error`, what a failed `!->` call carries (spec §9.2, T-0617).
    pub(crate) fn error_ty(&self) -> Ty {
        match self.res.lookup(self.res.prelude, "Error") {
            Some(sym) => Ty::plain(sym),
            None => Ty::Error,
        }
    }

    /// The C type of `std`'s `Error`.
    pub(crate) fn error_c(&mut self) -> String {
        let t = self.error_ty();
        self.c_ty(&t)
    }

    /// Whether the function `owner` takes a hidden result placement, its last parameter
    /// (spec §14.6, T-0117 stage 2). None does with regions off.
    fn takes_result(&self, owner: &BodyOwner) -> bool {
        self.placements.is_some_and(|p| p.takes_result(owner))
    }

    /// Whether the emitted function named `f` takes a result placement.
    fn named_takes_result(&self, f: &str) -> bool {
        self.bodies.get(f).is_some_and(|b| self.takes_result(&b.owner))
    }

    /// The heap's placement, `Allocators::Global` as a `^mut Allocator`, as C text: what a
    /// call the compiler writes itself passes a function that takes a result placement,
    /// since nothing placed it (a copy, a default, a trait table's entry).
    fn heap_placement_text(&mut self) -> String {
        let alloc = self.allocator_ptr();
        let handle = self.c_ty(&alloc);
        let found = self.res.lookup(self.res.prelude, "Allocators").and_then(|s| {
            let (f, ty, _) = self.assoc_const_fn(s, "Global")?;
            Some((f, ty, self.trait_object(&alloc)?))
        });
        let Some((f, ty, trait_sym)) = found else {
            self.unsupported("`#placement` with no `Allocators`".to_owned());
            return "{0}".to_owned();
        };
        if self.thin_trait(trait_sym) {
            return format!("(({handle}){{ (void*){f}() }})");
        }
        let vt = self.vtable(trait_sym, ty.peeled());
        format!("(({handle}){{ (void*){f}(), &{vt} }})")
    }

    /// `, <the heap>` after the arguments of a call to `f` the compiler writes itself, when
    /// `f` takes a result placement; nothing when it does not.
    fn heap_arg(&mut self, f: &str) -> String {
        if self.named_takes_result(f) {
            format!(", {}", self.heap_placement_text())
        } else {
            String::new()
        }
    }

    /// Whether a function returning `ret` takes a result placement by its type alone: a
    /// function type, a trait object's or a `virtual` method's slot. The rule
    /// `result_functions` decides by (spec §14.6, T-0117 stage 2), as the C++ output's.
    fn passes_result(&self, ret: &Ty) -> bool {
        self.placements.is_some() && dz_flow::placement::keeps_allocator(self.table, self.res, ret)
    }

    /// What a function written by the compiler, `f`'s stand-in in a slot or as a function
    /// value, passes `f` from its own parameters `a0`…: all of them, where the slot's type
    /// takes a result placement (`passes`, its last) exactly when `f` does; the slot's
    /// placement left out where `f` takes none; the heap added where only `f` takes one.
    /// With them, what the stand-in's body says first: that a placement left out is unused.
    fn forwarded_args(&mut self, f: &str, n: usize, passes: bool) -> (Vec<String>, String) {
        let takes = self.named_takes_result(f);
        let given = if passes && !takes { n.saturating_sub(1) } else { n };
        let mut args: Vec<String> = (0..given).map(|i| format!("a{i}")).collect();
        if takes && !passes {
            args.push(self.heap_placement_text());
        }
        let unused = if given < n { format!("(void)a{given};\n    ") } else { String::new() };
        (args, unused)
    }

    /// Whether the imported function `sym` is another function type to C than its Dazzle one: it
    /// is C++'s, called through a wrapper; or takes or gives what crosses in another form, a
    /// slice, a cast pointer, text measured on the way; or an integer C counts another type
    /// where it is as wide, `long`, `long long` and `char` (spec §15.2, T-1189).
    fn c_differs(&self, sym: SymbolId) -> bool {
        use dz_project::cppimport::{CInt, CType, DeclKind};
        let module = self.res.symbol(sym).module;
        let Some(foreign) = &self.ws.module(module).foreign else { return false };
        if self.wrapped(sym).is_some() || self.table.printf_fns.contains(&sym) {
            return true;
        }
        let Some(ItemSig::Fn(sig)) = self.table.get(sym) else { return false };
        if sig.ret_cast
            || sig.ret == Ty::ConstStr
            || sig.params.iter().any(|p| p.span_len.is_some() || p.c_cast.is_some())
        {
            return true;
        }
        let another = |t: &CType| match t {
            CType::Int(CInt { bits, signed, varies }) => {
                *varies || *bits == 64 || *bits == 8 && *signed
            }
            CType::Ref { .. } | CType::Array { .. } => true,
            _ => false,
        };
        let name = &self.res.symbol(sym).name;
        foreign.header.decls.iter().filter(|d| d.name == *name).any(|d| match &d.kind {
            DeclKind::Fn { params, ret, .. } => {
                another(ret) || params.iter().any(|p| another(&p.ty))
            }
            _ => false,
        })
    }

    /// `f` as a value of function type `params -> ret`, `fails` saying whether `f` may: where
    /// the type may and `f` cannot, a function returning `f`'s value as a success (spec
    /// §8.1); otherwise [`Self::fn_value`].
    fn value_of_type(&mut self, f: &str, fails: bool, params: &[Ty], ret: &Ty) -> String {
        match ret {
            Ty::Fallible(value) if !fails => self.fallible_value(f, params, value),
            _ => self.fn_value(f, params, ret),
        }
    }

    /// `f`, which cannot fail, as a value of the fallible function type `params !-> value`: a
    /// function that calls it and hands back its value as a success, made once (spec §8.1).
    fn fallible_value(&mut self, f: &str, params: &[Ty], value: &Ty) -> String {
        let name = format!("{f}__as_fallible");
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let ret = Ty::fallible(value.clone());
        let passes = self.passes_result(&ret);
        let ret_c = self.c_ty(&ret);
        let mut list: Vec<String> =
            params.iter().enumerate().map(|(i, p)| format!("{} a{i}", self.c_ty(p))).collect();
        if passes {
            let a = self.allocator_ptr();
            list.push(format!("{} a{}", self.c_ty(&a), list.len()));
        }
        let (args, unused) = self.forwarded_args(f, list.len(), passes);
        let list = if list.is_empty() { "void".to_owned() } else { list.join(", ") };
        let call = format!("{f}({})", args.join(", "));
        let value = match value {
            Ty::Void => call,
            _ => {
                let c = self.c_ty(value);
                self.put_text(&c, "dz_r.value", &call)
            }
        };
        let _ = writeln!(self.helper_protos, "static {ret_c} {name}({list});");
        let _ = write!(
            self.helper_defs,
            "static {ret_c} {name}({list}) {{
    {unused}{ret_c} dz_r;
    memset(&dz_r, 0, sizeof dz_r);
    {value};
    dz_r.ok = true;
    return dz_r;
}}

"
        );
        name
    }

    /// `f` as a value of function type `params -> ret`: `f` itself, or a function that
    /// stands in for it where one of the two takes a result placement and the other does
    /// not, made once.
    fn fn_value(&mut self, f: &str, params: &[Ty], ret: &Ty) -> String {
        let passes = self.passes_result(ret);
        if passes == self.named_takes_result(f) {
            return f.to_owned();
        }
        let name = format!("{f}__as_value");
        if !self.helpers.insert(name.clone()) {
            return name;
        }
        let ret_c = self.c_ty(ret);
        let mut list: Vec<String> =
            params.iter().enumerate().map(|(i, p)| format!("{} a{i}", self.c_ty(p))).collect();
        if passes {
            let a = self.allocator_ptr();
            list.push(format!("{} a{}", self.c_ty(&a), list.len()));
        }
        let (args, unused) = self.forwarded_args(f, list.len(), passes);
        let list = if list.is_empty() { "void".to_owned() } else { list.join(", ") };
        let ret_kw = if ret_c == "void" { "" } else { "return " };
        let _ = writeln!(self.helper_protos, "static {ret_c} {name}({list});");
        let _ = write!(
            self.helper_defs,
            "static {ret_c} {name}({list}) {{\n    {unused}{ret_kw}{f}({});\n}}\n\n",
            args.join(", ")
        );
        name
    }

    /// The fields of struct `sym` it keeps an owner arena for (spec §14.6, T-0120), by index
    /// and C name. None in a struct with a base or a derived type, whose layout begins with
    /// its base's: a slot there would move the fields after it (their values build on the
    /// heap instead, as with regions off). None either in a struct that crosses a library's
    /// C surface, so that C sees the fields it declares (T-0602).
    fn arena_fields(&self, sym: SymbolId) -> Vec<(usize, String)> {
        let Some(p) = self.placements else { return Vec::new() };
        if self.crossing.contains(&sym) {
            return Vec::new();
        }
        let fields = p.arenas().of(sym);
        if fields.is_empty() || self.table.struct_sig(sym).is_none_or(|s| s.base.is_some()) {
            return Vec::new();
        }
        if self.inherited_from(sym) {
            return Vec::new();
        }
        fields.iter().map(|f| (f.index, names::field(&f.name))).collect()
    }

    /// Whether a struct of the program inherits from `sym` (spec §7.3).
    fn inherited_from(&self, sym: SymbolId) -> bool {
        (0..self.res.symbols.len() as u32)
            .any(|i| self.table.struct_sig(SymbolId(i)).is_some_and(|s| s.base == Some(sym)))
    }

    /// `^mut OwnerArena`, what an arena slot holds.
    fn owner_arena_ptr(&self) -> Option<Ty> {
        let a = self.res.lookup(self.res.prelude, "OwnerArena")?;
        Some(Ty::Ptr { mutable: true, inner: std::sync::Arc::new(Ty::plain(a)) })
    }

    /// `TurnArena`, the two regions a local uses in turn (T-0398).
    fn turn_arena(&self) -> Option<Ty> {
        Some(Ty::plain(self.res.lookup(self.res.prelude, "TurnArena")?))
    }

    /// The C name of `TurnArena`'s method `name`.
    fn turn_method(&mut self, name: &str) -> Option<String> {
        let sym = self.res.lookup(self.res.prelude, "TurnArena")?;
        let method = BodyOwner::Method { owner: sym, name: name.to_owned() };
        self.member_name(sym, &[], &method, name)
    }

    /// The runtime of owner arenas, written once: `dz_arena_get(slot, parent)`, which
    /// makes the arena the first time a value is placed in it, from the allocator its
    /// field's container keeps (where the owner lives); `dz_arena_reset`, as the field is
    /// cleared; and `dz_arena_unmake`, after the field's elements are dropped, which free
    /// into it. `None` without `std`'s `OwnerArena`.
    fn arena_fns(&mut self) -> Option<()> {
        if self.helpers.contains("dz_arena_get") {
            return Some(());
        }
        let p = self.owner_arena_ptr()?;
        let Ty::Ptr { inner, .. } = &p else { return None };
        let Ty::Named { sym, .. } = **inner else { return None };
        let method = |name: &str| BodyOwner::Method { owner: sym, name: name.to_owned() };
        let make = self.member_name(sym, &[], &method("make"), "make")?;
        let reset = self.member_name(sym, &[], &method("reset"), "reset")?;
        let unmake = self.member_name(sym, &[], &method("unmake"), "unmake")?;
        self.helpers.insert("dz_arena_get".to_owned());
        let a = self.c_ty(&p);
        let alloc = self.allocator_ptr();
        let alloc = self.c_ty(&alloc);
        let heap = self.heap_arg(&make);
        let _ = writeln!(self.helper_protos, "static {a} dz_arena_get({a}* slot, {alloc} parent);");
        let _ = writeln!(self.helper_protos, "static void dz_arena_reset({a} a);");
        let _ = writeln!(self.helper_protos, "static void dz_arena_unmake({a} a);");
        let _ = write!(
            self.helper_defs,
            "static {a} dz_arena_get({a}* slot, {alloc} parent) {{\n    \
             if (*slot == NULL) {{ *slot = {make}(parent{heap}); }}\n    return *slot;\n}}\n\n"
        );
        let _ = write!(
            self.helper_defs,
            "static void dz_arena_reset({a} a) {{\n    if (a != NULL) {{ {reset}(a); }}\n}}\n\n"
        );
        let _ = write!(
            self.helper_defs,
            "static void dz_arena_unmake({a} a) {{\n    if (a != NULL) {{ {unmake}(a); }}\n}}\n\n"
        );
        Some(())
    }

    /// The heap, as the one argument a call the compiler writes itself passes `f` past the
    /// others, when `f` takes a result placement.
    fn heap_args(&mut self, f: &str) -> Vec<ir::Expr> {
        if self.named_takes_result(f) {
            vec![ir::Expr::constant(self.heap_placement_text())]
        } else {
            Vec::new()
        }
    }

    /// `#line` for a declaration at `span` of `file`, as a statement's is written; `None`
    /// where line directives are off. C written for the declaration but outside its body (a
    /// helper lifted out of it, its out form's wrapper, a static's getter) carries it too, or
    /// it takes the last `#line` before it, another function's (T-0410).
    pub(crate) fn decl_line(&self, file: dz_span::FileId, span: dz_span::Span) -> Option<String> {
        if !self.line_directives {
            return None;
        }
        let f = self.map.try_get(file)?;
        let line = f.location(span.start as usize).line;
        let path = f.path().display().to_string().replace('\\', "/");
        Some(format!("#line {line} \"{path}\"\n"))
    }

    /// `^mut Allocator`: what `#placement` is, and a result placement.
    fn allocator_ptr(&self) -> Ty {
        match self.res.lookup(self.res.prelude, "Allocator") {
            Some(a) => Ty::Ptr { mutable: true, inner: std::sync::Arc::new(Ty::plain(a)) },
            None => Ty::Error,
        }
    }

    /// Whether the function asked for under C name `name` is emitted in its out form
    /// (`lower::out_kind`), and which, named with `lower::OUT_SUFFIX`.
    pub fn out_form(&self, name: &str) -> Option<lower::OutKind> {
        if self.value_fns.contains(name) {
            return None;
        }
        self.bodies.get(name).and_then(|b| lower::out_kind(self, b))
    }

    /// Whether `body` is a constant whose function computes its value, `const RATE: f64 = 0.1`:
    /// each file that reads one then has the number itself (T-1534). The one that gives the
    /// address of its object is left alone, as a copy of it would be another object.
    fn constant_by_value(&mut self, body: &Body) -> bool {
        matches!(body.owner, BodyOwner::Const(_) | BodyOwner::AssocConst { .. })
            && lower::small_body(body)
            && lower::constant_text(self, body).is_none()
    }

    /// Emits one function: its prototype, and its definition lowered from its body. A body
    /// in its out form is two: itself, and the function under its own name that returns its
    /// result struct, each copied where the body would be.
    fn function(&mut self, req: Request<'a>, unguarded: HashSet<dz_hir::ExprId>) {
        let _ = req.kind;
        let lowered = lower::lower(self, &req.body, &req.name, unguarded);
        let mut fns = Vec::new();
        match lowered.wrapper {
            Some((proto, def)) => {
                fns.push((
                    format!("{}{}", req.name, lower::OUT_SUFFIX),
                    lowered.proto,
                    lowered.def,
                ));
                fns.push((req.name.clone(), proto, def));
            }
            None => fns.push((req.name.clone(), lowered.proto, lowered.def)),
        }
        let key = (req.body.file, req.body.span);
        // `std`'s own functions are left to link-time optimisation (`copied_body`).
        let small = self.small_spans.contains(&key)
            && (req.file.ends_with(".inst.c")
                || self.res.module_of_file(req.body.file) != Some(self.ws.prelude))
            || self.constant_by_value(&req.body);
        for (name, proto, def) in fns {
            self.protos.push(format!("{proto};"));
            if self.inline_spans.contains(&key) {
                self.inline_names.insert(name.clone());
                if self.forced_spans.contains(&key) {
                    self.forced_names.insert(name.clone());
                }
            } else if self.optimized
                && copied_body(&req.body, &req.file, self.copy_instances, small)
            {
                self.inline_names.insert(name.clone());
            }
            self.defs.push((req.file.clone(), name, def, proto));
        }
    }

    /// The path a `SourceLocation`, `#file` or a panic names `file` by: relative to the root
    /// project's directory, so it is the same however `dz` was given the project's path
    /// (spec §12.7; the user's call, T-0188). A file outside it, a dependency beside the
    /// project, is reached with `..`; one with no place on disk, `std`'s, keeps its name.
    pub fn location_path(&mut self, file: dz_span::FileId) -> String {
        if let Some(p) = self.location_paths.get(&file) {
            return p.clone();
        }
        let Some(path) = self.map.try_get(file).map(|f| f.path().to_path_buf()) else {
            return String::new();
        };
        // One of `std`'s is in no folder.
        let shown = match path.starts_with("<std>") {
            true => path,
            false => {
                let root = &self.ws.module(self.ws.root).root_dir;
                let root = self.root_on_disk.get_or_insert_with(|| root.canonicalize().ok());
                let shown = root.as_ref().and_then(|root| relative_to(&path, root));
                shown.unwrap_or(path)
            }
        };
        let shown = shown.display().to_string().replace('\\', "/");
        self.location_paths.insert(file, shown.clone());
        shown
    }

    /// A source location as a constant of each file that names it, `dz_l_…`, or in a debug build
    /// a row of one, `dz_l_…[2]`, named by the C
    /// function `within` it is in and its place there. Written in place, `(dz_SourceLocation){ … }`, each call built it on the
    /// stack in three 8-byte stores and copied it out in 16-byte loads no store could
    /// forward: clang's `frame` ran 12% more cycles than reading it from a constant.
    pub fn location(
        &mut self,
        within: &str,
        file: &str,
        function: &str,
        line: u32,
        column: u32,
    ) -> String {
        let within_std = file.starts_with("<std>");
        let file = self.string_literal(file);
        let function = self.string_literal(function);
        let init = format!("{{ {file}, {function}, {line}, {column} }}");
        let fnv = |bytes: &[u8]| {
            let mut h: u64 = 0xCBF2_9CE4_8422_2325;
            for &b in bytes {
                h ^= u64::from(b);
                h = h.wrapping_mul(0x0100_0000_01B3);
            }
            h
        };
        // Named by the C function it is in and its place among that function's locations,
        // not by its line: a line that moves above it then changes its text alone, which an
        // incremental build puts into the files without putting them together (T-0650).
        // A location named again in the same function, as a drop's on each path out, is the
        // one constant.
        //
        // A debug build has one for every sum too (T-1640), and a reload puts all of them in its
        // object. So there `std`'s, whose lines never move, are named by what they say, one for all
        // of a generic's instances, and any other function's are one constant, a row for each.
        if !self.optimized && within_std {
            let name = format!("dz_l_{:016x}", fnv(init.as_bytes()));
            self.locations.insert(name.clone(), init);
            return name;
        }
        let names = match self.location_names.get_mut(within) {
            Some(names) => names,
            None => self.location_names.entry(within.to_owned()).or_default(),
        };
        if let Some(n) = names.get(&init) {
            return n.clone();
        }
        if !self.optimized {
            let table = format!("dz_l_{:016x}", fnv(within.as_bytes()));
            let name = format!("{table}[{}]", names.len());
            names.insert(init.clone(), name.clone());
            match self.locations.get_mut(&table) {
                Some(rows) => rows.insert_str(rows.len() - 2, &format!(", {init}")),
                None => {
                    self.locations.insert(table, format!("{{ {init} }}"));
                }
            }
            return name;
        }
        let mut key = within.as_bytes().to_vec();
        key.extend_from_slice(format!(" {}", names.len()).as_bytes());
        let mut name = format!("dz_l_{:016x}", fnv(&key));
        // Two lowerings of one function that do not agree, which none is known to do, keep
        // each location right: the second is named by what it says.
        if self.locations.get(&name).is_some_and(|had| *had != init) {
            name = format!("dz_l_{:016x}", fnv(init.as_bytes()));
        }
        names.insert(init.clone(), name.clone());
        self.locations.insert(name.clone(), init);
        name
    }

    /// A string literal's bytes as a static array, shared by every use of the same text in
    /// a file. Named by its text, so the name does not depend on what else the program says.
    fn string_literal(&mut self, text: &str) -> String {
        self.byte_literal(text.as_bytes())
    }

    /// Bytes as a static `char` array with a zero after them, shared by every use of the
    /// same bytes in a file: a string literal's, or a file's that `#load` read (spec §12.7).
    /// Named by its bytes, so the name does not depend on what else the program says.
    fn byte_literal(&mut self, bytes: &[u8]) -> String {
        if let Some(n) = self.strings.get(bytes) {
            return n.clone();
        }
        // FNV-1a: the same in every build, unlike `std`'s hasher.
        let mut h: u64 = 0xCBF2_9CE4_8422_2325;
        for &b in bytes {
            h ^= u64::from(b);
            h = h.wrapping_mul(0x0100_0000_01B3);
        }
        let name = format!("dz_s_{h:016x}");
        // `cl.exe` refuses a string literal of more than 16,380 bytes (C2026), and one joined
        // from pieces past 65,535 (C1091): a file `#load` reads may be megabytes. Past the
        // first limit the array is written a byte at a time, which any size may be.
        let lit = if bytes.len() > 16_000 {
            let mut lit = String::with_capacity(bytes.len() * 5 + 8);
            lit.push('{');
            for (i, b) in bytes.iter().enumerate() {
                if i % 24 == 0 {
                    lit.push('\n');
                }
                let _ = write!(lit, "'\\x{b:02x}',");
            }
            lit.push_str("\n0 }");
            lit
        } else {
            let mut lit = String::from("\"");
            let mut octal = false;
            let mut question = false;
            for &b in bytes {
                // A digit after an octal escape is its own character, since the escape has
                // its three digits, but `cl.exe` warns that it may not be (C4125): the
                // literal is closed and opened again between the two, which C joins
                // (`"\247" "14"`).
                if octal && b.is_ascii_digit() {
                    lit.push_str("\" \"");
                }
                octal = false;
                match b {
                    b'"' => lit.push_str("\\\""),
                    b'\\' => lit.push_str("\\\\"),
                    b'\n' => lit.push_str("\\n"),
                    b'\t' => lit.push_str("\\t"),
                    b'\r' => lit.push_str("\\r"),
                    // `??=` and the other trigraphs are still read in strict C11: a `?`
                    // after a `?` is escaped, so none ever forms.
                    b'?' if question => lit.push_str("\\?"),
                    0x20..=0x7e => lit.push(b as char),
                    _ => {
                        let _ = write!(lit, "\\{b:03o}");
                        octal = true;
                    }
                }
                question = b == b'?';
            }
            lit.push('"');
            lit
        };
        self.string_texts.insert(name.clone(), lit);
        self.strings.insert(bytes.to_owned(), name.clone());
        name
    }

    /// What the `#load` or `#load_bytes` whose path is `path` in `body` read (spec §12.7):
    /// the checker refused any it could not.
    fn loaded_bytes(&self, file: dz_span::FileId, path: dz_span::Span) -> &[u8] {
        match self.map.loaded(file, path.start).map(|l| &l.bytes) {
            Some(Ok(b)) => b,
            _ => &[],
        }
    }
}

/// `path`, made absolute first, relative to `dir`, which is, with `..` for each step `dir` goes
/// below their common part; `None` where it cannot be found on disk.
fn relative_to(path: &std::path::Path, dir: &std::path::Path) -> Option<std::path::PathBuf> {
    let path = std::fs::canonicalize(path).ok()?;
    let common = path.components().zip(dir.components()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return None;
    }
    let mut out = std::path::PathBuf::new();
    for _ in dir.components().skip(common) {
        out.push("..");
    }
    for c in path.components().skip(common) {
        out.push(c);
    }
    Some(out)
}
