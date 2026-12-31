//! The program's machine code from Cranelift (T-0343, `dz_clif`), linked with the runtime by the
//! TCC shipped with `dz`, so no compiler is run on the program and none need be installed. It is
//! what makes a debug build where it can (`suits`, T-1606), with C for what it cannot, and what
//! `--backend cranelift` asks for.
//!
//! A C library's code is reached through a small C file over its headers (`dz_clif::foreign`),
//! which the same TCC compiles. The library itself is built as the C backend builds it in a debug
//! build: by that TCC, or by the system's compiler into DLLs where TCC cannot (`dlls.rs`).
//!
//! Elsewhere than on Windows objects are of one kind whoever made them, so where TCC cannot build
//! what the program uses, the system's compiler does what it does here, and nothing is a DLL. On
//! macOS it always does: `dz` ships no TCC there (`linker`, T-1064).
//!
//! In a `dz` built with the `cranelift` feature alone (D-0221). Apart from `cbuild.rs`'s build
//! in what it makes, in a folder of its own, `build/clif/`, but for the program, which is where
//! that build puts it, in `build/c/bin/`. When it is made is that build's: the
//! stamp a build leaves, and the records that let the next lower only what an edit reaches, are
//! the same (`cbuild::cmd_with`, `cbuild::Lowerer`).

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use dz_project::Optimize;

use crate::cbuild::{Backend, Built, CArgs, Compilers, Lowerer, Reusing};
use crate::dev::THROUGH_C_NOTE;
use crate::hot::is_tcc;

/// Whether a build that names no backend is made with this one: a debug build of a program for this
/// machine, where nobody named a C compiler or said anything to one.
pub fn suits(args: &CArgs<'_>) -> bool {
    let entry = Path::new(args.entry);
    let unsaid = |v: &&str| std::env::var_os(v).is_none_or(|v| v.is_empty());
    dz_clif::HERE
        && !args.emit_only
        && !args.options.profile
        && args.line_directives
        && args.compilers.cc.is_none()
        && ["DZ_CC", "DZ_CFLAGS", "DZ_LDFLAGS"].iter().all(unsaid)
        && links()
        && dz_project::build_optimize(entry, args.options.optimize) == Optimize::Debug
        && dz_project::build_target(entry, args.options.target) != dz_project::Target::Web
        && dz_project::build_output(entry) == dz_project::OutputKind::Executable
        && !dz_project::names_c_compiler(entry)
}

/// Whether there is what links it ([`linker`]). A Linux with no C compiler of its own is built through C,
/// by the bundled TCC.
fn links() -> bool {
    if cfg!(windows) {
        crate::toolchain::bundled_tcc().is_some()
    } else {
        cfg!(target_os = "macos") || crate::cbuild::has_c_compiler()
    }
}

/// What stopped a build that is not for a mistake in the program.
struct Refusals {
    /// Whether this backend was asked for by name: an error then, where otherwise C builds it.
    asked: bool,
    why: RefCell<Option<String>>,
}

impl Refusals {
    /// The program is one this backend does not build.
    fn cannot(&self, what: &str) -> ExitCode {
        if self.asked {
            return cannot(what);
        }
        self.failed(what.to_owned())
    }

    fn failed(&self, what: String) -> ExitCode {
        if self.asked {
            eprintln!("error: {what}");
        } else {
            *self.why.borrow_mut() = Some(what);
        }
        ExitCode::FAILURE
    }
}

/// Once a program that `dz dev` runs is built through C, its next builds are: code from the other
/// backend would start it again.
static THROUGH_C: AtomicBool = AtomicBool::new(false);

/// C is to build it instead; and whether what the analysis warns of has been said.
pub struct ThroughC {
    pub warned: bool,
}

