//! `dz build --backend c` and `dz run --backend c`: the C backend's prototype build (T-0338).
//!
//! Analysis as for C++, then `dz_c` writes C into `build/c`, a C compiler (`--cc`, or `DZ_CC`,
//! or for a debug build the TCC shipped with `dz`, or the system's: `c_compiler`) compiles
//! each `.c` file into `build/c/obj`, and links `build/bin/<module>`. An object is reused
//! when its source and flags are what built it, so an edit recompiles only the files whose
//! text changed; `std`'s and the runtime's are compiled once per user and shared between
//! projects (`SHARED_SOURCES`, T-0350).

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use std::collections::{BTreeMap, HashMap, HashSet};

use dz_project::{ModuleId, Optimize};

use crate::native::fnv1a;

/// The compilers a build was told to use: `--cc` and `--cxx`. Either left out is chosen
/// as [`c_compiler`] and [`cxx_of`] say.
#[derive(Clone, Copy, Default)]
pub struct Compilers<'a> {
    pub cc: Option<&'a str>,
    pub cxx: Option<&'a str>,
}

pub struct CArgs<'a> {
    pub entry: &'a str,
    pub options: &'a dz_driver::BuildOptions,
    pub compilers: Compilers<'a>,
    pub run: bool,
    pub line_directives: bool,
    pub timings: bool,
    /// `dz c`: write the C and stop, needing no C compiler.
    pub emit_only: bool,
    /// What `dz run` gives the program, after `--`.
    pub program_args: &'a [String],
    /// Of a build in a process that will make another: called once what was asked for is there,
    /// before what the next build is to find is written, which nobody waits for (T-1596).
    pub ready: Option<&'a dyn Fn()>,
    /// Whether what the analysis warns of has been said: by a build through Cranelift that this one
    /// takes the place of (T-1606).
    pub warned: bool,
}

/// An analysis, never freed where its process ends with the build (T-0187), and freed where that
/// makes another.
struct Analysed {
    analysis: std::mem::ManuallyDrop<crate::build::Analysis>,
    again: bool,
}

impl std::ops::Deref for Analysed {
    type Target = crate::build::Analysis;
    fn deref(&self) -> &crate::build::Analysis {
        &self.analysis
    }
}

impl Drop for Analysed {
    fn drop(&mut self) {
        if self.again {
            // SAFETY: dropped here and nowhere else, and not read again.
            unsafe { std::mem::ManuallyDrop::drop(&mut self.analysis) }
        }
    }
}

/// The lock of a build of `entry` into `c_dir`, where `entry` is a project. What is not one is
/// refused when it is loaded, and its folder is left as it was.
fn lock(entry: &str, c_dir: &Path) -> Option<crate::native::TreeLock> {
    let entry = Path::new(entry);
    let project = match entry.is_dir() {
        true => entry.join("dazzle.toml").is_file(),
        false => entry.is_file() && entry.extension().is_none_or(|e| e != "dz"),
    };
    project.then(|| crate::native::TreeLock::of_build(c_dir)).flatten()
}

/// Where the C backend builds what `args` say.
fn folder(args: &CArgs<'_>) -> PathBuf {
    let mut c_dir = crate::project_root(args.entry).join("build").join("c");
    // A build for another target has a folder of its own, the same shape again, as `dz
    // test`'s does, so it never overwrites the host's (spec §16.1).
    if dz_project::build_target(Path::new(args.entry), args.options.target)
        == dz_project::Target::Web
    {
        c_dir = c_dir.join("web");
    }
    // A profiled build's C is its own too: every function in it is timed, so none of it
    // may stand in for an unprofiled build's, nor the other way about (T-0510).
    if args.options.profile {
        c_dir = c_dir.join("profile");
    }
    // Nor one whose code `dz dev` swaps, which is a library (`hot.rs`).
    if args.options.hot {
        c_dir = crate::project_root(args.entry).join("build").join("dev").join("c");
    }
    c_dir
}

/// Whether what the C backend built of `args` last still holds.
#[cfg(all(feature = "cranelift", not(target_family = "wasm")))]
pub(crate) fn holds(args: &CArgs<'_>) -> bool {
    !args.options.hot && crate::fresh::check(&folder(args), &key(args, "c")).is_some()
}

/// What decides what `backend` makes of `args`, for the stamp a build leaves.
fn key(args: &CArgs<'_>, backend: &str) -> String {
    // Both compilers named: either changes what is built.
    let Compilers { cc, cxx } = args.compilers;
    let named = format!("{} {}", cc.unwrap_or(""), cxx.unwrap_or(""));
    let key = crate::fresh::key(args.entry, args.options, Some(&named), args.line_directives);
    format!("{key}backend {backend}\n")
}

pub fn cmd(args: CArgs<'_>) -> ExitCode {
    let c_dir = folder(&args);
    if args.emit_only {
        let _held = lock(args.entry, &c_dir);
        return emit_only(&args, &c_dir);
    }
    // Said before anything is analysed, as a missing system compiler is not: without
    // Emscripten nothing a web build does past `dz c` can be done.
    let web = dz_project::build_target(Path::new(args.entry), args.options.target)
        == dz_project::Target::Web;
    // A library is no program: nothing starts it, and nothing profiles it (spec §15.5).
    let library = dz_project::build_output(Path::new(args.entry));
    let is_library = library != dz_project::OutputKind::Executable;
    if is_library {
        let refused = if args.run {
            Some("this project builds a library, so there is no program to run: `dz build` makes the library and its C header")
        } else if web {
            Some("a library is not built for the web yet: a web build makes a page")
        } else if args.options.profile {
            Some("a library is not profiled: a profile is written as a program ends")
        } else {
            None
        };
        if let Some(why) = refused {
            eprintln!("error: {why} (spec §15.5)");
            return ExitCode::FAILURE;
        }
    }
    if web && args.compilers.cc.is_none() && crate::web::find_emcc().is_none() {
        eprintln!("{}", crate::web::NO_EMCC);
        return ExitCode::FAILURE;
    }
    let backend = Backend {
        name: "c".to_owned(),
        place: c_dir.clone(),
        reads_store: false,
        build: &|analysis, c_dir, reusing, timings| {
            build(
                analysis,
                c_dir,
                dz_c::Mode::Program,
                optimize_of(analysis),
                args.compilers,
                args.line_directives,
                reusing,
                timings,
            )
        },
    };
    cmd_with(&args, c_dir, &backend, web, is_library)
}

/// What a backend is to [`cmd_with`].
pub(crate) struct Backend<'a> {
    /// Its name, and whatever of its own decides what it makes.
    pub name: String,
    /// The folder whose `bin/` the program is put in, which one build at a time has: the C
    /// backend's, whichever of the two makes it, so that a program is where it was (T-1606).
    pub place: PathBuf,
    /// Whether an edit's build reads all that the last one kept, where C's mostly puts its new texts
    /// in the files that are there (T-0424).
    pub reads_store: bool,
    #[allow(clippy::type_complexity)]
    pub build: &'a dyn Fn(
        &crate::build::Analysis,
        &Path,
        Option<Reusing<'_>>,
        &mut dz_driver::Timings,
    ) -> Result<Built, ExitCode>,
}

/// `dz build` and `dz run` by `backend`, into `c_dir`: nothing at all where the last build still
/// holds, else analysed and built, with what it leaves the next one, and then run.
pub(crate) fn cmd_with(
    args: &CArgs<'_>,
    c_dir: PathBuf,
    backend: &Backend<'_>,
    web: bool,
    is_library: bool,
) -> ExitCode {
    // One `dz` at a time in the folder, from asking whether the last build still holds until
    // the program is there: a `dz run` beside an editor's build wrote the same C and the same
    // objects as it did (T-0851). Let go before the program runs, for as long as that takes.
    let held = std::cell::Cell::new(lock(args.entry, &backend.place));
    // What goes beside the program, copied before it runs (T-0716).
    let carry = |exe: &Path, carried: Option<(PathBuf, Vec<String>)>| {
        if let (Some((from, entries)), Some(bin)) = (carried, exe.parent()) {
            let record = backend.place.join("obj").join("dz").join("files.txt");
            if let Err(e) = crate::files::carry(&from, &entries, bin, exe, &record) {
                eprintln!("error: {e}");
                return false;
            }
        }
        true
    };
    let done = |exe: &Path, carried: Option<(PathBuf, Vec<String>)>| {
        if !carry(exe, carried) {
            return ExitCode::FAILURE;
        }
        drop(held.take());
        let program = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("program");
        let profile = crate::profile::path_for(&crate::project_root(args.entry), program);
        // A page runs in a browser, served from localhost (T-0501).
        if args.run && web {
            if !args.program_args.is_empty() {
                eprintln!("warning: a page is given no arguments, so what is after `--` is unused");
            }
            return crate::web::serve(exe);
        }
        if args.run {
            // A profiled run's report, read back as text once it ends, a panic's included
            // (T-0510).
            if args.options.profile {
                let _ = std::fs::remove_file(&profile);
                let _ = std::fs::remove_file(crate::profile::trace_for(&profile));
            }
            let code = crate::run_program(exe, args.program_args);
            if args.options.profile {
                crate::profile::after_run(&profile, program);
            }
            return code;
        }
        println!("built {}", exe.display());
        if is_library {
            let root = crate::project_root(args.entry).join("build");
            let name = exe.file_stem().map(|s| s.to_string_lossy().into_owned());
            let name = name.unwrap_or_default();
            let bare = name.strip_prefix("lib").unwrap_or(&name);
            let header = [name.as_str(), bare]
                .map(|n| crate::library::header_path(&root, n))
                .into_iter()
                .find(|h| h.is_file());
            if let Some(h) = header {
                println!("its C header is {}", h.display());
            }
        }
        if args.options.profile {
            println!(
                "it writes its profile to {} as it ends; `dz profile` reads it",
                profile.display()
            );
        }
        ExitCode::SUCCESS
    };

    // Nothing changed since the last build like this one: say so, with what it warned about,
    // and run what it made, without analysing anything, as the C++ build does (T-0192).
    let key = key(args, &backend.name);
    let started = Instant::now();
    // `dz dev` asks for a build when there is something new, so one looks for no stamp and leaves none:
    // to write it took 60 ms of the 820 a reload of 50 modules did (T-1596).
    let stamps = !args.options.hot;
    let found = Some(())
        .filter(|()| stamps)
        .and_then(|()| crate::fresh::check(&c_dir, &key))
        .filter(|f| !is_library || crate::library::complete(&f.exe));
    if let Some(mut found) = found {
        // Named as the build that made it named it, where it is not under `c_dir`.
        if let Some(name) = found.exe.file_name() {
            if is_library {
                found.exe = crate::project_root(args.entry).join("build").join(name);
            } else if backend.place != c_dir {
                found.exe = backend.place.join("bin").join(name);
            }
        }
        if !args.warned {
            eprint!("{}", found.warnings);
        }
        if args.timings {
            let mut timings = dz_driver::Timings::default();
            timings.lap("up to date", started);
            crate::print_timings(&timings);
        }
        return done(&found.exe, found.carried);
    }

    // What the last build recorded of each module decides which modules this one checks for
    // ownership, instantiates and lowers: the ones an edit can affect (T-0197, T-0349).
    // A library is lowered whole: an edit to what it exports changes which structs C sees, and
    // so how other modules lay them out (`dz_c`'s `crossing`).
    let reuse_mode = crate::reuse::mode().filter(|_| !is_library);
    let records = reuse_mode.map(|_| {
        let std = {
            let (lines, options) = (args.line_directives, args.options);
            crate::std_pieces::StdPieces::new(&c_dir, lines, options.profile, options.hot)
        };
        let records = crate::reuse::Records::load(&c_dir, &key, std);
        if backend.reads_store {
            records.read_ahead();
        }
        records
    });
    let select: &dyn dz_driver::Selector = match &records {
        Some(r) => r,
        None => &dz_driver::Everything,
    };
    let analysis = Analysed {
        analysis: std::mem::ManuallyDrop::new(crate::analyse_selecting_for_build(
            args.entry,
            args.options,
            args.compilers,
            select,
        )),
        again: args.ready.is_some(),
    };
    if let Some(failure) = records.as_ref().and_then(|r| r.failure()) {
        eprintln!("{failure}");
        return ExitCode::FAILURE;
    }
    // The ownership warnings of the modules not checked again, as their last build gave them.
    let replayed = match (&records, &analysis.ws) {
        (Some(r), Some(ws)) => r.kept_warnings(ws, analysis.finished.as_ref()),
        _ => String::new(),
    };
    if !args.warned || analysis.diags.has_errors() {
        if !analysis.diags.is_empty() {
            dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
        }
        eprint!("{replayed}");
    }
    if analysis.diags.has_errors() {
        return crate::failure(&analysis.diags);
    }
    let mut timings = analysis.timings.clone();
    let reusing =
        records.as_ref().map(|r| Reusing { records: r, verify: reuse_mode == Some(true) });
    let mut built = (backend.build)(&analysis, &c_dir, reusing, &mut timings);
    // How long it took is known when all of it is done.
    if let (Ok(b), Some(ready), false) = (&built, args.ready, args.timings) {
        if !carry(&b.exe, analysis.ws.as_ref().and_then(crate::fresh::carried)) {
            return ExitCode::FAILURE;
        }
        ready();
    }
    if let Ok(b) = &mut built {
        let started = Instant::now();
        // The stamp and the records are of different files, so they are written at once (T-1616).
        std::thread::scope(|scope| {
            if stamps {
                let mut warnings = if analysis.diags.is_empty() {
                    String::new()
                } else {
                    dz_diag::render_to_string(&analysis.map, &analysis.diags)
                };
                warnings.push_str(&replayed);
                let (c_dir, key, map) = (&c_dir, &key, &analysis.map);
                let (cc, exe, libs) = (b.cc.clone(), b.exe.clone(), b.libs.clone());
                if let Some(ws) = &analysis.ws {
                    let write = move || {
                        crate::fresh::write(c_dir, key, (ws, map), &cc, &exe, &libs, &warnings)
                    };
                    // One not written is a next build that does not know nothing changed.
                    let _ = std::thread::Builder::new().spawn_scoped(scope, write);
                }
            }
            if let Some(r) = &records {
                // What the modules lowered were placed with, and which modules that placed.
                let (placements, placed) = match (&b.placements, &analysis.placements) {
                    (Some(all), _) => {
                        r.forget_facts();
                        (Some(all), None)
                    }
                    (None, p) => (p.as_ref(), analysis.placed.as_ref()),
                };
                if let Some(placements) = placements {
                    let store = (&b.store, b.layout.as_ref());
                    let written =
                        r.write(&analysis, placements, placed, store, &b.facts, b.reflects);
                    if written.is_some() && args.ready.is_some() {
                        r.remember(std::mem::take(&mut b.store));
                    }
                }
            }
        });
        timings.lap("build stamp", started);
    }
    if args.timings {
        crate::print_timings(&timings);
    }
    match built {
        Ok(b) => done(&b.exe, analysis.ws.as_ref().and_then(crate::fresh::carried)),
        Err(code) => code,
    }
}

