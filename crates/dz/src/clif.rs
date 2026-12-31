//! `dz build --backend cranelift` and `dz run --backend cranelift`: the program's machine code
//! from Cranelift (T-0343, `dz_clif`), linked with the runtime by the TCC shipped with `dz`, so
//! no compiler is run on the program and none need be installed.
//!
//! A C library's code is reached through a small C file over its headers (`dz_clif::foreign`),
//! which the same TCC compiles. The library itself is built as the C backend builds it in a debug
//! build: by that TCC, or by the system's compiler into DLLs where TCC cannot (`dlls.rs`).
//!
//! In a `dz` built with the `cranelift` feature alone (D-0221). Apart from `cbuild.rs`'s build
//! in what it makes, in a folder of its own, `build/clif/`. When it is made is that build's: the
//! stamp a build leaves, and the records that let the next lower only what an edit reaches, are
//! the same (`cbuild::cmd_with`, `cbuild::Lowerer`).

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use dz_project::Optimize;

use crate::cbuild::{Backend, Built, CArgs, Compilers, Lowerer, Reusing};

pub fn cmd(args: &CArgs<'_>) -> ExitCode {
    let root = crate::project_root(args.entry);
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
        return cannot(what);
    }
    let Some(tcc) = crate::toolchain::bundled_tcc() else {
        eprintln!(
            "error: `--backend cranelift` links with the TCC shipped with dz, which is not beside \
             this one (`lib/tcc/`)"
        );
        return ExitCode::FAILURE;
    };
    let dir = match args.options.hot {
        true => root.join("build").join("dev").join("clif"),
        false => root.join("build").join("clif"),
    };
    let args = CArgs { line_directives: false, program_args: args.program_args, ..*args };
    let backend = Backend {
        name: format!("cranelift {}", flags()),
        build: &|analysis, dir, reusing, timings| {
            build(analysis, dir, tcc, &args.compilers, reusing, timings)
        },
    };
    crate::cbuild::cmd_with(&args, dir, &backend, false, false)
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