/// Builds, and runs, what `args` say, or gives it to C, which is never so where this backend was
/// `asked` for.
pub fn cmd(args: &CArgs<'_>, asked: bool) -> Result<ExitCode, ThroughC> {
    let root = crate::project_root(args.entry);
    // Why it could not, the last time.
    let note = root.join("build").join("clif").join("refused.txt");
    let before = std::fs::read_to_string(&note).ok();
    if !asked {
        let hot = args.options.hot && THROUGH_C.load(Ordering::Relaxed);
        if hot || (before.is_some() && crate::cbuild::holds(args)) {
            return Err(ThroughC { warned: false });
        }
    }
    let refusals = Refusals { asked, why: RefCell::default() };
    let code = cmd_of(args, root, &refusals);
    let Some(why) = refusals.why.into_inner() else {
        if before.is_some() && code == ExitCode::SUCCESS {
            let _ = std::fs::remove_file(&note);
        }
        return Ok(code);
    };
    if before.as_deref() != Some(&*why) {
        eprintln!("{THROUGH_C_NOTE}, as Cranelift cannot build this program yet: {why}");
        let _ = std::fs::write(&note, why);
    }
    THROUGH_C.store(true, Ordering::Relaxed);
    Err(ThroughC { warned: true })
}

fn cmd_of(args: &CArgs<'_>, root: PathBuf, refusals: &Refusals) -> ExitCode {
    let target = dz_project::build_target(Path::new(args.entry), args.options.target);
    let library = dz_project::build_output(Path::new(args.entry));
    let refused = if target == dz_project::Target::Web {
        Some("a web page")
    } else if library != dz_project::OutputKind::Executable {
        Some("a library")
    } else if args.options.profile {
        Some("a profiled program")
    } else {
        None
    };
    if let Some(what) = refused {
        return refusals.cannot(what);
    }
    if cfg!(windows) && crate::toolchain::bundled_tcc().is_none() {
        eprintln!(
            "error: `--backend cranelift` links with the TCC shipped with dz, which is not beside \
             this one (`lib/tcc/`)"
        );
        return ExitCode::FAILURE;
    }
    let builds = match args.options.hot {
        true => root.join("build").join("dev"),
        false => root.join("build"),
    };
    let (dir, place) = (builds.join("clif"), builds.join("c"));
    let backend = Backend {
        name: format!("cranelift {}", flags()),
        place: place.clone(),
        reads_store: true,
        build: &|analysis, dir, reusing, timings| {
            let cc = analysis.ws.as_ref().map(|ws| linker(ws, args.compilers.cc));
            if let Some(tcc) = cc.as_ref().filter(|cc| !cfg!(windows) && is_tcc(cc)) {
                eprintln!(
                    "error: `--backend cranelift` cannot be used with `{tcc}`, which hands some \
                     structs to functions by rules of its own; name another C compiler"
                );
                return Err(ExitCode::FAILURE);
            }
            let to = Places { dir, place: &place, cc: &cc.unwrap_or_default() };
            build(analysis, to, args, refusals, reusing, timings)
        },
    };
    crate::cbuild::cmd_with(args, dir, &backend, false, false)
}

/// What `DZ_CLIF_FLAGS` asks of Cranelift.
fn flags() -> String {
    std::env::var("DZ_CLIF_FLAGS").unwrap_or_default()
}

fn cannot(what: &str) -> ExitCode {
    eprintln!(
        "error: the Cranelift backend cannot build this program yet: {what}\n  = help: without \
         `--backend cranelift` it is built through C, which builds every program"
    );
    ExitCode::FAILURE
}

/// Where a build works, and the TCC that links it. `place` is where the program goes, in its `bin/`, and
/// where the C and C++ libraries are compiled: the C backend's folder, so that what `dz fetch`, `dz
/// check` or a build through C made of them is there (T-1606).
#[derive(Clone, Copy)]
struct Places<'a> {
    dir: &'a Path,
    place: &'a Path,
    cc: &'a str,
}