/// `dz c`: the whole program's C written into `build/c`, as `dz build` would write it, and
/// nothing compiled, so it needs no C compiler. No stamp or records are written, so the next
/// `dz build` lowers what it needs as if this had not run.
fn emit_only(args: &CArgs<'_>, c_dir: &Path) -> ExitCode {
    let analysis = std::mem::ManuallyDrop::new(crate::analyse_for_build(
        args.entry,
        args.options,
        args.compilers,
    ));
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    if analysis.diags.has_errors() {
        return crate::failure(&analysis.diags);
    }
    let mut timings = analysis.timings.clone();
    let written = write(
        &analysis,
        c_dir,
        dz_c::Mode::Program,
        optimize_of(&analysis),
        args.line_directives,
        None,
        &mut timings,
    );
    if args.timings {
        crate::print_timings(&timings);
    }
    match written {
        Ok((out, _, _)) => {
            if let Some(header) = &out.header {
                let dir = crate::project_root(args.entry).join("build");
                if let Err(code) = crate::library::write_header(&dir, header) {
                    return code;
                }
            }
            let n = out.files.len();
            println!("generated {n} file{} in {}", if n == 1 { "" } else { "s" }, c_dir.display());
            ExitCode::SUCCESS
        }
        Err(code) => code,
    }
}

/// The C files whose text is the same whatever the program (T-0350): `std`'s, and the
/// runtime's in one of two forms, with threads or without. Their objects are compiled once per
/// user and shared (`shared::c_object_dir`).
const SHARED_SOURCES: [&str; 3] = ["std.c", "std.inst.c", "dz_rt.c"];

/// What a compile that succeeded leaves to do: record the key of a project's own object and
/// the headers it read, or move a shared one onto its name.
enum Done {
    Key { source: PathBuf, obj: PathBuf, path: PathBuf, key: String },
    Shared { temp: PathBuf, obj: PathBuf },
}

impl Done {
    /// After a compile that failed: a shared object's half-written file goes.
    fn discard(self) {
        if let Done::Shared { temp, .. } = self {
            let _ = std::fs::remove_file(temp);
        }
    }
}

/// What [`build`] made: the executable, the C compiler that made it, and the libraries'
/// objects linked into it, which the build stamp records (`fresh.rs`).
pub struct Built {
    pub exe: PathBuf,
    pub cc: String,
    pub libs: Vec<PathBuf>,
    /// Every piece the files were put together from, and each module lowered with its facts,
    /// for the records (`reuse::Records::write`), with where the pieces lowered are in the
    /// files (T-0424).
    pub store: dz_c::Store,
    pub layout: Option<dz_c::Layout>,
    pub facts: Vec<(dz_project::ModuleId, u64)>,
    pub reflects: bool,
    /// Every body placed, when analysis placed only some modules and lowering needed more
    /// (T-0291): what the modules lowered were placed with.
    pub placements: Option<dz_flow::placement::Placements>,
}

/// The last build's records, which a build that analysed only some modules lowers the others
/// from; with `verify`, `DZ_INCREMENTAL=verify`, it lowers the whole program too and fails on
/// any file that differs (T-0349).
#[derive(Clone, Copy)]
pub struct Reusing<'a> {
    pub records: &'a crate::reuse::Records,
    pub verify: bool,
}

impl Reusing<'_> {
    /// Says, to a build that verifies, that `std` came from the cache.
    pub(crate) fn say_whose_std(&self) {
        if self.records.keeps_only_std() {
            eprintln!("note: DZ_INCREMENTAL=verify: `std`'s C was another program's");
        }
    }
}