fn build(
    analysis: &crate::build::Analysis,
    dir: &Path,
    tcc: &Path,
    compilers: &Compilers<'_>,
    reusing: Option<Reusing<'_>>,
    timings: &mut dz_driver::Timings,
) -> Result<Built, ExitCode> {
    let Some(ws) = &analysis.ws else {
        eprintln!("error: analysis did not finish");
        return Err(ExitCode::FAILURE);
    };
    let failed = |what: String| {
        eprintln!("error: {what}");
        ExitCode::FAILURE
    };
    let optimized = crate::cbuild::optimize_of(analysis);
    let optimize = optimized != Optimize::Debug;
    let root = ws.module(ws.root);
    let (obj, bin) = (dir.join("obj"), dir.join("bin"));
    for d in [&obj, &bin] {
        std::fs::create_dir_all(d)
            .map_err(|e| failed(format!("cannot create {}: {e}", d.display())))?;
    }
    let started = Instant::now();
    let lowerer = Lowerer::new(analysis, dz_c::Mode::Program, optimized, false, None)?;
    let (whole, _) = lowerer.run(reusing, |lowered, reusing| match reusing {
        Some(r) => r.records.store().map(|earlier| lowered.gathered(Some(earlier))),
        None => Some(lowered.gathered(None)),
    });
    if !whole.diagnostics.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &whole.diagnostics);
        if whole.diagnostics.has_errors() {
            return Err(crate::failure(&whole.diagnostics));
        }
    }
    let started = timings.lap("lower", started);
    let headers: Vec<_> =
        ws.modules().filter_map(|m| m.foreign.as_ref()).map(|f| &*f.header).collect();
    let compile = |whole: &dz_c::Gathered, last: Option<dz_clif::Last<'_>>| {
        dz_clif::compile(&whole.pieces, &whole.program, &headers, optimize, ws.hot, last)
            .map_err(|r| cannot(&r.to_string()))
    };
    // The last build's machine code, for the functions an edit did not reach.
    let code = obj.join("dz").join(if optimize { "code-optimized" } else { "code" });
    let last = reusing.map(|_| std::fs::read(&code).unwrap_or_default());
    let built_by = format!("{} {}", crate::fresh::identity(), flags());
    let last = last.as_deref().map(|code| dz_clif::Last { built_by: &built_by, code });
    let mut object = compile(&whole, last)?;
    if reusing.is_some_and(|r| r.verify) {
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
    let runtime = runtime(dir, tcc, ws.hot).map_err(failed)?;
    let started = timings.lap("runtime", started);
    let foreign = foreign(analysis, dir, tcc, compilers, &object)?;
    let mut objects = vec![program];
    objects.extend(foreign.object.iter().cloned());
    objects.extend(runtime);
    let started = timings.lap("C libraries", started);
    if ws.hot {
        let code = swapped(ws, dir, tcc, &foreign, objects)?;
        let _ = keeping.map(|k| k.join());
        timings.lap("link", started);
        let (facts, reflects) = (whole.facts.clone(), whole.reflects);
        return Ok(Built {
            exe: code,
            cc: tcc.to_string_lossy().into_owned(),
            libs: foreign.parts,
            store: whole.store(),
            layout: None,
            facts,
            reflects,
            placements: lowerer.full.into_inner(),
        });
    }
    let mut linked = None;
    if let Some((libraries, cxx)) = &foreign.dlls {
        let made = libraries.link(dir, &objects, cxx).map_err(|why| cannot(&no_dlls(&why)))?;
        linked = Some(made);
    }
    let started = timings.lap("library DLLs", started);
    if cfg!(windows) {
        let used = linked.as_ref().map_or(&[][..], |l| &l.dlls);
        crate::dlls::take_away(dir, &bin, used);
    }
    let name = root.name.replace("::", "_");
    let exe = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let _aside = crate::shared::Aside::of(&exe);
    let cc = tcc.to_string_lossy();
    let mut link = crate::toolchain::command(&cc);
    link.arg("-o").arg(&exe).args(&objects);
    match &linked {
        Some(linked) => {
            link.arg(&linked.glue).args(&linked.defs);
            // Of the system's libraries, those TCC knows the names in.
            let has = |l: &&String| tcc.with_file_name("lib").join(format!("{l}.def")).is_file();
            link.args(linked.system.iter().filter(has).map(|l| format!("-l{l}")));
        }
        None => {
            let inputs = ws.link_inputs();
            link.args(&foreign.libraries);
            link.args(crate::toolchain::libraries(&cc, &inputs.dirs, &inputs.libs));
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
    }
    let link = crate::toolchain::fit_line(link, &cc, &dir.join("link.rsp"))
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
    timings.lap("link", started);
    let (facts, reflects) = (whole.facts.clone(), whole.reflects);
    Ok(Built {
        exe,
        cc: cc.into_owned(),
        libs,
        store: whole.store(),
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
    dir: &Path,
    tcc: &Path,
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
    let cc = tcc.to_string_lossy();
    let made = crate::hot::link(&crate::hot::Link {
        ws,
        cc: &cc,
        native_cc: &foreign.cc,
        native_cxx: &foreign.cxx,
        flags: &[],
        objects: &objects,
        lib_objects: &foreign.libraries,
        libraries: foreign.dlls.as_ref().map(|(libraries, _)| libraries),
        c_dir: dir,
        bin_dir: &dir.join("bin"),
    })?;
    Ok(made.code)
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
    dir: &Path,
    tcc: &Path,
    compilers: &Compilers<'_>,
    program: &dz_clif::Object,
) -> Result<Foreign, ExitCode> {
    use crate::cbuild::{cxx_of, library_flags, optimisation_flags};
    let ws = analysis.ws.as_ref().expect("lowered, so analysed");
    let res = analysis.resolution.as_ref().expect("lowered, so analysed");
    let failed = |what: String| {
        eprintln!("error: {what}");
        ExitCode::FAILURE
    };
    let cc = tcc.to_string_lossy().into_owned();
    let mut made = Foreign { cc: cc.clone(), cxx: cc.clone(), ..Foreign::default() };
    let imports = ws.modules().any(|m| m.foreign.is_some());
    if !imports && ws.cpp_libs().is_empty() {
        return Ok(made);
    }
    // MinGW's C runtime may be either of Windows' two, so its DLLs may not share the heap.
    let suits = |c: &String| {
        let tcc =
            Path::new(c).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
        !tcc && cfg!(windows) && !crate::build::is_mingw(c)
    };
    let named = crate::cbuild::named_c_compiler(compilers.cc, ws).filter(suits);
    let asked = crate::cbuild::named_c_compiler(compilers.cc, ws);
    let native = match (named, crate::cbuild::beyond_tcc(ws)) {
        (Some(named), _) => Some(named),
        (None, None) => None,
        (None, Some(why)) => {
            let system = crate::cbuild::system_c_compiler(ws);
            if !suits(&system) {
                return Err(cannot(&format!(
                    "{why}, which the TCC shipped with dz cannot link here"
                )));
            }
            if let Some(asked) = asked {
                eprintln!("note: `{asked}` cannot make the DLLs TCC links, so `{system}` does");
            }
            Some(system)
        }
    };
    let optimize = crate::cbuild::optimize_of(analysis);
    let native_cc = native.clone().unwrap_or_else(|| cc.clone());
    let cxx = cxx_of(&native_cc, ws, compilers.cxx);
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    let with = |compiler| {
        let opt = library_flags(&optimisation_flags(compiler, optimize), false);
        crate::native::Tool { compiler, opt }
    };
    let (c_tool, cpp_tool) = (with(&native_cc), with(&cxx));
    let built = crate::native::build_libraries(ws, &c_tool, &cpp_tool, dir, &standard);
    made.libraries = built.map_err(|diags| {
        dz_diag::emit_to_stderr(&analysis.map, &diags);
        crate::failure(&diags)
    })?;
    // The wrappers over C++ are made for the ones the program's object calls.
    let called = [program.imports.join("\n")];
    let wrappers = crate::wrap::build(ws, res, &cxx, dir, &cpp_tool.opt, &standard, &called)
        .map_err(&failed)?
        .unwrap_or_default();

    let has_cpp = !wrappers.is_empty() || crate::cbuild::has_cpp_sources(ws);
    made.cxx = if has_cpp { cxx.clone() } else { native_cc.clone() };
    made.cc = native_cc.clone();
    made.parts = made.libraries.clone();
    made.parts.extend(wrappers.iter().map(|(_, object)| object.clone()));

    let mut flags = vec!["-g0".to_owned()];
    if crate::cbuild::has_const_member(ws) {
        // As in `cbuild.rs`: a copy of a struct with a `const` member is no write of it.
        flags.push("-w".into());
    }
    if native.is_some() || ws.hot {
        let read = crate::dlls::Libraries::read(&made.libraries, &wrappers, &ws.link_inputs());
        let libraries = read.map_err(|why| cannot(&no_dlls(&why)))?;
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
        flags.push(crate::toolchain::define(&cc, "DZ_SWAP"));
    }
    let cpp = ws.cpp_flags(ws.root);
    flags.extend(cpp.include_dirs.iter().map(|d| crate::toolchain::include_dir(&cc, d)));
    flags.extend(cpp.defines.iter().map(|d| crate::toolchain::define(&cc, d)));
    if let Some(text) = &program.foreign {
        let text = format!("{}{text}", dz_c::prelude(ws));
        let object = over_headers(dir, &cc, &flags, &text).map_err(failed)?;
        made.parts.push(object.clone());
        made.object = Some(object);
    }
    Ok(made)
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
            "the TCC shipped with dz did not {what}, a bug in dz:\n{}{}",
            String::from_utf8_lossy(&o.stdout),
            String::from_utf8_lossy(&o.stderr)
        )),
        Err(e) => Err(format!("cannot run TCC: {e}")),
    }
}

/// The runtime's objects, compiled once for every project (`shared::c_object_dir`): the C
/// backend's `dz_rt.c`, and what this backend asks of a C compiler beside it. `hot` is for a
/// program whose code can be swapped.
fn runtime(dir: &Path, tcc: &Path, hot: bool) -> Result<Vec<PathBuf>, String> {
    use std::hash::{Hash, Hasher};
    let files = [
        ("dz_rt.h", dz_c::runtime_header()),
        ("dz_rt.c", dz_c::runtime_source()),
        ("dz_clif.c", dz_clif::RUNTIME_C),
    ];
    let mut h = std::hash::DefaultHasher::new();
    ("cranelift 1", hot).hash(&mut h);
    files.hash(&mut h);
    tcc.hash(&mut h);
    std::fs::metadata(tcc).ok().and_then(|m| m.modified().ok()).hash(&mut h);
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
            let mut c = crate::toolchain::command(&tcc.to_string_lossy());
            c.arg("-c").arg(shared.join(source)).arg("-o").arg(&temp);
            if hot {
                c.arg("-DDZ_SWAP");
            }
            run(c, "compile the runtime")?;
            crate::shared::place(&temp, &object).map_err(bad)?;
        }
        objects.push(object);
    }
    Ok(objects)
}