fn build(
    analysis: &crate::build::Analysis,
    to: Places<'_>,
    args: &CArgs<'_>,
    refusals: &Refusals,
    reusing: Option<Reusing<'_>>,
    timings: &mut dz_driver::Timings,
) -> Result<Built, ExitCode> {
    let Some(ws) = &analysis.ws else {
        eprintln!("error: analysis did not finish");
        return Err(ExitCode::FAILURE);
    };
    let Places { dir, place, cc } = to;
    let bin = &*place.join("bin");
    let failed = |what: String| refusals.failed(what);
    let optimized = crate::cbuild::optimize_of(analysis);
    let optimize = optimized != Optimize::Debug;
    let root = ws.module(ws.root);
    let obj = dir.join("obj");
    for d in [&*obj, bin] {
        std::fs::create_dir_all(d)
            .map_err(|e| failed(format!("cannot create {}: {e}", d.display())))?;
    }
    let started = Instant::now();
    let lines = args.line_directives;
    let mut lowerer = Lowerer::new(analysis, dz_c::Mode::Program, optimized, lines, None)?;
    lowerer.writes_c = false;
    let (whole, _) = lowerer.run(reusing, |lowered, reusing| match reusing {
        Some(r) => {
            let stems = lowered.stems().iter().map(String::as_str).collect();
            let earlier = match r.records.only_kept() {
                true => r.records.store(),
                false => r.records.kept(&stems),
            };
            earlier.map(|earlier| lowered.gathered(Some(earlier)))
        }
        None => Some(lowered.gathered(None)),
    });
    if !whole.diagnostics.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &whole.diagnostics);
        if whole.diagnostics.has_errors() {
            return Err(crate::failure(&whole.diagnostics));
        }
    }
    // Written for the next build while this one goes on, but by `dz dev`, which keeps it in memory.
    let whole = std::sync::Arc::new(whole);
    let ahead = reusing.map(|r| r.records).filter(|_| !ws.hot);
    if let Some(records) = ahead {
        records.write_ahead(&whole);
    }
    let started = timings.lap("lower", started);
    let headers: Vec<_> =
        ws.modules().filter_map(|m| m.foreign.as_ref()).map(|f| &*f.header).collect();
    // What optimized code does is no longer in the order of its lines, nor its variables anywhere.
    let files = (lines && !optimize).then(|| crate::cbuild::names_on_disk(analysis, place));
    let compile = |whole: &dz_c::Gathered, last: Option<dz_clif::Last<'_>>| {
        // A crash in it says so by itself, and is no reason to have no program.
        let made = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let (pieces, program, files) = (&whole.pieces, &whole.program, files.as_ref());
            dz_clif::compile(pieces, program, &headers, optimize, ws.hot, files, last)
        }));
        match made {
            Ok(made) => made.map_err(|r| refusals.cannot(&r.to_string())),
            Err(_) => Err(refusals.failed("the compiler crashed, a bug in dz".to_owned())),
        }
    };
    // The last build's machine code, for the functions an edit did not reach.
    let code = obj.join("dz").join(if optimize { "code-optimized" } else { "code" });
    let last = reusing.map(|_| std::fs::read(&code).unwrap_or_default());
    let built_by = format!("{} {}", crate::fresh::identity(), flags());
    let last = last.as_deref().map(|code| dz_clif::Last { built_by: &built_by, code });
    let mut object = compile(&whole, last)?;
    if let Some(r) = reusing.filter(|r| r.verify) {
        r.say_whose_std();
        eprintln!(
            "note: DZ_INCREMENTAL=verify: {} of {} functions are the last build's code",
            object.again, object.functions
        );
        let again = compile(&lowerer.whole().gathered(None), None)?;
        if (&again.bytes, &again.foreign) != (&object.bytes, &object.foreign) {
            return Err(failed(
                "DZ_INCREMENTAL=verify: compiling only what an edit reached made code a whole \
                 build does not"
                    .to_owned(),
            ));
        }
    }
    let started = timings.lap("cranelift", started);
    // Written while the program is linked. One not written is a slower next build.
    let keeping = object.kept.take().map(|kept| {
        std::thread::spawn(move || {
            let _ = std::fs::create_dir_all(code.parent().unwrap_or(Path::new("")));
            let _ = crate::shared::replace(&code, &kept);
        })
    });
    let program = obj.join("program.o");
    // Not again where it is the same, so that nothing is linked either.
    crate::shared::write(&program, &object.bytes)
        .map_err(|e| failed(format!("cannot write {}: {e}", program.display())))?;
    let runtime = runtime(dir, cc, ws.hot).map_err(failed)?;
    let started = timings.lap("runtime", started);
    let foreign = foreign(analysis, to, &args.compilers, &object, refusals)?;
    let mut objects = vec![program];
    objects.extend(foreign.object.iter().cloned());
    objects.extend(runtime);
    let started = timings.lap("C libraries", started);
    if ws.hot {
        let code = swapped(ws, to, &foreign, objects)?;
        let _ = keeping.map(|k| k.join());
        timings.lap("link", started);
        let (facts, reflects) = (whole.facts.clone(), whole.reflects);
        return Ok(Built {
            exe: code,
            cc: cc.to_owned(),
            libs: foreign.parts,
            store: std::sync::Arc::into_inner(whole).map(|w| w.store()).unwrap_or_default(),
            layout: None,
            facts,
            reflects,
            placements: lowerer.full.into_inner(),
        });
    }
    let mut linked = None;
    if let Some((libraries, cxx)) = &foreign.dlls {
        let made =
            libraries.link(dir, &objects, cxx).map_err(|why| refusals.cannot(&no_dlls(&why)))?;
        linked = Some(made);
    }
    let started = timings.lap("library DLLs", started);
    if cfg!(windows) {
        let used = linked.as_ref().map_or(&[][..], |l| &l.dlls);
        crate::dlls::take_away(dir, bin, used);
        // And those of a build through C.
        crate::dlls::take_away(&dir.with_file_name("c"), bin, used);
    }
    let name = root.name.replace("::", "_");
    let exe = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let _aside = crate::shared::Aside::of(&exe);
    // What has C++ in it is linked by the compiler of that, for its library.
    let driver = if cfg!(windows) { cc } else { &foreign.cxx };
    let mut link = crate::toolchain::command(driver);
    link.arg("-o").arg(&exe).args(&objects);
    if is_tcc(driver) {
        if files.is_some() {
            // Without it TCC leaves out what the object says to a debugger.
            link.arg("-gdwarf");
        }
    } else {
        link.args(fast_linker(driver, dir));
    }
    match &linked {
        Some(linked) => {
            link.arg(&linked.glue).args(&linked.defs);
            // Of the system's libraries, those TCC knows the names in.
            let defs = Path::new(cc).with_file_name("lib");
            let has = |l: &&String| defs.join(format!("{l}.def")).is_file();
            link.args(linked.system.iter().filter(has).map(|l| format!("-l{l}")));
        }
        None => {
            let inputs = ws.link_inputs();
            link.args(&foreign.libraries);
            link.args(crate::toolchain::libraries(cc, &inputs.dirs, &inputs.libs));
            for f in &inputs.frameworks {
                link.args(["-framework", f.as_str()]);
            }
            link.args(&inputs.flags);
        }
    }
    if cfg!(windows) {
        // What `cbuild.rs` links with TCC, for the runtime's own calls.
        link.args(["-luser32", "-lshell32", "-ladvapi32"]);
        if !root.build.console {
            link.arg("-Wl,-subsystem=windows");
        }
    } else {
        link.arg("-lm");
        if !is_tcc(driver) {
            link.arg("-pthread");
        }
    }
    let link = crate::toolchain::fit_line(link, driver, &dir.join("link.rsp"))
        .map_err(|e| failed(format!("cannot write what to link: {e}")))?;
    run(link, "link the program").map_err(failed)?;
    // What the next build looks at to know whether this one still holds.
    let mut libs = foreign.parts;
    // Beside the program, where Windows looks first.
    for dll in linked.iter().flat_map(|l| &l.dlls) {
        let to = bin.join(dll.file_name().unwrap_or_default());
        crate::dlls::place(dll, &to).map_err(|e| {
            failed(format!(
                "cannot write {}: {e}\n  = help: a program still running keeps its libraries \
                 open: close it and build again",
                to.display()
            ))
        })?;
        libs.push(to);
    }
    let _ = keeping.map(|k| k.join());
    let written = ahead.is_some_and(|records| records.written_ahead());
    timings.lap("link", started);
    let (facts, reflects) = (whole.facts.clone(), whole.reflects);
    let whole = std::sync::Arc::into_inner(whole);
    Ok(Built {
        exe,
        cc: cc.to_owned(),
        libs,
        store: whole
            .map(|w| if written { w.lowered_store() } else { w.store() })
            .unwrap_or_default(),
        layout: None,
        facts,
        reflects,
        placements: lowerer.full.into_inner(),
    })
}