/// Writes the C of an analysed program into `c_dir`, compiles it there and links it into
/// `c_dir/bin`: the program, or with `mode` the binary `dz test` or `dz bench` runs. What went
/// wrong is said on standard error, and the exit code returned.
#[allow(clippy::too_many_arguments)]
pub fn build(
    analysis: &crate::build::Analysis,
    c_dir: &Path,
    mode: dz_c::Mode,
    optimize: Optimize,
    compilers: Compilers<'_>,
    line_directives: bool,
    reusing: Option<Reusing<'_>>,
    timings: &mut dz_driver::Timings,
) -> Result<Built, ExitCode> {
    let (out, started, placements) =
        write(analysis, c_dir, mode, optimize, line_directives, reusing, timings)?;
    let ws = analysis.ws.as_ref().expect("written, so analysed");
    let res = analysis.resolution.as_ref().expect("written, so analysed");
    // A web build is compiled by Emscripten's `emcc` and linked into `build/web/`: the
    // program's `<name>.js` and `.wasm` (T-0501), and `index.html`, a page of `dz`'s own
    // (T-0674). What below is chosen by the system the
    // program runs on is chosen by the target, never by the host's `cfg!`.
    let web = ws.target == dz_project::Target::Web;
    let obj_dir = c_dir.join("obj");
    // A library's own build; `dz test` of one makes a program, as of any project.
    let library = (mode == dz_c::Mode::Program && ws.module(ws.root).is_library())
        .then(|| ws.module(ws.root).build.output);
    // A program whose code can be swapped while it runs, a library itself (`hot.rs`).
    let hot = ws.hot && mode == dz_c::Mode::Program;
    if let Some(why) = library.and_then(|_| crate::library::refused(ws)) {
        eprintln!("error: {why}");
        return Err(ExitCode::FAILURE);
    }
    let bin_dir = match library {
        // In `build/` itself, beside its header: what another project's build is pointed at.
        Some(_) => c_dir.parent().unwrap_or(c_dir).to_path_buf(),
        None if web => crate::web::page_dir(c_dir),
        None => c_dir.join("bin"),
    };
    for d in [&obj_dir, &bin_dir] {
        if let Err(e) = std::fs::create_dir_all(d) {
            eprintln!("error: cannot create {}: {e}", d.display());
            return Err(ExitCode::FAILURE);
        }
    }

    let Chosen { cc, native } = c_compiler(compilers.cc, optimize, ws, library.is_some(), c_dir);
    // What compiles the libraries: another compiler where they are DLLs (T-0779).
    let native_cc = native.clone().unwrap_or_else(|| cc.clone());
    let without_dlls = |why: &str, remember: bool, timings: &mut dz_driver::Timings| {
        let compilers = Compilers { cc: Some(&native_cc), cxx: compilers.cxx };
        let marker = no_dlls(c_dir, ws);
        eprintln!(
            "note: `{native_cc}` builds the whole program, as the TCC shipped with dz cannot \
             build it with its libraries as DLLs: {}",
            why.trim_end()
        );
        let _ = std::fs::create_dir_all(marker.parent().unwrap_or(c_dir));
        // What is in the program's own code is looked at each time, and may change with it.
        if remember {
            let _ = std::fs::write(&marker, format!("{why}\n"));
        }
        let again =
            build(analysis, c_dir, mode, optimize, compilers, line_directives, None, timings);
        if again.is_err() {
            // It fails without them too, so they were not why: try them again next time.
            let _ = std::fs::remove_file(&marker);
        }
        again
    };
    let tcc =
        Path::new(&cc).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
    if tcc && library.is_some() {
        eprintln!(
            "error: `{cc}` cannot build a library: TCC's objects are not ones another compiler's \
             linker takes on every system\n  = help: name GCC, clang or MSVC with `--cc`, \
             `DZ_CC` or `[build] cc` (spec §15.5)"
        );
        return Err(ExitCode::FAILURE);
    }
    // MSVC's `cl.exe` speaks its own command line (`toolchain.rs`), and needs the environment
    // a Developer Prompt sets, which `toolchain::command` gives it (T-0345).
    let msvc = crate::toolchain::is_msvc(&cc);
    let mut flags: Vec<String> = Vec::new();
    if msvc {
        // `/experimental:c11atomics`: `<stdatomic.h>`, which the runtime's threads use.
        // `/utf-8`: the C and its string literals are UTF-8, where `cl.exe` would read them in
        // the system's code page. No strict-aliasing flag: MSVC does no type-based alias
        // analysis.
        //
        // `/W4`, warning-clean (invariant 7), with the warnings about a correct program off.
        // C4100, "unreferenced parameter", and C4189, "local variable is initialized but not
        // referenced": what `DZ_UNUSED` says to GCC and clang, which MSVC's C has no way to
        // say; one Dazzle leaves unread has had its DZ0406, and one only the lowering leaves
        // unread is no mistake. C4702, "unreachable code": the trap after a body whose every
        // path returns, and a check the optimiser saw fail. C4701 and C4703, "potentially
        // uninitialized local variable": a guess, which takes a struct assigned in every
        // `case` of a `switch` for one that may not be, where Dazzle's own check has proved
        // every local assigned before it is read (spec §6). C4714, "function marked as
        // `__forceinline` not inlined": `#[inline]` asks for every call to be inlined
        // (T-0353), and a body that reaches itself is never marked, but `cl.exe` may still
        // decline one for reasons of its own, its depth limit among them, as GCC's budget
        // declines a plain `inline`. The program is the same either way. C4723, "potential
        // divide by 0": a float divided by zero is infinity or NaN, as IEEE 754 says and
        // Dazzle defines it, and an integer divisor is checked before C divides by it.
        // C4756, "overflow in constant arithmetic", for the same reason: an optimised build
        // carries a constant such as `INT64_MIN / -1` or `1e20 as i32` into `dz_div_*` or
        // `dz_f2i_*` and folds the C operation in the branch their guard rules out. Under
        // `/GL` it is reported at the link, on a line of whatever was inlined beside it.
        // C4459, "declaration of `level` hides global declaration", of a C header's variable and a
        // local: each function that uses the header's has its local called another name (T-0819,
        // T-1651), and in the others hiding it is what is meant.
        // C4717, "recursive on all control paths": a recursion with no way out overflows the
        // stack, which is a defined panic (spec §1.1, T-0578), as GCC's and clang's
        // `-Winfinite-recursion` below.
        // `/fp:precise`, its default, is `-ffp-contract=off` below, said so that it stays.
        for f in ["/nologo", "/std:c11", "/experimental:c11atomics", "/utf-8", "/fp:precise", "/W4"]
        {
            flags.push(f.into());
        }
        flags.extend(MSVC_QUIET.iter().map(|w| w.to_string()));
    } else if !tcc {
        flags.push("-std=c11".into());
        // `-fwrapv` is not needed: signed arithmetic goes through the unsigned type.
        flags.push("-fno-strict-aliasing".into());
        // C lets an optimiser assume a loop with no effect ends (C11 6.8.5p6), and Clang
        // does in C11; Dazzle runs the loop as written (D-0094, T-0255).
        flags.push("-fno-finite-loops".into());
        // `a * b + c` rounds twice, as it is written, on every processor: clang joins the two
        // into one step that rounds once wherever the target has one, which ARM always does,
        // and a run saved as a seed was another run there (spec §5.1, T-1080). `DZ_CFLAGS` is
        // read after, so a program that wants the speed can ask for it.
        flags.push("-ffp-contract=off".into());
        // Clang stops at 256 brackets in one another, which an expression can be written past
        // (T-0820). Not many more: it reads them by recursion, and a few thousand overflow its
        // stack. GCC has no limit and refuses the flag.
        if web || !crate::build::is_gcc(&cc) {
            flags.push("-fbracket-depth=1024".into());
        }
        // A frame larger than the guard page is touched a page at a time, so it faults at the
        // stack's end and is reported as an overflow (T-0393), rather than stepping over the
        // guard into whatever is mapped below. GCC and clang have it for Linux and FreeBSD;
        // Apple's clang ignores it with a warning, and `cl.exe` probes by default.
        // WebAssembly's stack is in the module's own memory, with no guard page to probe.
        if cfg!(any(target_os = "linux", target_os = "freebsd")) && !web {
            flags.push("-fstack-clash-protection".into());
        }
        // The generated C compiles warning-clean, as the C++ does under the same flags
        // (invariant 7): a warning in it is the compiler's mistake, shown so it is seen.
        flags.push("-Wall".into());
        flags.push("-Wextra".into());
        // A function that calls itself on every path overflows the stack, which is defined:
        // a panic that says so (spec §1.1, T-0578). The warning is about a correct program,
        // and would point at the user's line as if the C compiler had found a mistake in it.
        // GCC before 12 has no such warning and ignores the flag that turns it off.
        flags.push("-Wno-infinite-recursion".into());
        // `n >= 0` of an unsigned `n` is always true, which GCC's `-Wextra` says of the user's
        // line (T-0972).
        flags.push("-Wno-type-limits".into());
        // `{ 0 }` is C's zero of any type, and GCC knows it alone but not inside another
        // initialiser, where it asks for the braces of a first member that is an array.
        flags.push("-Wno-missing-braces".into());
        // `k = k` does nothing, in a program or where a macro made it.
        flags.push("-Wno-self-assign".into());
        // `a.cmp(a)` compares a value with itself, the same (T-0991).
        flags.push("-Wno-tautological-compare".into());
        // GCC notes that a C type aligned past 16 bytes, passed by value, is passed another way
        // than GCC 4.6 passed it: nothing to do about in a program (T-0864).
        if crate::build::is_gcc(&cc) {
            flags.push("-Wno-psabi".into());
        }
    } else if has_const_member(ws) {
        // TCC takes a C struct with a `const` member returned, passed or made from another for a
        // write of the member, "assignment of read-only location", which C allows (T-1190). It
        // has no flag for that warning alone.
        flags.push("-w".into());
    }
    let opt = optimisation_flags(&cc, optimize);
    flags.extend(opt.iter().cloned());
    let placed = library.or(hot.then_some(dz_project::OutputKind::StaticLib));
    let pic = placed.map(|kind| crate::library::object_flags(kind, &cc)).unwrap_or_default();
    flags.extend(pic.iter().cloned());
    if hot {
        flags.push(crate::toolchain::define(&cc, "DZ_SWAP"));
    }
    // A web program that can start a thread is built with Emscripten's threads, every object
    // of it, and its page needs isolating across origins; one that cannot runs on any host
    // (the user's call, T-0503).
    let threads = web && starts_threads(c_dir);
    if threads {
        flags.push("-pthread".into());
    }
    // An optimised build is optimised across files too, as the C++ build is (T-0154): each
    // module is a file, and without it a call into `std` is never inlined. The same kind as
    // the C++ build's (`toolchain::lto`): ThinLTO through clang, GCC's own in parallel.
    // Only Dazzle's code: the libraries below stay as their recipes build them. TCC has none.
    // Nor, yet, a web build: `emcc` has `-flto`, but links through `wasm-ld`, which takes
    // ThinLTO's cache and the fast-linker choice in its own spelling; until a web build is
    // measured with and without it, the link optimises nothing across files (T-0501).
    // Nor a static library: its objects are linked by whatever builds the program, which may
    // read no other compiler's half-compiled code.
    // Nor one whose code is swapped: its link is asked for at every change.
    let archive = library == Some(dz_project::OutputKind::StaticLib);
    let mut lto = (!tcc && !web && !archive && !hot && optimize != Optimize::Debug)
        .then(|| crate::toolchain::lto(&cc, optimize, !msvc && crate::build::is_gcc(&cc)));
    // Not every toolchain links with it: clang whose system linker has no LLVM plugin, for
    // one. A link that fails with it is tried once without it, and says so; where that works
    // it is remembered for a day, for this compiler and these flags, so later builds do not
    // compile everything twice for a link known to fail (T-0183). Not for longer: a link that
    // ran out of memory, or was killed, left every later build of the project without it, a
    // quarter slower (T-1502). Only where it works without: a missing definition
    // fails the link without it too, and that says nothing about the toolchain. Keyed by the
    // project's folder too, which the link names in its cache's path: a link that failed for
    // one project's path turned LTO off for every project built with that compiler (T-0498).
    let project = c_dir.canonicalize().unwrap_or_else(|_| c_dir.to_path_buf());
    let project = project.display().to_string();
    // The compiler's file, in the key of all it makes: one upgraded in place is another
    // compiler, whose link may refuse the old one's objects, and may work with LTO where the
    // old one's did not (T-0852).
    let tool = crate::fresh::tool_line(&cc).unwrap_or_default();
    let no_lto = lto.as_ref().map(|lto| {
        let mut key = Vec::new();
        for part in [cc.as_str(), tool.as_str(), lto.as_str(), project.as_str()]
            .into_iter()
            .chain(flags.iter().map(String::as_str))
        {
            key.extend_from_slice(part.as_bytes());
            key.push(0);
        }
        user_obj_dir(c_dir).join(format!("no-lto-{:016x}", fnv1a(&key)))
    });
    // The marker, where this build is without it for one: an input of the build, so that the
    // program is built again once it is deleted, as the note says to.
    let mut left_out = None;
    if let (Some(no_lto), Some(kind)) = (&no_lto, &lto) {
        if in_force(no_lto) {
            eprintln!(
                "note: building without link-time optimisation: {cc} could not link with \
                 `{kind}` before; delete {} to try again",
                no_lto.display()
            );
            left_out = Some(no_lto.clone());
            lto = None;
        }
    }
    if let Some(lto) = &lto {
        flags.push(lto.clone());
    }
    // The include directories and defines of everything the root reaches, as the C++
    // build's (spec §15.1): every file, `std`'s too, includes the headers the program imports.
    let cpp = ws.cpp_flags(ws.root);
    // So `std`'s objects are shared (T-0350) only by a program that imports no header of its
    // own: the key cannot hold what an imported header says, and an edited header followed by
    // a clean build must compile `std` again. Such a program's `std.c` names its headers, so
    // it was never another program's anyway.
    let share = cpp.include_dirs.is_empty() && cpp.defines.is_empty();
    flags.extend(cpp.include_dirs.iter().map(|dir| crate::toolchain::include_dir(&cc, dir)));
    flags.extend(cpp.defines.iter().map(|define| crate::toolchain::define(&cc, define)));
    if let Ok(extra) = std::env::var("DZ_CFLAGS") {
        flags.extend(extra.split_whitespace().map(str::to_owned));
    }

    // The project's own C and C++ libraries, by their recipes, compiled by the C compiler's
    // driver into `build/c/obj/` (spec §15.1); a program with C++ among them links through
    // the C++ driver (T-0351).
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    let cxx = match may_use_cxx(ws) {
        true => cxx_of(&native_cc, ws, compilers.cxx),
        false => native_cc.clone(),
    };
    let with = |compiler| {
        let mut opt = library_flags(&optimisation_flags(compiler, optimize), web);
        opt.extend(placed.iter().flat_map(|k| crate::library::object_flags(*k, compiler)));
        if threads {
            opt.push("-pthread".into());
        }
        crate::native::Tool { compiler, opt }
    };
    let (c_tool, cpp_tool) = (with(&native_cc), with(&cxx));
    let built = crate::native::build_libraries(ws, &c_tool, &cpp_tool, c_dir, &standard);
    let mut lib_objects = match built {
        Ok(objects) => objects,
        Err(diags) => {
            dz_diag::emit_to_stderr(&analysis.map, &diags);
            return Err(crate::failure(&diags));
        }
    };
    // The wrappers over the C++ headers it imports, which the C calls into (T-0352).
    let texts: Vec<String> = out
        .sources
        .iter()
        .map(|s| std::fs::read_to_string(c_dir.join(s)).unwrap_or_default())
        .collect();
    // MinGW's GCC, as clang and `cl.exe` do not, passes a value on the caller's stack aligned to
    // 16 and no further. It is here by name, or because there is no other (T-0983).
    if !tcc && cfg!(windows) && !web && crate::build::is_gcc(&cc) {
        if let Some((name, align)) = crate::dlls::over_aligned(ws, &texts) {
            eprintln!(
                "note: `{name}` is aligned to {align} bytes, and MinGW's GCC aligns one passed by \
                 value to 16"
            );
        }
    }
    if let Some((name, align)) = tcc.then(|| crate::dlls::over_aligned(ws, &texts)).flatten() {
        let why = format!(
            "`{name}` is aligned to {align} bytes, and TCC aligns what is on the stack to 16"
        );
        if native.is_some() {
            return without_dlls(&why, false, timings);
        }
        // The bundled TCC, which nobody asked for by name, gives way to a compiler that puts the
        // type where it says (T-0967). With no other installed there is none to give way to, and
        // only what counts on the address, SSE's aligned moves among it, sees the difference.
        let named = named_c_compiler(compilers.cc, ws).is_some();
        let other = system_c_compiler(ws);
        let runs = crate::toolchain::is_msvc(&other) || crate::build::version_of(&other).is_some();
        if !named && runs {
            eprintln!("note: {why}, so `{other}` builds the program");
            let compilers = Compilers { cc: Some(&other), cxx: compilers.cxx };
            return build(
                analysis,
                c_dir,
                mode,
                optimize,
                compilers,
                line_directives,
                None,
                timings,
            );
        }
        eprintln!("note: {why}");
    }
    let wrappers = crate::wrap::build(ws, res, &cxx, c_dir, &cpp_tool.opt, &standard, &texts);
    let wrappers = match wrappers {
        Ok(wrappers) => wrappers,
        Err(e) => {
            eprintln!("error: {e}");
            return Err(ExitCode::FAILURE);
        }
    };
    let wrapped = wrappers.is_some();
    let wrappers = wrappers.unwrap_or_default();
    let mut dll_header = String::new();
    let mut dlls = None;
    if native.is_some() || (hot && cfg!(windows)) {
        let read = crate::dlls::Libraries::read(&lib_objects, &wrappers, &ws.link_inputs());
        let read = read.and_then(|libraries| {
            let (extra, text) = libraries
                .write_header(c_dir, &foreign_variables(ws), native.is_some())
                .map_err(|e| format!("cannot write the header of their variables: {e}"))?;
            flags.extend(extra);
            dll_header = text;
            Ok(libraries)
        });
        match read {
            Ok(libraries) => dlls = Some(libraries),
            Err(why) if native.is_none() => {
                eprintln!("error: the libraries cannot be kept apart from the program: {why}");
                return Err(ExitCode::FAILURE);
            }
            Err(why) => return without_dlls(&why, true, timings),
        }
    }
    lib_objects.extend(wrappers.into_iter().map(|(_, object)| object));
    let started = timings.lap("C libraries", started);

    // Each `.c` file compiled at once, each into its object, unless the object is current:
    // its text, `dz`'s own headers' and the command are what its key names, and the headers
    // the program imports, with what they include, are what its stamp lists (T-0824).
    let header_files: Vec<&(String, String)> =
        out.files.iter().filter(|(n, _)| n.ends_with(".h")).collect();
    let mut headers: String = header_files.iter().map(|(_, t)| t.as_str()).collect();
    headers.push_str(&dll_header);
    let ext = crate::toolchain::object_ext(&cc);
    let compile = |src_path: &Path, obj: &Path, depfile: Option<&Path>, flags: &[String]| {
        let mut c = crate::toolchain::command(&cc);
        c.args(flags);
        c.args(crate::toolchain::compile_one(&cc, src_path, obj, depfile));
        c
    };
    let lookups = crate::native::Lookups::default();
    let mut jobs = Vec::new();
    let mut objects = Vec::new();
    for src in &out.sources {
        let src_path = c_dir.join(src);
        let stem = src.trim_end_matches(".c");
        let text = std::fs::read_to_string(&src_path).unwrap_or_default();
        if share && SHARED_SOURCES.contains(&src.as_str()) {
            // Compiled once per user, whatever the project (T-0350): the object is in a folder
            // named for everything that made it, and is there or is not.
            let mut key = Vec::new();
            for part in [src, &text, &headers, &cc, &tool].into_iter().chain(&flags) {
                key.extend_from_slice(part.as_bytes());
                key.push(0);
            }
            let dir = crate::shared::c_object_dir(c_dir, &format!("{:016x}", fnv1a(&key)));
            let obj = dir.join(format!("{stem}.{ext}"));
            objects.push(obj.clone());
            if obj.is_file() {
                continue;
            }
            // From a copy beside the object, which its debug information then names.
            let copied = std::iter::once((src.as_str(), text.as_str()))
                .chain(header_files.iter().map(|(n, t)| (n.as_str(), t.as_str())))
                .all(|(name, text)| crate::shared::write(&dir.join(name), text.as_bytes()).is_ok());
            if !copied {
                eprintln!("error: cannot write the shared copy of {src} in {}", dir.display());
                return Err(ExitCode::FAILURE);
            }
            // Written beside its name and renamed onto it, as another build may be compiling
            // the same object at the same time.
            let temp = crate::shared::temp_of(&obj);
            jobs.push((
                src.clone(),
                compile(&dir.join(src), &temp, None, &flags),
                Done::Shared { temp, obj },
            ));
            continue;
        }
        let obj = obj_dir.join(format!("{stem}.{ext}"));
        let key_path = obj.with_extension("key");
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&text, &headers, &cc, &tool, &flags).hash(&mut h);
        let key = format!("{:016x}", h.finish());
        objects.push(obj.clone());
        let current = std::fs::read_to_string(&key_path).is_ok_and(|k| k == key)
            && crate::native::up_to_date_in(&obj, &lookups);
        if current {
            continue;
        }
        // Its key goes before the object does, so that a compile that fails or is stopped
        // leaves nothing that a header put back would make current again.
        let _ = std::fs::remove_file(&key_path);
        let compiling = compile(&src_path, &obj, Some(&obj.with_extension("d")), &flags);
        jobs.push((
            src.clone(),
            compiling,
            Done::Key { source: src_path, obj, path: key_path, key },
        ));
    }
    let began = std::time::SystemTime::now();
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|(src, mut c, done)| {
            std::thread::spawn(move || {
                let out = c.output();
                (src, out, done)
            })
        })
        .collect();
    let mut failed = false;
    // Said once, and not of every file.
    let mut cannot_run = false;
    // What TCC refused of a program whose libraries are DLLs, which another compiler may take.
    let mut refused = String::new();
    for h in handles {
        let (src, out, done) = h.join().expect("a compile thread");
        match out {
            // What the compiler said, wherever it said it: `cl.exe` writes to standard output.
            Ok(o) if o.status.success() => {
                match done {
                    Done::Key { source, obj, path, key } => {
                        crate::native::write_stamp(&source, &obj, began);
                        let _ = std::fs::write(&path, key);
                    }
                    // Kept if another build put it there first (`shared::place`).
                    Done::Shared { temp, obj } => {
                        if let Err(e) = crate::shared::place(&temp, &obj) {
                            eprintln!("error: cannot write {}: {e}", obj.display());
                            failed = true;
                        }
                    }
                }
                let warnings = crate::toolchain::complaints(&cc, &o);
                if !warnings.trim().is_empty() {
                    eprintln!("{}", warnings.trim_end());
                }
            }
            Ok(o) if native.is_some() => {
                refused.push_str(&crate::toolchain::complaints(&cc, &o));
                done.discard();
            }
            Ok(o) => {
                eprintln!(
                    "error: {cc} failed on {src}:\n{}",
                    crate::toolchain::complaints(&cc, &o)
                );
                done.discard();
                failed = true;
            }
            Err(e) => {
                if !std::mem::replace(&mut cannot_run, true) {
                    eprintln!(
                        "error: cannot run `{cc}`: {e}\n  = help: it is the C compiler that \
                         `--cc`, `DZ_CC` or `[build] cc` names: install it or put it on the \
                         `PATH`, or name none and dz chooses one"
                    );
                }
                done.discard();
                failed = true;
            }
        }
    }
    let mut started = timings.lap("C compiler", started);
    if failed {
        return Err(ExitCode::FAILURE);
    }
    if !refused.is_empty() {
        // Every file includes the same headers, so every file says the same again.
        let error = |l: &&str| !l.starts_with("In file included");
        let first = refused.lines().find(error).unwrap_or("nothing more");
        return without_dlls(&format!("it says\n{first}"), true, timings);
    }
    if hot {
        let made = crate::hot::link(&crate::hot::Link {
            ws,
            cc: &cc,
            native_cc: &native_cc,
            native_cxx: if wrapped || has_cpp_sources(ws) { &cxx } else { &native_cc },
            flags: &flags,
            objects: &objects,
            lib_objects: &lib_objects,
            libraries: dlls.as_ref(),
            c_dir,
            bin_dir: &bin_dir,
        })?;
        timings.lap("link", started);
        return Ok(Built {
            exe: made.code,
            cc,
            libs: lib_objects,
            store: out.store,
            layout: out.layout,
            facts: out.facts,
            reflects: out.reflects,
            placements,
        });
    }
    let mut linked = None;
    if let Some(libraries) = &dlls {
        match libraries.link(c_dir, &objects, &cxx) {
            Ok(made) => linked = Some(made),
            Err(why) => return without_dlls(&why, true, timings),
        }
        started = timings.lap("library DLLs", started);
    }
    if cfg!(windows) && !web {
        let used = linked.as_ref().map_or(&[][..], |l| &l.dlls);
        crate::dlls::take_away(c_dir, &bin_dir, used);
        // And those of a build through Cranelift, which puts its program there too.
        crate::dlls::take_away(&c_dir.with_file_name("clif"), &bin_dir, used);
    }

    let name = ws.module(ws.root).name.replace("::", "_");
    let exe: PathBuf = bin_dir.join(match () {
        // The program's `.js` and `.wasm`; the page is `index.html` beside them (`web_page`).
        _ if web => format!("{name}.js"),
        _ if library.is_some() => crate::library::file_name(
            &name,
            library.unwrap_or(dz_project::OutputKind::StaticLib),
            &cc,
        ),
        _ if cfg!(windows) => format!("{name}.exe"),
        _ => name.clone(),
    });
    // Not a page's, which nothing runs from there, nor an archive's, which is written whole.
    let _aside = (!web && !archive).then(|| crate::shared::Aside::of(&exe));
    // What the libraries the root reaches link against, a CMake build's included, as the
    // C++ build's link (spec §15.1).
    let inputs = ws.link_inputs();
    if let Some(header) = &out.header {
        crate::library::write_header(&bin_dir, header)?;
    }
    if archive {
        let all: Vec<PathBuf> = objects.iter().chain(&lib_objects).cloned().collect();
        crate::library::archive(&cc, &all, &exe, &c_dir.join("link.rsp"))?;
        let also = crate::library::also_links(ws, wrapped || has_cpp_sources(ws));
        if !also.is_empty() {
            eprintln!("note: a program that links {name} links {} too", also.join(", "));
        }
        timings.lap("link", started);
        return Ok(Built {
            exe,
            cc,
            libs: lib_objects,
            store: out.store,
            layout: out.layout,
            facts: out.facts,
            reflects: out.reflects,
            placements,
        });
    }
    // A Windows program of no console (`console = false`, spec §3.1, T-0538): the GUI
    // subsystem, entered through the `WinMain` its C has, in each linker's spelling.
    let gui = cfg!(windows) && !web && library.is_none() && !ws.module(ws.root).build.console;
    if msvc {
        let mut link =
            msvc_link(&cc, &opt, lto.is_some(), optimize, &objects, &lib_objects, &exe, &inputs);
        if gui {
            link.arg("/SUBSYSTEM:WINDOWS");
        }
        if library.is_some() {
            link.args(crate::library::shared_msvc_flags(&exe, &cc));
        }
        let exe = link_with(link, &cc, exe, c_dir, ws, timings, started)?;
        return Ok(Built {
            exe,
            cc,
            libs: lib_objects,
            store: out.store,
            layout: out.layout,
            facts: out.facts,
            reflects: out.reflects,
            placements,
        });
    }
    // A library with C++ sources, or the wrappers over a C++ header, need the C++ runtime,
    // which only the C++ driver adds: the same compiler's, so its objects and flags still
    // agree.
    let driver = match dlls.is_none() && (wrapped || has_cpp_sources(ws)) {
        true => cxx,
        false => cc.clone(),
    };
    let mut link = crate::toolchain::command(&driver);
    link.args(&objects);
    match &linked {
        // The DLLs hold the libraries and what those link (T-0779).
        Some(linked) => link.arg(&linked.glue).args(&linked.defs),
        None => link.args(&lib_objects),
    };
    link.arg("-o").arg(&exe);
    if library.is_some() {
        link.args(crate::library::shared_flags(&exe, &cc));
    }
    match &linked {
        // Dazzle's code may call the system too, through what TCC has the exports of.
        Some(linked) => {
            let has = |l: &&String| {
                let def = Path::new(&cc).with_file_name("lib").join(format!("{l}.def"));
                def.is_file()
            };
            link.args(linked.system.iter().filter(has).map(|l| format!("-l{l}")));
        }
        None => {
            link.args(crate::toolchain::libraries(&cc, &inputs.dirs, &inputs.libs));
            for f in &inputs.frameworks {
                link.args(["-framework", f.as_str()]);
            }
            link.args(&inputs.flags);
        }
    }
    let tcc =
        Path::new(&cc).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
    if tcc && cfg!(windows) && !web {
        // MinGW's GCC links these by itself, so a library written for it takes them as
        // given, as one written for MSVC names them in `#pragma comment(lib, …)` under
        // `_MSC_VER` (RGFW). TCC imports only what is called, so a program that calls none of
        // them loads none (T-0720).
        link.args(["-luser32", "-lshell32", "-ladvapi32"]);
    }
    if gui {
        if tcc {
            link.arg("-Wl,-subsystem=windows");
        } else if crate::build::is_gcc(&cc) {
            link.arg("-mwindows");
        } else {
            // clang targeting Windows links with `lld-link` or `link.exe`, as `cl.exe` does.
            link.args(crate::build::xlinker(&["/subsystem:windows".to_owned()]));
        }
    }
    // Windows' C library has its maths in it, and no `m.lib` to name.
    // The runtime splits Windows' command line itself, so nothing needs shell32 (T-0537).
    if cfg!(not(windows)) || web {
        link.arg("-lm");
    }
    if web {
        let root = ws.module(ws.root);
        link.args(web_link_flags(optimize, root.build.asyncify));
        if threads {
            link.args(web_thread_flags());
            let check = c_dir.join("web_threads.js");
            if std::fs::read_to_string(&check).ok().as_deref() != Some(WEB_THREADS) {
                let _ = std::fs::write(&check, WEB_THREADS);
            }
            link.arg("--pre-js").arg(&check);
            eprintln!(
                "note: this page starts threads, so it must be served isolated across origins \
                 (`Cross-Origin-Opener-Policy: same-origin`, `Cross-Origin-Embedder-Policy: \
                 require-corp`), as `dz run --target web` serves it; on itch.io, tick \
                 \"SharedArrayBuffer support\""
            );
        }
        // The files the page carries, at the paths the program names (T-0505): `data` is
        // `/data` in the page, whose working folder is `/`.
        for p in &root.build.files {
            let from = root.root_dir.join(p);
            link.arg("--preload-file")
                .arg(format!("{}@/{p}", from.to_string_lossy().replace('\\', "/")));
        }
        // What the program writes, kept in IndexedDB (`web_saves.js`).
        let saves = c_dir.join("web_saves.js");
        if std::fs::read_to_string(&saves).ok().as_deref() != Some(WEB_SAVES) {
            let _ = std::fs::write(&saves, WEB_SAVES);
        }
        link.arg("--js-library").arg(&saves);
        // The C++ runtime's catching, which the wrappers' `try` needs (`library_flags`).
        if driver != cc {
            link.arg("-fexceptions");
        }
    }
    // `DZ_CFLAGS` reach the link too, as `DZ_CXXFLAGS` do the C++ build's: a sanitizer, or
    // what link-time optimisation needs again where it compiles. `DZ_LDFLAGS` reach only the
    // link, for what a compile would warn was unused: clang's ThinLTO generates code at the
    // link, so its loop alignment is a plugin option there (`-Wl,-plugin-opt,-align-loops=64`),
    // which the benchmarks give every half (T-0346).
    let extra: Vec<String> = ["DZ_CFLAGS", "DZ_LDFLAGS"]
        .iter()
        .filter_map(|var| std::env::var(var).ok())
        .flat_map(|v| v.split_whitespace().map(str::to_owned).collect::<Vec<_>>())
        .collect();
    if let Some(lto) = &lto {
        // The link is where LTO optimises, so it takes the level and the kind again; ThinLTO
        // keeps each module's optimised code, so a link after an edit redoes only what changed.
        link.args(&opt).arg(lto);
        if lto == crate::toolchain::THIN_LTO {
            // A cache of its own for each set of extra flags: the cache's key covers the
            // optimisation level and the target, not an LLVM option given through the plugin,
            // so code generated without `-align-loops` would be reused with it.
            let mut cache = c_dir.join("obj").join("thinlto");
            if !extra.is_empty() {
                let mut h = std::collections::hash_map::DefaultHasher::new();
                extra.hash(&mut h);
                cache = cache.join(format!("{:016x}", h.finish()));
            }
            link.args(crate::build::thin_lto_link(&flags, &cache));
        }
        // clang targeting Windows links through `link.exe` unless told otherwise, which cannot
        // read LLVM's objects: "LTO requires -fuse-ld=lld". LLVM for Windows ships `lld-link`,
        // so a release build keeps its link-time optimisation, where the C++ build tries the
        // link and builds again without it (T-0183). Not for GCC, whose own linker does LTO,
        // nor where `DZ_CFLAGS` or `DZ_LDFLAGS` chose a linker.
        let chosen = extra.iter().any(|a| a.starts_with("-fuse-ld") || a.starts_with("--ld-path="));
        if cfg!(windows) && !chosen && !crate::build::is_gcc(&cc) {
            link.arg("-fuse-ld=lld");
            // `lld-link`'s own spelling of the ThinLTO cache, which `thin_lto_link` leaves out
            // on Windows: without it every link generated code for every module again, and a
            // one-line edit's release build of a 100-module project linked for 4.7 s.
            if lto == crate::toolchain::THIN_LTO {
                let cache = c_dir.join("obj").join("thinlto");
                // As one argument: `-Wl,` would cut a path with a comma in it (T-0498).
                link.args(crate::build::xlinker(&[format!("/lldltocache:{}", cache.display())]));
            }
        }
    }
    // TCC's linker drops the objects' DWARF unless it is asked for it again.
    if matches!(optimize, Optimize::Debug) {
        // A web page keeps its functions' names, for a panic's stack, and not the DWARF:
        // Asyncify rewrites every function, and the DWARF with it, which was two thirds of
        // an edit's web rebuild (2.9 s of a 3D game's link, 1.0 s without; T-0710). Lines
        // are debugged in the desktop build, which a browser's debugger cannot match.
        link.arg(if tcc {
            "-gdwarf"
        } else if web {
            "-g2"
        } else {
            "-g"
        });
        // `mold` or `lld` where the driver links with one, as the C++ build's (T-0196): GNU
        // `ld` was most of an edit's link. Not through TCC, which links by itself, nor
        // `emcc`, which always links with `wasm-ld`.
        if !tcc && !web {
            let gcc = crate::build::is_gcc(&driver);
            let chosen: Vec<String> = flags.iter().chain(&extra).cloned().collect();
            link.args(crate::build::fast_linker(&driver, gcc, &chosen, &user_obj_dir(c_dir)));
        }
    }
    link.args(&extra);
    if let (Some(_), Some(no_lto)) = (&lto, &no_lto) {
        let failed = |o: &std::process::Output| {
            let stderr = String::from_utf8_lossy(&o.stderr);
            crate::build::linker_failure(&stderr)
                && crate::build::missing_library(&stderr).is_none()
                && !crate::build::program_held(o)
        };
        // Tried again as it is first: what stopped it may be over (T-1502).
        let made = match crate::build::run_linker(&mut link) {
            Ok(o) if !o.status.success() && failed(&o) => crate::build::run_linker(&mut link),
            made => made,
        };
        let o = match made {
            Ok(o) => o,
            Err(e) => {
                eprintln!("error: cannot run `{driver}`: {e}");
                return Err(ExitCode::FAILURE);
            }
        };
        if !o.status.success() {
            let stderr = String::from_utf8_lossy(&o.stderr);
            if !failed(&o) {
                link_failed(&driver, &o, ws);
                return Err(ExitCode::FAILURE);
            }
            let why = stderr.lines().find(|l| !l.trim().is_empty()).unwrap_or("").trim();
            // The build again says it is without it, and where that is remembered.
            let _ = std::fs::create_dir_all(no_lto.parent().unwrap_or(c_dir));
            let _ = std::fs::write(no_lto, format!("{why}\n"));
            let again =
                build(analysis, c_dir, mode, optimize, compilers, line_directives, None, timings);
            if again.is_err() {
                // Without it fails too, so it was not the toolchain: try it again next time.
                let _ = std::fs::remove_file(no_lto);
            }
            return again;
        }
        timings.lap("link", started);
        return Ok(Built {
            exe,
            cc,
            libs: lib_objects,
            store: out.store,
            layout: out.layout,
            facts: out.facts,
            reflects: out.reflects,
            placements,
        });
    }
    if let Some(linked) = linked {
        let made = match crate::toolchain::fit_line(link, &cc, &c_dir.join("link.rsp")) {
            Ok(mut link) => link.output(),
            Err(e) => Err(e),
        };
        match made {
            Ok(o) if o.status.success() => {}
            Ok(o) => {
                let said = crate::toolchain::complaints(&cc, &o);
                return without_dlls(&format!("it says\n{}", said.trim()), true, timings);
            }
            Err(e) => {
                eprintln!("error: cannot run `{cc}`: {e}");
                return Err(ExitCode::FAILURE);
            }
        }
        // Beside the program, where Windows looks first. In the stamp too, so a build finds
        // one that was deleted.
        for dll in &linked.dlls {
            let to = bin_dir.join(dll.file_name().unwrap_or_default());
            if let Err(e) = crate::dlls::place(dll, &to) {
                eprintln!(
                    "error: cannot write {}: {e}\n  = help: a program still running keeps its \
                     libraries open: close it and build again",
                    to.display()
                );
                return Err(ExitCode::FAILURE);
            }
            lib_objects.push(to);
        }
        timings.lap("link", started);
        lib_objects.extend(left_out);
        return Ok(Built {
            exe,
            cc,
            libs: lib_objects,
            store: out.store,
            layout: out.layout,
            facts: out.facts,
            reflects: out.reflects,
            placements,
        });
    }
    let mut exe = link_with(link, &driver, exe, c_dir, ws, timings, started)?;
    if web {
        // What the page is made of, which the link wrote beside it: in the stamp too, since the
        // page's own text is the same for a debug build and a release (T-0849).
        for part in ["js", "wasm", "data"] {
            let part = exe.with_extension(part);
            if part.is_file() {
                lib_objects.push(part);
            }
        }
        exe = web_page(&exe, &name)?;
    }
    lib_objects.extend(left_out);
    Ok(Built {
        exe,
        cc,
        libs: lib_objects,
        store: out.store,
        layout: out.layout,
        facts: out.facts,
        reflects: out.reflects,
        placements,
    })
}