/// Links a program whose code can be swapped, as the C backend's is (`hot.rs`): its library.
/// `objects` are the program's, the runtime's `dz_rt.o` and what of the runtime is each version's
/// own, in that order.
fn swapped(
    ws: &dz_project::Workspace,
    Places { dir, place, cc }: Places<'_>,
    foreign: &Foreign,
    mut objects: Vec<PathBuf>,
) -> Result<PathBuf, ExitCode> {
    let of_runtime = objects.len() - 2;
    objects[..=of_runtime].rotate_right(1);
    // The libraries' compiler makes a runtime of its own from these, where it is not TCC.
    for (name, text) in [("dz_rt.h", dz_c::runtime_header()), ("dz_rt.c", dz_c::runtime_source())] {
        crate::shared::write(&dir.join(name), text.as_bytes()).map_err(|e| {
            eprintln!("error: cannot write in {}: {e}", dir.display());
            ExitCode::FAILURE
        })?;
    }
    let made = crate::hot::link(&crate::hot::Link {
        ws,
        cc,
        native_cc: &foreign.cc,
        native_cxx: &foreign.cxx,
        flags: &[],
        objects: &objects,
        lib_objects: &foreign.libraries,
        libraries: foreign.dlls.as_ref().map(|(libraries, _)| libraries),
        c_dir: dir,
        bin_dir: &place.join("bin"),
    })?;
    Ok(made.code)
}

/// The C compiler that compiles what little C there is beside the program, and links it: the bundled TCC on
/// Windows, and elsewhere the system's, by whose rules this backend's code calls C. TCC has its own on
/// Linux: it returns a `{bool, double}` in two integer registers, and passes a packed struct in
/// registers.
fn linker(ws: &dz_project::Workspace, named: Option<&str>) -> String {
    if cfg!(windows) {
        let tcc = crate::toolchain::bundled_tcc();
        return tcc.map(|t| t.to_string_lossy().into_owned()).unwrap_or_default();
    }
    crate::cbuild::named_c_compiler(named, ws)
        .unwrap_or_else(|| crate::cbuild::system_c_compiler(ws))
}

/// `mold` or `lld`, where the driver `cc` links with one.
fn fast_linker(cc: &str, dir: &Path) -> Vec<String> {
    crate::build::fast_linker(cc, crate::build::is_gcc(cc), &[], &crate::cbuild::user_obj_dir(dir))
}

fn no_dlls(why: &str) -> String {
    format!("its libraries cannot be DLLs, as TCC links them: {}", why.trim_end())
}

/// What the program is linked with of the C and C++ libraries it uses.
#[derive(Default)]
struct Foreign {
    /// The C file over their headers, compiled.
    object: Option<PathBuf>,
    /// Their own objects, where TCC compiled them.
    libraries: Vec<PathBuf>,
    /// Or the DLLs to make of them, and the compiler that does.
    dlls: Option<(crate::dlls::Libraries, String)>,
    /// Every object made for them, wherever it went.
    parts: Vec<PathBuf>,
    /// What compiled them, and what links them, which is C++'s where there is any.
    cc: String,
    cxx: String,
}