/// Writes the C of an analysed program into `c_dir`, compiling nothing: what `dz c` does, and
/// the first half of [`build`]. Gives back what was written, and when writing it ended.
/// Where a profiled program writes its report: `build/profile/<name>.json` in its project
/// (T-0510), where `DZ_PROFILE_OUT` does not say otherwise when it runs.
pub fn profile_path(ws: &dz_project::Workspace) -> PathBuf {
    let root = ws.module(ws.root);
    let dir = crate::fresh::absolute(&root.root_dir);
    dir.join("build").join("profile").join(format!("{}.json", root.name.replace("::", "_")))
}

/// What a debugger is to open for each file a `#line` names, where that is another name. `std` is
/// compiled into `dz` and has no files, so its are copies in the cache, which one opens on stepping
/// into `List::push` (spec §16.3); a project named by a relative path has its sources named
/// absolutely, so the C is the same however `dz` was run and a debugger started elsewhere finds
/// them. Only the directives change: a panic still says `<std>/collections/list.dz`.
pub fn names_on_disk(
    analysis: &crate::build::Analysis,
    c_dir: &Path,
) -> std::collections::HashMap<String, String> {
    let mut names = crate::shared::c_std_sources(c_dir);
    if let Ok(cwd) = std::env::current_dir() {
        for file in analysis.map.iter() {
            let name = file.name().replace('\\', "/");
            if !name.starts_with('<') && Path::new(&name).is_relative() {
                let absolute = cwd.join(file.path()).display().to_string().replace('\\', "/");
                names.insert(name, absolute);
            }
        }
    }
    names
}

pub fn write(
    analysis: &crate::build::Analysis,
    c_dir: &Path,
    mode: dz_c::Mode,
    optimize: Optimize,
    line_directives: bool,
    reusing: Option<Reusing<'_>>,
    timings: &mut dz_driver::Timings,
) -> Result<(dz_c::Emitted, Instant, Option<dz_flow::placement::Placements>), ExitCode> {
    let Some(ws) = &analysis.ws else {
        eprintln!("error: analysis did not finish");
        return Err(ExitCode::FAILURE);
    };

    // `--profile`: where the program writes its report (T-0510), a folder made now, so the
    // program finds it there when it ends.
    let profile = match analysis.profile {
        true => {
            let path = profile_path(ws);
            if let Some(dir) = path.parent() {
                if let Err(e) = std::fs::create_dir_all(dir) {
                    eprintln!("error: cannot create {}: {e}", dir.display());
                    return Err(ExitCode::FAILURE);
                }
            }
            Some(path.display().to_string())
        }
        false => None,
    };
    let started = Instant::now();
    let lowerer = Lowerer::new(analysis, mode, optimize, line_directives, profile)?;
    let renames = match line_directives {
        true => names_on_disk(analysis, c_dir),
        false => HashMap::new(),
    };
    let renamed = {
        let mut pairs: Vec<(&String, &String)> = renames.iter().collect();
        pairs.sort();
        let mut h = std::hash::DefaultHasher::new();
        pairs.hash(&mut h);
        line_directives.hash(&mut h);
        h.finish()
    };
    let rename = |text: &str| match line_directives {
        true => crate::build::with_embedded_lines(text, &renames),
        false => text.to_owned(),
    };
    let read = |name: &str| std::fs::read_to_string(c_dir.join(name)).ok();
    // The files a splice changed, by index, renamed; in a build that verifies, what it would
    // have made, to compare with the files put together whole.
    let mut spliced: Option<Vec<(usize, String)>> = None;
    let mut check: Option<(dz_c::Emitted, Vec<(usize, String)>)> = None;
    // An edit inside bodies puts only its texts into the last build's files (T-0424,
    // `dz_c::layout`).
    let (mut out, some) = lowerer.run(reusing, |lowered, reusing| {
        let Some(r) = reusing else { return Some(dz_c::put_together(ws, lowered, None)) };
        if let (Some(layout), Some(earlier)) = (r.records.layout(), r.records.lowered_store()) {
            let changed_file = layout.files.iter().find(|f| !on_disk(c_dir, f));
            let attempt = match changed_file {
                _ if layout.renames != renamed => Err("the `#line` renames changed".to_owned()),
                Some((name, len, time)) => Err(format!(
                    "{name} is not as the last build left it (size and time {len} {time}, now {:?})",
                    Written::stamp(&c_dir.join(name))
                )),
                None => lowered.spliced(&layout, &earlier, &read, &rename).map_err(str::to_owned),
            };
            match attempt {
                Ok((fast, changed)) if !r.verify => {
                    spliced = Some(changed);
                    return Some(fast);
                }
                Ok(both) => check = Some(both),
                // Said only where the edit corpus can read it: why the files are put together.
                Err(why) if r.verify => eprintln!(
                    "note: DZ_INCREMENTAL=verify: the files are put together whole, as {why}"
                ),
                Err(_) => {}
            }
        }
        let Some(store) = r.records.store() else {
            check = None;
            return None;
        };
        Some(dz_c::put_together(ws, lowered, Some(store)))
    });
    if let (Some(r), true, None) = (reusing, some, &spliced) {
        if r.verify {
            let whole = dz_c::put_together(ws, lowerer.whole(), None);
            let differing: Vec<&str> = whole
                .files
                .iter()
                .filter(|(name, text)| {
                    out.files.iter().find(|(n, _)| n == name).map(|(_, t)| t) != Some(text)
                })
                .map(|(name, _)| name.as_str())
                .chain(
                    out.files
                        .iter()
                        .filter(|(n, _)| !whole.files.iter().any(|(w, _)| w == n))
                        .map(|(n, _)| n.as_str()),
                )
                .collect();
            r.say_whose_std();
            if !differing.is_empty() {
                eprintln!(
                    "error: DZ_INCREMENTAL=verify: lowering only some modules wrote files a whole build does not: {}",
                    differing.join(", ")
                );
                return Err(ExitCode::FAILURE);
            }
        }
    }
    // A `.c` file whose text, before its `#line`s are renamed, is the last build's, renamed
    // the same way, is the file on disk, if nothing has changed that since: it is neither
    // renamed, compared nor written again (T-0424). Most of an edit's files are. What is
    // compiled is read from disk, so its text here is not needed. A splice's files are
    // renamed already, and every other file is as the last build wrote it.
    let written_path = c_dir.join("obj").join("dz").join("files");
    let before = Written::read(&written_path);
    let keys = match &spliced {
        Some(_) => vec![0; out.files.len()],
        None => Written::keys(&out.files, renamed),
    };
    let kept: Vec<bool> = out
        .files
        .iter()
        .zip(&keys)
        .map(|((name, _), key)| match &spliced {
            Some(_) => name.ends_with(".c"),
            None => name.ends_with(".c") && before.current(c_dir, name, *key),
        })
        .collect();
    if line_directives && spliced.is_none() {
        for ((_, text), kept) in out.files.iter_mut().zip(&kept) {
            if !kept {
                *text = crate::build::with_embedded_lines(text, &renames);
            }
        }
    }
    // A splice made where the files were put together whole as well: the two must agree,
    // file for file, every file the splice left as it was being as the last build wrote it.
    if let Some((fast, changed)) = &check {
        let names = |e: &dz_c::Emitted| e.files.iter().map(|(n, _)| n.clone()).collect::<Vec<_>>();
        let mut differing: Vec<String> = Vec::new();
        if names(fast) != names(&out) || fast.sources != out.sources {
            differing.push("the list of files".to_owned());
        }
        for (i, ((name, text), kept)) in out.files.iter().zip(&kept).enumerate() {
            if !name.ends_with(".c") || differing.len() > 1 {
                continue;
            }
            let whole = if *kept { rename(text) } else { text.clone() };
            let made = match changed.iter().find(|(f, _)| *f == i) {
                Some((_, t)) => Some(t.clone()),
                None => read(name),
            };
            if made.as_deref() != Some(whole.as_str()) {
                differing.push(name.clone());
            }
        }
        if !differing.is_empty() {
            eprintln!(
                "error: DZ_INCREMENTAL=verify: putting only the edit's texts into the files made files putting them together does not: {}",
                differing.join(", ")
            );
            return Err(ExitCode::FAILURE);
        }
        eprintln!(
            "note: DZ_INCREMENTAL=verify: the edit's texts put into {} of the files made what putting them together whole does",
            changed.len()
        );
    }
    let obj_dir = c_dir.join("obj");
    if let Err(e) = std::fs::create_dir_all(c_dir) {
        eprintln!("error: cannot create {}: {e}", c_dir.display());
        return Err(ExitCode::FAILURE);
    }
    let write_file = |path: &Path, text: &str| {
        let same = std::fs::read_to_string(path).is_ok_and(|old| old == text);
        if !same {
            if let Err(e) = std::fs::write(path, text) {
                eprintln!("error: cannot write {}: {e}", path.display());
                return Err(ExitCode::FAILURE);
            }
        }
        Ok(())
    };
    let mut after = Written::default();
    match &spliced {
        // What the last build wrote stays, a file spliced now with no key: the next build
        // that puts the files together whole compares it with the one on disk.
        Some(changed) => {
            after.files = before.files.clone();
            for (i, text) in changed {
                let name = &out.files[*i].0;
                let path = c_dir.join(name);
                write_file(&path, text)?;
                after.note(&path, name, 0);
            }
            for (name, text) in out.files.iter().filter(|(n, _)| !n.ends_with(".c")) {
                write_file(&c_dir.join(name), text)?;
            }
        }
        None => {
            for (((name, text), key), kept) in out.files.iter().zip(&keys).zip(&kept) {
                let path = c_dir.join(name);
                if !kept {
                    write_file(&path, text)?;
                }
                if name.ends_with(".c") {
                    after.note(&path, name, *key);
                }
            }
        }
    }
    after.write(&written_path);
    // What the next build splices into: the files as they are now on disk.
    if let Some(layout) = &mut out.layout {
        layout.renames = renamed;
        for f in &mut layout.files {
            (f.1, f.2) = Written::stamp(&c_dir.join(&f.0)).unwrap_or_default();
        }
    }
    // A module deleted or renamed, or one left with no instances to hold, leaves its files from
    // an earlier build: never compiled or linked again, but taken away with their objects so
    // that `build/c` holds this program's C and nothing else.
    let written: std::collections::HashSet<&str> =
        out.files.iter().map(|(n, _)| n.as_str()).collect();
    for entry in std::fs::read_dir(c_dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if written.contains(name.as_str()) {
            continue;
        }
        if let Some(stem) = name.strip_suffix(".c") {
            let _ = std::fs::remove_file(entry.path());
            for ext in ["o", "obj", "key"] {
                let _ = std::fs::remove_file(obj_dir.join(format!("{stem}.{ext}")));
            }
        } else if name.ends_with(".h") {
            // A header no file includes any more, such as the `dz_program.h` of a build from
            // before each file defined its own types (T-0348).
            let _ = std::fs::remove_file(entry.path());
        }
    }
    let started = timings.lap("emit C", started);
    if !out.diagnostics.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &out.diagnostics);
        return Err(crate::failure(&out.diagnostics));
    }
    Ok((out, started, lowerer.full.into_inner()))
}

/// Lowers an analysed program for either backend: all of it, or with the last build's records only
/// what an edit reaches (T-0349).
pub(crate) struct Lowerer<'a> {
    analysis: &'a crate::build::Analysis,
    ws: &'a dz_project::Workspace,
    res: &'a dz_resolve::Resolution,
    table: &'a dz_check::TypeTable,
    hir: &'a dz_hir::Hir,
    mono: &'a dz_mono::Mono,
    mode: dz_c::Mode,
    optimize: Optimize,
    line_directives: bool,
    /// Where a profiled program writes its report.
    profile: Option<String>,
    /// Whether what is lowered becomes C's files, or a backend's object ([`Records::kept_hot`]).
    ///
    /// [`Records::kept_hot`]: crate::reuse::Records::kept_hot
    pub writes_c: bool,
    /// Every body placed, where what analysis placed was not enough ([`Built::placements`]).
    pub full: std::cell::OnceCell<dz_flow::placement::Placements>,
}