fn foreign(
    analysis: &crate::build::Analysis,
    Places { dir, place, cc }: Places<'_>,
    compilers: &Compilers<'_>,
    program: &dz_clif::Object,
    refusals: &Refusals,
) -> Result<Foreign, ExitCode> {
    use crate::cbuild::{cxx_of, library_flags, optimisation_flags};
    let ws = analysis.ws.as_ref().expect("lowered, so analysed");
    let res = analysis.resolution.as_ref().expect("lowered, so analysed");
    let failed = |what: String| refusals.failed(what);
    let mut made = Foreign { cc: cc.to_owned(), cxx: cc.to_owned(), ..Foreign::default() };
    let imports = ws.modules().any(|m| m.foreign.is_some());
    if !imports && ws.cpp_libs().is_empty() {
        return Ok(made);
    }
    // MinGW's C runtime may be either of Windows' two, so its DLLs may not share the heap.
    let suits = |c: &String| !is_tcc(c) && !crate::build::is_mingw(c);
    let named = crate::cbuild::named_c_compiler(compilers.cc, ws).filter(suits);
    let asked = crate::cbuild::named_c_compiler(compilers.cc, ws);
    let native = match (named, crate::cbuild::beyond_tcc(ws)) {
        _ if cfg!(not(windows)) => None,
        (Some(named), _) => Some(named),
        (None, None) => None,
        (None, Some(why)) => {
            let system = crate::cbuild::system_c_compiler(ws);
            if !suits(&system) {
                return Err(refusals
                    .cannot(&format!("{why}, which the TCC shipped with dz cannot link here")));
            }
            if let Some(asked) = asked {
                eprintln!("note: `{asked}` cannot make the DLLs TCC links, so `{system}` does");
            }
            Some(system)
        }
    };
    let optimize = crate::cbuild::optimize_of(analysis);
    let native_cc = native.clone().unwrap_or_else(|| cc.to_owned());
    let cxx = match crate::cbuild::may_use_cxx(ws) {
        true => cxx_of(&native_cc, ws, compilers.cxx),
        false => native_cc.clone(),
    };
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    let with = |compiler| {
        let mut opt = library_flags(&optimisation_flags(compiler, optimize), false);
        opt.extend(place_flags(ws.hot, compiler));
        crate::native::Tool { compiler, opt }
    };
    let (c_tool, cpp_tool) = (with(&native_cc), with(&cxx));
    let built = crate::native::build_libraries(ws, &c_tool, &cpp_tool, place, &standard);
    made.libraries = built.map_err(|diags| {
        dz_diag::emit_to_stderr(&analysis.map, &diags);
        crate::failure(&diags)
    })?;
    // The wrappers over C++ are made for the ones the program's object calls.
    let called = [program.imports.join("\n")];
    let wrappers = crate::wrap::build(ws, res, &cxx, place, &cpp_tool.opt, &standard, &called)
        .map_err(&failed)?
        .unwrap_or_default();

    let has_cpp = !wrappers.is_empty() || crate::cbuild::has_cpp_sources(ws);
    made.cxx = if has_cpp { cxx.clone() } else { native_cc.clone() };
    made.cc = native_cc.clone();
    made.parts = made.libraries.clone();
    made.parts.extend(wrappers.iter().map(|(_, object)| object.clone()));

    let mut flags = vec!["-g0".to_owned()];
    if !is_tcc(cc) {
        flags.push("-w".into());
        flags.extend(place_flags(ws.hot, cc));
    }
    if crate::cbuild::has_const_member(ws) {
        // As in `cbuild.rs`: a copy of a struct with a `const` member is no write of it.
        flags.push("-w".into());
    }
    if cfg!(windows) && (native.is_some() || ws.hot) {
        let read = crate::dlls::Libraries::read(&made.libraries, &wrappers, &ws.link_inputs());
        let libraries = read.map_err(|why| refusals.cannot(&no_dlls(&why)))?;
        let (extra, _) = libraries
            .write_header(dir, &crate::cbuild::foreign_variables(ws), native.is_some())
            .map_err(|e| failed(format!("cannot write the header of their variables: {e}")))?;
        flags.extend(extra);
        made.dlls = Some((libraries, cxx));
    }
    if native.is_none() || ws.hot {
        made.libraries.extend(wrappers.into_iter().map(|(_, object)| object));
    }
    if ws.hot {
        flags.push(crate::toolchain::define(cc, "DZ_SWAP"));
    }
    let cpp = ws.cpp_flags(ws.root);
    flags.extend(cpp.include_dirs.iter().map(|d| crate::toolchain::include_dir(cc, d)));
    flags.extend(cpp.defines.iter().map(|d| crate::toolchain::define(cc, d)));
    if let Some(text) = &program.foreign {
        let text = format!("{}{text}", dz_c::prelude(ws));
        let object = over_headers(dir, cc, &flags, &text).map_err(failed)?;
        made.parts.push(object.clone());
        made.object = Some(object);
    }
    Ok(made)
}

/// What C is compiled with to be in a library, as all of a program whose code can be swapped is.
fn place_flags(hot: bool, cc: &str) -> Vec<String> {
    let kind = hot.then_some(dz_project::OutputKind::StaticLib);
    kind.map(|k| crate::library::object_flags(k, cc)).unwrap_or_default()
}