impl<'a> Lowerer<'a> {
    pub fn new(
        analysis: &'a crate::build::Analysis,
        mode: dz_c::Mode,
        optimize: Optimize,
        line_directives: bool,
        profile: Option<String>,
    ) -> Result<Lowerer<'a>, ExitCode> {
        let (Some(ws), Some(res), Some(table), Some(hir), Some(mono)) =
            (&analysis.ws, &analysis.resolution, &analysis.table, &analysis.hir, &analysis.mono)
        else {
            eprintln!("error: analysis did not finish");
            return Err(ExitCode::FAILURE);
        };
        let full = std::cell::OnceCell::new();
        Ok(Lowerer {
            analysis,
            ws,
            res,
            table,
            hir,
            mono,
            mode,
            optimize,
            line_directives,
            profile,
            writes_c: true,
            full,
        })
    }

    /// What the modules lowered are placed with: what analysis placed, unless it placed only
    /// some modules and one not placed is lowered too, when every body is placed (T-0291).
    fn placements(
        &self,
        lower: Option<&HashSet<ModuleId>>,
    ) -> Option<&dz_flow::placement::Placements> {
        let placed = self.analysis.placements.as_ref()?;
        match (&self.analysis.placed, lower) {
            (None, _) => Some(placed),
            (Some(only), Some(lower)) if lower.is_subset(only) && !placed.missed() => Some(placed),
            (Some(_), _) => Some(
                self.full.get_or_init(|| dz_flow::placement::place(self.hir, self.table, self.res)),
            ),
        }
    }

    fn with(
        &self,
        mono: &dz_mono::Mono,
        lower: Option<&HashSet<ModuleId>>,
        kept_hot: &BTreeMap<String, String>,
    ) -> dz_c::Lowered {
        dz_c::lower(
            self.ws,
            self.res,
            self.table,
            self.hir,
            mono,
            &self.analysis.map,
            &self.analysis.files,
            self.line_directives,
            self.optimize != Optimize::Debug,
            // Generic instances copied into each file that calls them, as C++ templates are
            // compiled in each: a shipping build's. A release build leaves them in their
            // module's instances file, so an edit compiles only its own code again
            // (`dz_c::copied_body` has the measurements).
            self.optimize == Optimize::Shipping,
            // Memory is placed as the C++ build places it: unless the root manifest says
            // `regions = false`, or `DZ_REGIONS=0` builds the heap-only program (spec §14.6).
            self.placements(lower).filter(|_| {
                self.ws.module(self.ws.root).build.regions
                    && !std::env::var_os("DZ_REGIONS").is_some_and(|v| v == "0")
            }),
            self.mode,
            lower,
            self.profile.as_deref(),
            kept_hot,
        )
    }

    fn every_instance(&self) -> dz_mono::Mono {
        dz_mono::monomorphize_only(self.res, self.table, self.hir, None)
    }

    /// The whole program lowered, whatever analysis finished: what a build that verifies compares.
    pub fn whole(&self) -> dz_c::Lowered {
        self.with(&self.every_instance(), None, &BTreeMap::new())
    }

    /// Lowers what this build must and gives what `finish` makes of it, and whether that was only
    /// some modules. `finish` is then given the records to take the others from, and may give
    /// none where it cannot, when the whole program is lowered.
    ///
    /// Only the modules analysis finished are lowered; a kept module above one whose facts changed
    /// is lowered too, instantiated again for it, and a program that reads the type table is
    /// lowered whole (T-0349).
    pub fn run<T>(
        &self,
        reusing: Option<Reusing<'_>>,
        mut finish: impl FnMut(dz_c::Lowered, Option<Reusing<'_>>) -> Option<T>,
    ) -> (T, bool) {
        let mut lower: Option<HashSet<ModuleId>> =
            self.analysis.finished.clone().filter(|_| reusing.is_some());
        let mut again: Option<dz_mono::Mono> = None;
        // Over every time round, which is the work there was.
        let mut functions = 0;
        let say = |n: usize| {
            if reusing.is_some_and(|r| r.verify) {
                eprintln!("note: DZ_INCREMENTAL=verify: {n} functions were lowered");
            }
        };
        loop {
            let mono = again.as_ref().unwrap_or(self.mono);
            let (Some(chosen), Some(r)) = (&lower, reusing) else {
                // Analysis made the instances of the modules it finished alone.
                if again.is_none() && self.analysis.finished.is_some() {
                    again = Some(self.every_instance());
                    continue;
                }
                let whole = self.with(mono, None, &BTreeMap::new());
                say(functions + whole.functions());
                let made = finish(whole, None);
                return (made.expect("a whole program needs no records"), false);
            };
            // Of a program whose code can be swapped, what the others have the runtime told of.
            let kept_hot = match self.ws.hot {
                false => Some(BTreeMap::new()),
                true => {
                    let stems: Vec<String> = chosen
                        .iter()
                        .map(|m| dz_c::module_stem(&self.ws.module(*m).name))
                        .collect();
                    let stems = stems.iter().map(String::as_str).collect();
                    r.records.kept_hot(&stems, !self.writes_c)
                }
            };
            let lowered = kept_hot.map(|k| self.with(mono, Some(chosen), &k));
            functions += lowered.as_ref().map_or(0, |l| l.functions());
            let Some(lowered) = lowered.filter(|l| l.noted()) else {
                lower = None;
                again = Some(self.every_instance());
                continue;
            };
            // Something these modules use only a kept module asks for: the same modules, with
            // every module's instances (T-1141).
            if mono.missed() {
                if r.verify {
                    eprintln!("note: DZ_INCREMENTAL=verify: every module's instances were made");
                }
                again = Some(self.every_instance());
                continue;
            }
            // They write a body again that no change reached, and that was not placed: the same
            // modules, with every body placed (T-1545). Once is enough, since that leaves none
            // out.
            if self.full.get().is_none()
                && self.analysis.placements.as_ref().is_some_and(|p| p.missed())
            {
                if r.verify {
                    eprintln!("note: DZ_INCREMENTAL=verify: every body was placed");
                }
                continue;
            }
            // `std`'s own pieces read none, so they are any program's (`std_pieces.rs`).
            if lowered.reflects() && !r.records.keeps_only_std() {
                lower = None;
                again = Some(self.every_instance());
                continue;
            }
            let extra = r.records.facts_changed(self.ws, chosen, lowered.facts());
            if !extra.is_empty() {
                let mut more = chosen.clone();
                more.extend(extra);
                again =
                    Some(dz_mono::monomorphize_only(self.res, self.table, self.hir, Some(&more)));
                lower = Some(more);
                continue;
            }
            say(functions);
            if let Some(made) = finish(lowered, reusing) {
                return (made, true);
            }
            lower = None;
            again = Some(self.every_instance());
        }
    }
}

/// Whether a file is on disk as a layout recorded it, by its size and modification time.
fn on_disk(c_dir: &Path, (name, len, time): &(String, u64, u128)) -> bool {
    Written::stamp(&c_dir.join(name)) == Some((*len, *time))
}

/// What [`write`] last wrote of each `.c` file: a key of its text before its `#line`s were
/// renamed, with the renames, and the size and time the file on disk had once written, so
/// that a file changed since, by anything, is not taken for it (T-0424).
#[derive(Default)]
struct Written {
    files: HashMap<String, (u64, u64, u128)>,
}

impl Written {
    /// Each file's key: SipHash, the standard library's, of its text and the renames. A key
    /// that matched another text would leave a wrong file on disk, so not the fast hash files
    /// are put together with. Tens of megabytes, so on every core.
    fn keys(files: &[(String, String)], renamed: u64) -> Vec<u64> {
        let key = |text: &str| {
            let mut h = std::hash::DefaultHasher::new();
            text.hash(&mut h);
            renamed.hash(&mut h);
            h.finish()
        };
        // WASI has no threads: spawning one is a trap there, as `dz_c`'s `in_parallel` knows.
        if cfg!(target_family = "wasm") {
            return files.iter().map(|(_, t)| key(t)).collect();
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get()).min(8);
        let per = files.len().div_ceil(threads).max(1);
        std::thread::scope(|s| {
            let parts: Vec<_> = files
                .chunks(per)
                .map(|part| s.spawn(move || part.iter().map(|(_, t)| key(t)).collect::<Vec<_>>()))
                .collect();
            parts.into_iter().flat_map(|p| p.join().unwrap_or_default()).collect()
        })
    }

    /// The size and modification time of the file at `path`, in nanoseconds.
    fn stamp(path: &Path) -> Option<(u64, u128)> {
        let meta = std::fs::metadata(path).ok()?;
        let time = meta.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
        Some((meta.len(), time.as_nanos()))
    }

    fn read(path: &Path) -> Written {
        let text = std::fs::read_to_string(path).unwrap_or_default();
        let mut files = HashMap::new();
        for line in text.lines() {
            let mut parts = line.split('\t');
            let (Some(name), Some(key), Some(len), Some(time)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                return Written::default();
            };
            let (Ok(key), Ok(len), Ok(time)) = (key.parse(), len.parse(), time.parse()) else {
                return Written::default();
            };
            files.insert(name.to_owned(), (key, len, time));
        }
        Written { files }
    }

    /// Whether `c_dir/name` is still what was written for `key`.
    fn current(&self, c_dir: &Path, name: &str, key: u64) -> bool {
        let Some(&(k, len, time)) = self.files.get(name) else { return false };
        k == key && Written::stamp(&c_dir.join(name)) == Some((len, time))
    }

    fn note(&mut self, path: &Path, name: &str, key: u64) {
        if let Some((len, time)) = Written::stamp(path) {
            self.files.insert(name.to_owned(), (key, len, time));
        }
    }