/// Compiles the C file over the program's headers, `text`, where it is not already compiled from
/// the same text by the same command, over headers that have not changed.
fn over_headers(dir: &Path, cc: &str, flags: &[String], text: &str) -> Result<PathBuf, String> {
    use std::hash::{Hash, Hasher};
    let obj = dir.join("obj");
    let bad = |e: std::io::Error| format!("cannot write in {}: {e}", obj.display());
    let (source, object) = (obj.join("foreign.c"), obj.join("foreign.o"));
    let (key_path, depfile) = (obj.join("foreign.key"), obj.join("foreign.d"));
    let mut h = std::hash::DefaultHasher::new();
    let tool = crate::fresh::tool_line(cc);
    (text, dz_c::runtime_header(), cc, tool, flags).hash(&mut h);
    let key = format!("{:016x}", h.finish());
    let lookups = crate::native::Lookups::default();
    if std::fs::read_to_string(&key_path).is_ok_and(|k| k == key)
        && crate::native::up_to_date_in(&object, &lookups)
    {
        return Ok(object);
    }
    let _ = std::fs::remove_file(&key_path);
    std::fs::write(&source, text).map_err(bad)?;
    std::fs::write(obj.join("dz_rt.h"), dz_c::runtime_header()).map_err(bad)?;
    let began = std::time::SystemTime::now();
    let mut c = crate::toolchain::command(cc);
    c.args(flags).args(crate::toolchain::compile_one(cc, &source, &object, Some(&depfile)));
    run(c, "compile the file over the program's C headers")?;
    crate::native::write_stamp(&source, &object, began);
    std::fs::write(&key_path, key).map_err(bad)?;
    Ok(object)
}

fn run(mut command: std::process::Command, what: &str) -> Result<(), String> {
    match command.output() {
        Ok(o) if o.status.success() => Ok(()),
        Ok(o) => Err(format!(
            "the C compiler did not {what}:\n{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )),
        Err(e) => Err(format!("cannot run the C compiler: {e}")),
    }
}

/// The runtime's objects, compiled once for every project (`shared::c_object_dir`): the C
/// backend's `dz_rt.c`, and what this backend asks of a C compiler beside it. `hot` is for a
/// program whose code can be swapped.
fn runtime(dir: &Path, cc: &str, hot: bool) -> Result<Vec<PathBuf>, String> {
    use std::hash::{Hash, Hasher};
    let files = [
        ("dz_rt.h", dz_c::runtime_header()),
        ("dz_rt.c", dz_c::runtime_source()),
        ("dz_clif.c", dz_clif::RUNTIME_C),
    ];
    let mut h = std::hash::DefaultHasher::new();
    let flags = runtime_flags(cc, hot);
    ("cranelift 2", files, cc, crate::fresh::tool_line(cc), &flags).hash(&mut h);
    let shared = crate::shared::c_object_dir(dir, &format!("{:016x}", h.finish()));
    let mut objects = Vec::new();
    for source in ["dz_rt.c", "dz_clif.c"] {
        let object = shared.join(source.replace(".c", ".o"));
        if !object.is_file() {
            let bad = |e: std::io::Error| format!("cannot write in {}: {e}", shared.display());
            std::fs::create_dir_all(&shared).map_err(bad)?;
            for (name, text) in files {
                crate::shared::write(&shared.join(name), text.as_bytes()).map_err(bad)?;
            }
            let temp = crate::shared::temp_of(&object);
            let mut c = crate::toolchain::command(cc);
            c.args(&flags).arg("-c").arg(shared.join(source)).arg("-o").arg(&temp);
            run(c, "compile the runtime")?;
            crate::shared::place(&temp, &object).map_err(bad)?;
        }
        objects.push(object);
    }
    Ok(objects)
}

fn runtime_flags(cc: &str, hot: bool) -> Vec<String> {
    let mut flags = Vec::new();
    if hot {
        flags.push("-DDZ_SWAP".to_owned());
    }
    flags.extend(place_flags(hot, cc));
    if !is_tcc(cc) {
        // As `cbuild.rs` has it, and optimised, as it is compiled once.
        flags.extend(
            [
                "-std=c11",
                "-fno-strict-aliasing",
                "-fno-finite-loops",
                "-ffp-contract=off",
                "-pthread",
                "-w",
                "-O1",
            ]
            .map(str::to_owned),
        );
        if cfg!(target_os = "linux") {
            flags.push("-fstack-clash-protection".into());
        }
    }
    flags
}