    /// Written whole each build; one that cannot be written leaves the next build writing
    /// every file, which is always right.
    fn write(&self, path: &Path) {
        let mut names: Vec<&String> = self.files.keys().collect();
        names.sort();
        let mut out = String::new();
        for n in names {
            let (k, len, time) = self.files[n];
            out.push_str(&format!("{n}\t{k}\t{len}\t{time}\n"));
        }
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if std::fs::write(path, out).is_err() {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// The warnings `cl.exe` gives about a correct program, which every compile of the C output
/// turns off, and its link too, where an optimised build's code is generated. Why each is in
/// the comment where the flags are built.
const MSVC_QUIET: [&str; 11] = [
    "/wd4100", "/wd4189", "/wd4310", "/wd4459", "/wd4701", "/wd4702", "/wd4703", "/wd4714",
    "/wd4717", "/wd4723", "/wd4756",
];

/// Whether the marker of a link that failed with link-time optimisation is to be heeded: for a
/// day, after which the next build that has something to do tries again.
fn in_force(marker: &Path) -> bool {
    let Ok(written) = std::fs::metadata(marker).and_then(|m| m.modified()) else { return false };
    // One whose time is still to come was written by a clock since put right.
    written.elapsed().is_ok_and(|age| age < std::time::Duration::from_secs(24 * 60 * 60))
}

/// The C compiler: `--cc`, else `DZ_CC`, else the manifest's `cc` (its
/// `[build.target.<os>]` first), else for a debug build the TCC shipped with `dz` (T-0347),
/// else the system's ([`system_c_compiler`]). An optimised build never takes TCC unless
/// asked: it barely optimises. Nor does a project with a library TCC cannot build, which
/// says so and builds with the system's compiler.
/// The optimisation flags of a build by `cc` in this mode: the generated code's, and the
/// libraries' its recipes compile, so a debug build is debuggable into a library. One
/// function, so `dz fetch` compiles the libraries with what a build passes and the build
/// finds them up to date.
pub(crate) fn optimisation_flags(cc: &str, optimize: Optimize) -> Vec<String> {
    let tcc = Path::new(cc).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
    let msvc = crate::toolchain::is_msvc(cc);
    let mut opt: Vec<String> = Vec::new();
    match optimize {
        // `cl.exe`'s, as the C++ build's: `/Z7` keeps each object's debug information in it.
        // `DZ_OPTIMIZE` is what tells the runtime's `DZ_INLINE` the build optimises, which
        // GCC and clang say with `__OPTIMIZE__` and `cl.exe` never does (T-0353).
        _ if msvc => {
            opt = crate::toolchain::optimisation(cc, optimize);
            if optimize != Optimize::Debug {
                opt.push("/DDZ_OPTIMIZE".into());
                opt.extend(crate::toolchain::msvc_cure(cc).map(str::to_owned));
            }
        }
        Optimize::Debug => {
            opt.push("-O0".into());
            // TCC's own `-g` writes stabs, which today's debuggers read poorly.
            opt.push(if tcc { "-gdwarf".into() } else { "-g".into() });
        }
        Optimize::Release => opt.push("-O2".into()),
        Optimize::Shipping => {
            opt.push("-O3".into());
            opt.push("-DNDEBUG".into());
        }
    }
    // GCC's inlining budget, as the C++ build sets it (`build.rs`, T-0190, T-0234): at -O2 a
    // function not declared `inline` is inlined only up to 15 instructions, and inlining
    // stops once the program, which always carries `std`, has grown by 40%. Without them
    // `Random::next_u64` stayed a call in `random`'s loop that C++ inlined. In `opt`, so the
    // link, where link-time optimisation inlines, has them too.
    //
    // And its loop unswitching, which GCC runs only at -O3 and clang at -O2: a loop that tests
    // something it never changes becomes one loop per answer. A generic iterator's choice
    // made when it starts, such as which storage an ECS query over a pack walks, is such a
    // test, in every row; without it the battle took 1.45x the time of a query written for
    // two components, and with it no other benchmark moved by 1% (T-0436).
    if !tcc && !msvc && optimize != Optimize::Debug && crate::build::is_gcc(cc) {
        for p in ["max-inline-insns-auto=70", "inline-unit-growth=100"] {
            opt.push("--param".into());
            opt.push(p.into());
        }
        opt.push("-funswitch-loops".into());
    }
    opt
}

/// Whether the program's own C can start a thread: names the runtime's `thread_start` (from
/// `spawn`), `parallel_run` (`parallel`) or `parallel_range` (`parallel for`) outside it, which
/// defines both whatever the program does. Read from the files on disk, which an incremental
/// build leaves whole. A thread a C library starts itself is not seen.
fn starts_threads(c_dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(c_dir) else { return false };
    entries.flatten().any(|e| {
        let name = e.file_name().to_string_lossy().into_owned();
        name.ends_with(".c")
            && !name.starts_with("dz_rt")
            && std::fs::read_to_string(e.path()).is_ok_and(|text| {
                ["dz_native_thread_start(", "dz_native_parallel_run(", "dz_parallel_range("]
                    .iter()
                    .any(|f| text.contains(f))
            })
    })
}

/// What a web build that starts threads links with (T-0503): Emscripten's threads, on Web
/// Workers sharing the module's memory, made before `main` so a thread started and joined at
/// once has one to run on; a thread past them fails to start, and `spawn` panics, saying so,
/// rather than waiting for a worker the page makes only when it is next idle. `-Wno-pthreads-
/// mem-growth`: memory that grows is slower to read from JavaScript under threads, which
/// only the browser's side of the program does.
fn web_thread_flags() -> Vec<String> {
    [
        "-pthread",
        "-sPTHREAD_POOL_SIZE=navigator.hardwareConcurrency+4",
        "-sPTHREAD_POOL_SIZE_STRICT=2",
        "-Wno-pthreads-mem-growth",
    ]
    .into_iter()
    .map(str::to_owned)
    .collect()
}

/// The check a threaded page makes before anything else (T-0503): without isolation across
/// origins a page has no shared memory, and the program could not start at all.
const WEB_THREADS: &str = include_str!("web_threads.js");

/// The page of a web build (T-0674): `index.html`, beside the program's `.js` it loads.
/// Emscripten's own page is its test page (a logo, a log box, buttons), and a host such as
/// itch.io opens `index.html`, so the folder is uploaded as it is. Written only when it
/// differs, so a rebuild that changes nothing leaves the folder alone.
fn web_page(script: &Path, name: &str) -> Result<PathBuf, ExitCode> {
    let file = script.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let text = WEB_PAGE.replace("{{TITLE}}", name).replace("{{SCRIPT}}", &file);
    let page = script.with_file_name("index.html");
    // The page as builds before T-0674 named it, Emscripten's: not the program's any more.
    let _ = std::fs::remove_file(script.with_file_name(format!("{name}.html")));
    if std::fs::read_to_string(&page).ok().as_deref() != Some(text.as_str()) {
        if let Err(e) = std::fs::write(&page, text) {
            eprintln!("error: cannot write {}: {e}", page.display());
            return Err(ExitCode::FAILURE);
        }
    }
    Ok(page)
}

const WEB_PAGE: &str = include_str!("web_page.html");

/// The JavaScript that keeps what a web build writes (T-0505), linked as an Emscripten library.
const WEB_SAVES: &str = include_str!("web_saves.js");

/// What `emcc`'s link of a web build adds (T-0501), each a setting of Emscripten's own:
///
/// - `ALLOW_MEMORY_GROWTH`: a module's memory is fixed unless it may grow, and a program's
///   regions and heap take what they need as it runs, as on any other system.
/// - `STACK_SIZE`: Emscripten's own is 64 KiB, which a recursion a desktop runs overflows. 1
///   MiB is Windows' main stack, the smallest of the systems every test program runs on.
/// - `ASYNCIFY`: a game's loop that never returns still lets the browser draw, so a desktop
///   game builds for the web unchanged (the user's call, T-0500). A game that hands the
///   browser its frame function instead turns it off, `[build.target.web] asyncify = false`,
///   for the size and speed back.
/// - `EXIT_RUNTIME`: what runs as a program ends, its statics' drops and the flush of its
///   output, runs at the end of `main`, and Node, which runs a page's `.js` too (T-0502),
///   exits with the program's code.
/// - In a debug build, `STACK_OVERFLOW_CHECK=2`: WebAssembly has no guard page, so every
///   function checks its frame, and an overflow is reported, not a corruption of the data
///   below the stack (spec §1.1).
/// - In an optimised build, the level its C is compiled at: Emscripten's link has work of its own
///   there, on the module and its JavaScript, and without it keeps its checks and long names
///   (T-1097). `DZ_LDFLAGS` come after, and may name another.
fn web_link_flags(optimize: Optimize, asyncify: bool) -> Vec<String> {
    let mut flags: Vec<String> =
        ["-sALLOW_MEMORY_GROWTH=1", "-sSTACK_SIZE=1MB", "-sEXIT_RUNTIME=1"]
            .into_iter()
            .map(str::to_owned)
            .collect();
    if asyncify {
        flags.push("-sASYNCIFY=1".into());
    }
    match optimize {
        Optimize::Debug => flags.push("-sSTACK_OVERFLOW_CHECK=2".into()),
        Optimize::Release => flags.push("-O2".into()),
        Optimize::Shipping => flags.push("-O3".into()),
    }
    flags
}

/// The flags a recipe's libraries and the wrappers over C++ headers are compiled with: the
/// build's optimisation, and on the web `-fexceptions`. Emscripten compiles C++ with its
/// exceptions off unless told, so a throw aborts the page, where a wrapper's `try` must catch
/// it and make it a panic that names the function (spec §15.6). C has no `try`, and is
/// compiled the same with it.
pub(crate) fn library_flags(opt: &[String], web: bool) -> Vec<String> {
    let mut flags = opt.to_vec();
    if web {
        flags.push("-fexceptions".into());
    }
    flags
}

/// The C compiler of a web build: `--cc`, else Emscripten's `emcc` ([`crate::web::find_emcc`]).
/// Never `DZ_CC` or the manifest's `[build] cc`, which name the host's compiler: a web build
/// on a machine set up for desktop builds still builds with Emscripten.
fn web_c_compiler(chosen: Option<&str>) -> String {
    match chosen.filter(|c| !c.is_empty()) {
        Some(cc) => cc.to_owned(),
        None => crate::web::find_emcc()
            .map_or_else(|| "emcc".to_owned(), |p| p.to_string_lossy().into_owned()),
    }
}

/// `dz fetch`: the project's C and C++ libraries built from their recipes' sources, into
/// `build/c/obj/` with the compiler and flags a build in this mode uses, so the build that
/// follows compiles none of them again (T-0418). The ones with a CMake build were built
/// while the workspace loaded.
pub fn build_libraries_for(
    ws: &dz_project::Workspace,
    c_dir: &Path,
    optimize: Optimize,
    compilers: Compilers<'_>,
) -> Result<(), dz_diag::Diagnostics> {
    let root = ws.module(ws.root);
    let chosen = c_compiler(compilers.cc, optimize, ws, root.is_library(), c_dir);
    let cc = chosen.native.unwrap_or(chosen.cc);
    let cxx = match has_cpp_sources(ws) {
        true => cxx_of(&cc, ws, compilers.cxx),
        false => cc.clone(),
    };
    let with = |compiler| {
        let web = ws.target == dz_project::Target::Web;
        let mut opt = library_flags(&optimisation_flags(compiler, optimize), web);
        if root.is_library() {
            opt.extend(crate::library::object_flags(root.build.output, compiler));
        }
        crate::native::Tool { compiler, opt }
    };
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    crate::native::build_libraries(ws, &with(&cc), &with(&cxx), c_dir, &standard).map(|_| ())
}

/// The C compiler of a build, for the C `dz` writes.
struct Chosen {
    cc: String,
    /// The system's, which builds the libraries as DLLs where `cc` is the bundled TCC and
    /// cannot build them itself (T-0779).
    native: Option<String>,
}

/// The variables the program's C headers declare, and whether a macro that Dazzle names may say one
/// of them: glad's `glClear` is its variable `glad_glClear`. Not one that has a type's name too,
/// which C keeps apart (T-1647).
pub(crate) fn foreign_variables(ws: &dz_project::Workspace) -> BTreeMap<String, bool> {
    use dz_project::cppimport::DeclKind;
    let mut out = BTreeMap::new();
    for f in ws.modules().filter_map(|m| m.foreign.as_ref()).filter(|f| !f.header.cpp) {
        let decls = &f.header.decls;
        for d in decls.iter().filter(|d| matches!(d.kind, DeclKind::Static { .. })) {
            let is_type = decls.iter().any(|t| t.kind.is_type() && t.cpp == d.cpp);
            let name = d.cpp.trim_start_matches("::");
            let in_a_macro = f.header.macro_variables.iter().any(|v| v == name) && !is_type;
            *out.entry(name.to_owned()).or_insert(false) |= in_a_macro;
        }
    }
    out
}

/// Where a build whose libraries could not be DLLs records why, so the next one does not try
/// again: for these recipes, this `dz` and this TCC, any of which may change the answer.
fn no_dlls(c_dir: &Path, ws: &dz_project::Workspace) -> PathBuf {
    let mut key = String::new();
    let tools = [std::env::current_exe().ok(), crate::toolchain::bundled_tcc().map(Path::to_owned)];
    for tool in tools.into_iter().flatten() {
        key.push_str(&crate::fresh::tool_line(&tool.to_string_lossy()).unwrap_or_default());
    }
    for (_, lib) in ws.cpp_libs() {
        key.push_str(&format!("{lib:?}"));
    }
    crate::dlls::dir_of(c_dir).join(format!("none-{:016x}", fnv1a(key.as_bytes())))
}

/// The C compiler of a build of `ws`; `library` when what it builds is one for C to link,
/// which the bundled TCC does not build.
fn c_compiler(
    chosen: Option<&str>,
    optimize: Optimize,
    ws: &dz_project::Workspace,
    library: bool,
    c_dir: &Path,
) -> Chosen {
    let alone = |cc: String| Chosen { cc, native: None };
    if ws.target == dz_project::Target::Web {
        return alone(web_c_compiler(chosen));
    }
    if let Some(cc) = named_c_compiler(chosen, ws) {
        if let Some(why) = misread_by_tcc(ws).filter(|_| crate::hot::is_tcc(&cc)) {
            eprintln!("warning: {why}, and `{cc}` by its own: the values may be wrong");
        }
        return alone(cc);
    }
    let tcc = crate::toolchain::bundled_tcc().filter(|_| !ws.hot || crate::hot::BY_TCC);
    if let (Optimize::Debug, Some(tcc)) = (optimize, tcc) {
        let why = if library {
            let name = &ws.module(ws.root).name;
            Some(format!("`{name}` is a library for other compilers' programs"))
        } else {
            beyond_tcc(ws)
        };
        let why =
            why.map(|why| format!("{why}, which the TCC shipped with dz cannot build")).or_else(
                || Some(format!("{}, as the TCC shipped with dz does not", misread_by_tcc(ws)?)),
            );
        let Some(why) = why else {
            return alone(tcc.to_string_lossy().into_owned());
        };
        let cc = system_c_compiler(ws);
        // On Windows the system's compiler builds the libraries as DLLs, which TCC links. Not
        // MinGW's, whose C runtime may be either of Windows' two (`dlls.rs`).
        if cfg!(windows) && !library && !crate::build::is_mingw(&cc) {
            let marker = no_dlls(c_dir, ws);
            let Ok(why) = std::fs::read_to_string(&marker) else {
                return Chosen { cc: tcc.to_string_lossy().into_owned(), native: Some(cc) };
            };
            eprintln!(
                "note: `{cc}` builds the whole program, as its libraries could not be DLLs \
                 before: {}; delete {} to try again",
                why.lines().next().unwrap_or("").trim_end_matches(':'),
                marker.display()
            );
            return alone(cc);
        }
        eprintln!("note: {why}, so `{cc}` builds it");
        return alone(cc);
    }
    alone(system_c_compiler(ws))
}

/// The C compiler named for this build: `--cc`, else `DZ_CC`, else the manifest's `[build]
/// cc`.
pub(crate) fn named_c_compiler(chosen: Option<&str>, ws: &dz_project::Workspace) -> Option<String> {
    chosen
        .map(str::to_owned)
        .or_else(|| std::env::var("DZ_CC").ok().filter(|c| !c.is_empty()))
        .or_else(|| ws.module(ws.root).build.cc.clone())
        .filter(|c| !c.is_empty())
        .map(|cc| crate::toolchain::resolve(&cc))
}

/// The C and C++ compilers a CMake recipe is built with (D-0090): the program's own, so the
/// library and the program it is linked into agree on runtime and ABI (T-0406). The C
/// compiler is chosen as [`c_compiler`] chooses it, but never the bundled TCC, which a CMake
/// recipe rules out ([`beyond_tcc`]) and so never links such a program either; the C++
/// compiler is its driver, as [`cxx_of`] says. `dz check` asks this too, so a check builds
/// the library a build would link.
pub(crate) fn cmake_compilers(
    compilers: Compilers<'_>,
    ws: &dz_project::Workspace,
) -> (String, String) {
    // A web build's library is compiled by `emcc`, as its program is (T-0662): `DZ_CC` and
    // `[build] cc` name the host's.
    let cc = if ws.target == dz_project::Target::Web {
        web_c_compiler(compilers.cc)
    } else {
        named_c_compiler(compilers.cc, ws).unwrap_or_else(|| system_c_compiler(ws))
    };
    let cxx = cxx_of(&cc, ws, compilers.cxx);
    (cc, cxx)
}

/// Whether a C header of the program's declares a struct with a `const` member.
pub(crate) fn has_const_member(ws: &dz_project::Workspace) -> bool {
    use dz_project::cppimport::DeclKind;
    ws.modules().filter_map(|m| m.foreign.as_ref()).filter(|f| !f.header.cpp).any(|f| {
        f.header.decls.iter().any(|d| match &d.kind {
            DeclKind::Struct { fields, .. } => fields.iter().any(|x| x.read_only),
            _ => false,
        })
    })
}

/// Why TCC would call a library of the program's wrongly, if it would: on x86-64 Linux, one that is
/// there already, built by another compiler, and takes a struct that TCC does not pass by the
/// system's rules (T-1612). One built from its sources is TCC's too, and agrees with it.
fn misread_by_tcc(ws: &dz_project::Workspace) -> Option<String> {
    if !cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        return None;
    }
    let built = |f: &dz_project::Foreign| {
        ws.cpp_libs().iter().any(|(_, lib)| lib.name == f.trust.recipe && !lib.sources.is_empty())
    };
    ws.modules().filter_map(|m| m.foreign.as_ref()).filter(|f| !built(f)).find_map(|f| {
        let (function, of) = f.header.passed_otherwise_by_tcc()?;
        Some(format!("`{function}` passes a `{of}` by the system's rules"))
    })
}

/// Why the bundled TCC cannot build this project's libraries, if it cannot: one built by its own
/// CMake, one with C++ sources or compiled as Objective-C, or macOS frameworks to link. A C++
/// header alone too: the wrappers over it are C++, and what links them, the system's, has not the
/// helpers TCC's objects call, `__atomic_load_4` and the like (T-0998), or on Windows cannot read
/// those objects at all (T-0898).
pub(crate) fn beyond_tcc(ws: &dz_project::Workspace) -> Option<String> {
    for (_, lib) in ws.cpp_libs() {
        let name = &lib.name;
        if lib.cmake.is_some() {
            return Some(format!("`{name}` is built with CMake"));
        }
        let cpp = |s: &PathBuf| dz_project::source_language(s) == Some(dz_project::SourceLang::Cpp);
        if lib.sources.iter().any(cpp) {
            return Some(format!("`{name}` has C++ sources"));
        }
        if lib.flags.iter().any(|f| f.contains("objective-c")) {
            return Some(format!("`{name}` is compiled as Objective-C"));
        }
    }
    if let Some(m) = cpp_header(ws) {
        return Some(format!("`{}` is a C++ header", m.name));
    }
    if !ws.link_inputs().frameworks.is_empty() {
        return Some("the program links macOS frameworks".to_owned());
    }
    None
}

/// The C++ compiler beside the C compiler `cc`, which compiles the wrappers over C++ headers
/// and links a program that has them or C++ sources: the one named (`--cxx`, else `DZ_CXX`,
/// else the manifest's `[build] cxx`), else `cl.exe` itself, or `cc`'s own C++ driver
/// (`clang++` for `clang`), so the C++ objects and the C ones agree on flags and runtime. A
/// C compiler with none, such as TCC, still compiles the C, and the system's C++ compiler
/// does the rest.
pub(crate) fn cxx_of(cc: &str, ws: &dz_project::Workspace, chosen: Option<&str>) -> String {
    // A web build's is `--cxx`, else `emcc`'s `em++`: `DZ_CXX` and `[build] cxx` name the
    // host's, as `DZ_CC` does its C compiler ([`web_c_compiler`]).
    if ws.target == dz_project::Target::Web {
        let named = chosen.filter(|c| !c.is_empty()).map(str::to_owned);
        return named
            .or_else(|| crate::native::cxx_driver_for(cc))
            .unwrap_or_else(|| cc.to_owned());
    }
    let named = chosen
        .map(str::to_owned)
        .or_else(|| std::env::var("DZ_CXX").ok())
        .or_else(|| ws.module(ws.root).build.cxx.clone())
        .filter(|c| !c.is_empty());
    if let Some(cxx) = named {
        return crate::toolchain::resolve(&cxx);
    }
    if crate::toolchain::is_msvc(cc) {
        return cc.to_owned();
    }
    crate::native::cxx_driver_for(cc)
        .or_else(|| crate::build::find_compiler(Some(ws), None))
        .unwrap_or_else(|| cc.to_owned())
}

/// Whether a C++ compiler may be asked for anything: a program with no library but
/// `std`'s C, and no C++ header, has nothing for it, and to look for one took 13 ms of every build on Windows (T-1616).
pub(crate) fn may_use_cxx(ws: &dz_project::Workspace) -> bool {
    ws.cpp_libs().iter().any(|(_, lib)| lib.name != dz_project::STD_LIBC)
        || ws.modules().any(|m| m.foreign.as_ref().is_some_and(|f| f.header.cpp))
}

/// Whether a library the workspace builds has C++ sources (spec §15.1).
pub(crate) fn has_cpp_sources(ws: &dz_project::Workspace) -> bool {
    ws.cpp_libs().into_iter().any(|(_, lib)| {
        lib.sources
            .iter()
            .any(|s| dz_project::source_language(s) == Some(dz_project::SourceLang::Cpp))
    })
}

/// A C++ header the program imports, whose wrappers are C++ (spec §15.6) though the library may
/// have no source of its own.
fn cpp_header(ws: &dz_project::Workspace) -> Option<&dz_project::Module> {
    ws.modules().find(|m| m.foreign.as_ref().is_some_and(|f| f.header.cpp))
}

/// How the analysed program is optimised: `--debug`, `--release` or `--shipping`, else the
/// manifest's `[build] optimize`, as the workspace was loaded with (spec §16.5).
pub fn optimize_of(analysis: &crate::build::Analysis) -> Optimize {
    analysis.ws.as_ref().map_or(Optimize::Debug, |ws| ws.module(ws.root).build.optimize)
}

/// The per-user cache's folder of what is known about the toolchain (`dz_project::
/// user_cache_dir`), or where there is none, the build's own.
pub(crate) fn user_obj_dir(c_dir: &Path) -> PathBuf {
    match dz_project::user_cache_dir() {
        Some(dir) => dir.join("obj"),
        None => c_dir.join("obj"),
    }
}

/// The system's C compiler: the first of `cc`, `clang` and `gcc` that runs, else Visual
/// Studio's `cl.exe` where there is one, as the C++ build looks for its compiler
/// (`build::find_compiler`); `cc` if none is found, so the error names it. Windows rarely has
/// a `cc`. `cl` is found where Visual Studio put it when it is not on the `PATH`.
///
/// Where Microsoft's headers are read and a library is built with CMake, has C++ sources or is
/// a C++ header, it is a compiler that uses those headers (T-0768): Visual Studio's own clang,
/// else the first of the three that is not MinGW's, else `cl.exe`, and MinGW's only where there
/// is nothing else. Such a library's headers are set up by the compiler that builds it, or
/// include the C++ library's, so built by MinGW's they cannot be read with Microsoft's, nor
/// Visual Studio's C++ headers compiled by a clang older than they ask for. The same where a
/// header has a type aligned past 16 bytes, which MinGW's GCC passes by value off its alignment
/// (T-0983).
pub(crate) fn system_c_compiler(ws: &dz_project::Workspace) -> String {
    let cpp = || has_cpp_sources(ws) || cpp_header(ws).is_some();
    let over_aligned = || {
        let mut headers = ws.modules().filter_map(|m| m.foreign.as_ref()).map(|f| &f.header);
        headers.any(|h| h.layouts.values().any(|l| l.align > 16))
    };
    if dz_project::reads_microsoft_headers() && (cpp() || has_cmake(ws) || over_aligned()) {
        if let Some(cc) = not_mingw() {
            return cc;
        }
    }
    C_COMPILERS
        .into_iter()
        .find(|c| crate::build::version_of(c).is_some())
        .map(str::to_owned)
        .or_else(crate::toolchain::native_compiler)
        .unwrap_or_else(|| "cc".to_owned())
}

/// Whether there is one on the path.
#[cfg_attr(not(all(feature = "cranelift", not(target_family = "wasm"))), allow(dead_code))]
pub(crate) fn has_c_compiler() -> bool {
    C_COMPILERS.into_iter().any(|c| crate::build::version_of(c).is_some())
}

/// The C compilers looked for on the path, in order.
const C_COMPILERS: [&str; 3] = ["cc", "clang", "gcc"];

/// The first C compiler installed that is not MinGW's: Visual Studio's clang, one on the path, or
/// `cl.exe`.
fn not_mingw() -> Option<String> {
    let fits = |c: &&str| crate::build::version_of(c).is_some() && !crate::build::is_mingw(c);
    crate::toolchain::visual_studio_clang()
        .or_else(|| C_COMPILERS.into_iter().find(fits).map(str::to_owned))
        .or_else(crate::toolchain::native_compiler)
}

/// Whether a library the workspace uses is built by its own CMake (spec §15.1).
fn has_cmake(ws: &dz_project::Workspace) -> bool {
    ws.cpp_libs().into_iter().any(|(_, lib)| lib.cmake.is_some())
}

/// The link through `cl.exe` (T-0345): the optimisation and `DZ_CFLAGS` for the compiler,
/// the objects, then after `/link` what `link.exe` takes, `DZ_LDFLAGS` last.
#[allow(clippy::too_many_arguments)]
fn msvc_link(
    cc: &str,
    opt: &[String],
    lto: bool,
    optimize: Optimize,
    objects: &[PathBuf],
    lib_objects: &[PathBuf],
    exe: &Path,
    inputs: &dz_project::LinkInputs,
) -> Command {
    let mut compile: Vec<String> = vec!["/nologo".into()];
    compile.extend(opt.iter().cloned());
    // An optimised build generates its code at the link (`/GL`), and warns there too.
    compile.extend(MSVC_QUIET.iter().map(|w| w.to_string()));
    let env = |var: &str| -> Vec<String> {
        std::env::var(var)
            .map(|v| v.split_whitespace().map(str::to_owned).collect())
            .unwrap_or_default()
    };
    compile.extend(env("DZ_CFLAGS"));
    let all: Vec<PathBuf> = objects.iter().chain(lib_objects).cloned().collect();
    let mut link_args = crate::toolchain::libraries(cc, &inputs.dirs, &inputs.libs);
    link_args.extend(inputs.flags.iter().cloned());
    link_args.extend(env("DZ_LDFLAGS"));
    crate::toolchain::link(cc, &compile, &all, &link_args, exe, lto, optimize == Optimize::Debug)
}

/// Runs the link, and gives back the executable it made.
/// Says why a link failed. A link error is almost never the compiler's: the code was
/// accepted, and what is missing is a definition, most often a library's that nothing
/// compiles, so that is told apart from the rest, as the C++ build did.
fn link_failed(cc: &str, o: &std::process::Output, ws: &dz_project::Workspace) {
    let mut text = crate::toolchain::complaints(cc, o);
    // Clang on Windows links with `link.exe` where it has no `lld-link` to use, and that says all
    // it has to say on standard output: the driver only adds that it failed (T-1512).
    if !crate::toolchain::is_msvc(cc) {
        text.insert_str(0, &String::from_utf8_lossy(&o.stdout));
    }
    // Not a library the program asked for but the C library itself (T-0347): on Linux, a
    // package of its own, which says what to install rather than to check a recipe.
    if cfg!(target_os = "linux") && crate::build::libc_missing(&text) {
        eprintln!(
            "error: the C library's files a program is linked with are not installed\n  = note: \
             using {cc}\n{}\n  = help: {}",
            text.trim(),
            dz_project::libc_dev_help(std::env::consts::OS)
        );
        return;
    }
    if crate::build::program_held(o) {
        eprintln!(
            "error: the program could not be written, another program has it open\n  = note: \
             using {cc}\n{}\n  = help: close what has it open: the program itself, still \
             running, a debugger or a virus scanner; then build again",
            text.trim()
        );
        return;
    }
    if let Some(name) = crate::build::missing_library(&text) {
        eprintln!("{}", missing_library(cc, text.trim(), &name, ws));
        return;
    }
    if !crate::build::linker_failure(&text) {
        eprintln!("error: linking failed:\n{text}");
        return;
    }
    eprintln!(
        "error: the linker could not find something the program calls\n  = note: using {cc}\n\
         {}\n  = help: the declarations were found but nothing defines them. For a library, \
         check its `[cpp.libs.<name>]` recipe compiles the right `sources` (a single-header \
         library needs one source that defines its `*_IMPLEMENTATION` macro, since a \
         library's `defines` build its own sources and nothing else) and that `link_libs` \
         names every system library it needs (spec §15.1)",
        text.trim()
    );
}

/// What to say of a library the linker could not find, `name` as the program named it
/// (T-0407): who asked for it, where it was looked for, and a file of nearly that name
/// there, which is how a Debug postfix or a misspelt name shows.
fn missing_library(cc: &str, text: &str, name: &str, ws: &dz_project::Workspace) -> String {
    let mut out = format!(
        "error: the linker could not find the library `{name}`\n  = note: using {cc}\n{text}\n"
    );
    let asked = ws.cpp_libs().into_iter().find(|(_, l)| l.link_libs.iter().any(|n| n == name));
    let module = ws.modules().find(|m| m.cpp.link_libs.iter().any(|n| n == name));
    match (asked, module) {
        (Some((_, lib)), _) if lib.cmake.is_some() => out.push_str(&format!(
            "  = note: `{}` asks for it: the pkg-config file its CMake build installed, or \
             its recipe's `link_libs`\n",
            lib.name
        )),
        (Some((m, lib)), _) => out.push_str(&format!(
            "  = note: `[cpp.libs.{}]` asks for it in its `link_libs` ({})\n",
            lib.name,
            m.manifest_path.display()
        )),
        (None, Some(m)) => out.push_str(&format!(
            "  = note: `[cpp] link_libs` asks for it ({})\n",
            m.manifest_path.display()
        )),
        (None, None) => {}
    }
    let dirs = ws.link_inputs().dirs;
    if dirs.is_empty() {
        out.push_str(
            "  = note: no `lib_dirs` were given: only the linker's own folders were searched\n",
        );
    } else {
        let list: Vec<String> = dirs.iter().map(|d| d.display().to_string()).collect();
        out.push_str(&format!(
            "  = note: searched {}, then the linker's own folders\n",
            list.join(", ")
        ));
    }
    // `libSDL2-staticd.a` beside a missing `-lSDL2-static`: a Debug postfix (T-0408), or a
    // name that is nearly right.
    let stem = name.strip_prefix(':').unwrap_or(name).to_lowercase();
    let near: Vec<String> = dirs
        .iter()
        .flat_map(|d| std::fs::read_dir(d).into_iter().flatten().flatten())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|f| {
            let f = f.to_lowercase();
            let bare = f.strip_prefix("lib").unwrap_or(&f);
            (f.ends_with(".a")
                || f.ends_with(".lib")
                || f.ends_with(".so")
                || f.ends_with(".dylib"))
                && (bare.starts_with(&stem) || f.starts_with(&stem))
        })
        .collect();
    if !near.is_empty() {
        out.push_str(&format!("  = note: nearly that name, there: {}\n", near.join(", ")));
    }
    out.push_str(
        "  = help: a library file is missing, not a definition: check the name (no `lib` \
         prefix, no extension), that the library was built, and that its folder is in the \
         recipe's `lib_dirs` (spec §15.1)",
    );
    out
}

fn link_with(
    link: Command,
    cc: &str,
    exe: PathBuf,
    c_dir: &Path,
    ws: &dz_project::Workspace,
    timings: &mut dz_driver::Timings,
    started: Instant,
) -> Result<PathBuf, ExitCode> {
    // Beside the program's `bin/`, where a copy of the program does not take it along.
    let rsp = c_dir.join("link.rsp");
    let mut link = match crate::toolchain::fit_line(link, cc, &rsp) {
        Ok(link) => link,
        Err(e) => {
            eprintln!("error: cannot write {}: {e}", rsp.display());
            return Err(ExitCode::FAILURE);
        }
    };
    match crate::build::run_linker(&mut link) {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            link_failed(cc, &o, ws);
            return Err(ExitCode::FAILURE);
        }
        Err(e) => {
            eprintln!("error: cannot run `{cc}`: {e}");
            return Err(ExitCode::FAILURE);
        }
    }
    timings.lap("link", started);
    Ok(exe)
}
