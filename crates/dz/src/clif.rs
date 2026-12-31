//! `dz build --backend cranelift` and `dz run --backend cranelift`: the program's machine code
//! from Cranelift (T-0343, `dz_clif`), linked with the runtime by the TCC shipped with `dz`, so
//! no compiler is run on the program and none need be installed.
//!
//! A C library's code is reached through a small C file over its headers (`dz_clif::foreign`),
//! which the same TCC compiles. The library itself is built as the C backend builds it in a debug
//! build: by that TCC, or by the system's compiler into DLLs where TCC cannot (`dlls.rs`).
//!
//! In a `dz` built with the `cranelift` feature alone (D-0221). Apart from `cbuild.rs`'s build
//! in everything: its own folder, `build/clif/`, and no stamps or records of the last build yet.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use dz_project::Optimize;

use crate::cbuild::{CArgs, Compilers};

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
    let dir = root.join("build").join("clif");
    let held = crate::native::TreeLock::of_build(&dir);
    let analysis = std::mem::ManuallyDrop::new(crate::analyse_for_build(
        args.entry,
        args.options,
        crate::cbuild::Compilers { cc: args.compilers.cc, cxx: args.compilers.cxx },
    ));
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    if analysis.diags.has_errors() {
        return crate::failure(&analysis.diags);
    }
    let mut timings = analysis.timings.clone();
    let built = build(&analysis, &dir, tcc, &args.compilers, &mut timings);
    if args.timings {
        crate::print_timings(&timings);
    }
    let exe = match built {
        Ok(exe) => exe,
        Err(code) => return code,
    };
    if let (Some((from, entries)), Some(bin)) =
        (analysis.ws.as_ref().and_then(crate::fresh::carried), exe.parent())
    {
        let record = dir.join("obj").join("files.txt");
        if let Err(e) = crate::files::carry(&from, &entries, bin, &exe, &record) {
            eprintln!("error: {e}");
            return ExitCode::FAILURE;
        }
    }
    drop(held);
    if args.run {
        return crate::run_program(&exe, args.program_args);
    }
    println!("built {}", exe.display());
    ExitCode::SUCCESS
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
    timings: &mut dz_driver::Timings,
) -> Result<PathBuf, ExitCode> {
    let (Some(ws), Some(res), Some(table), Some(hir), Some(mono)) =
        (&analysis.ws, &analysis.resolution, &analysis.table, &analysis.hir, &analysis.mono)
    else {
        eprintln!("error: analysis did not finish");
        return Err(ExitCode::FAILURE);
    };
    let failed = |what: String| {
        eprintln!("error: {what}");
        ExitCode::FAILURE
    };
    let optimize = crate::cbuild::optimize_of(analysis) != Optimize::Debug;
    let root = ws.module(ws.root);
    let (obj, bin) = (dir.join("obj"), dir.join("bin"));
    for d in [&obj, &bin] {
        std::fs::create_dir_all(d)
            .map_err(|e| failed(format!("cannot create {}: {e}", d.display())))?;
    }
    let started = Instant::now();
    let regions = root.build.regions && !std::env::var_os("DZ_REGIONS").is_some_and(|v| v == "0");
    let lowered = dz_c::lower(
        ws,
        res,
        table,
        hir,
        mono,
        &analysis.map,
        &analysis.files,
        false,
        optimize,
        false,
        analysis.placements.as_ref().filter(|_| regions),
        dz_c::Mode::Program,
        None,
        None,
    );
    if !lowered.diagnostics().is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, lowered.diagnostics());
        if lowered.diagnostics().has_errors() {
            return Err(crate::failure(lowered.diagnostics()));
        }
    }
    let started = timings.lap("lower", started);
    let headers: Vec<_> =
        ws.modules().filter_map(|m| m.foreign.as_ref()).map(|f| &*f.header).collect();
    let object =
        dz_clif::compile(&lowered, &headers, optimize).map_err(|r| cannot(&r.to_string()))?;
    let started = timings.lap("cranelift", started);
    let program = obj.join("program.o");
    std::fs::write(&program, &object.bytes)
        .map_err(|e| failed(format!("cannot write {}: {e}", program.display())))?;
    let runtime = runtime(dir, tcc).map_err(failed)?;
    let started = timings.lap("runtime", started);
    let foreign = foreign(analysis, dir, tcc, compilers, &object)?;
    let mut objects = vec![program];
    objects.extend(foreign.object.iter().cloned());
    objects.extend(runtime);
    let started = timings.lap("C libraries", started);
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
    }
    timings.lap("link", started);
    Ok(exe)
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
    let mut made = Foreign::default();
    let imports = ws.modules().any(|m| m.foreign.is_some());
    if !imports && ws.cpp_libs().is_empty() {
        return Ok(made);
    }
    let cc = tcc.to_string_lossy().into_owned();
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

    let mut flags = vec!["-g0".to_owned()];
    if crate::cbuild::has_const_member(ws) {
        // As in `cbuild.rs`: a copy of a struct with a `const` member is no write of it.
        flags.push("-w".into());
    }
    if native.is_some() {
        let read = crate::dlls::Libraries::read(&made.libraries, &wrappers, &ws.link_inputs());
        let libraries = read.map_err(|why| cannot(&no_dlls(&why)))?;
        let (extra, _) =
            libraries
                .write_header(dir, &crate::cbuild::foreign_variables(ws), true)
                .map_err(|e| failed(format!("cannot write the header of their variables: {e}")))?;
        flags.extend(extra);
        made.dlls = Some((libraries, cxx));
    } else {
        made.libraries.extend(wrappers.into_iter().map(|(_, object)| object));
    }
    let cpp = ws.cpp_flags(ws.root);
    flags.extend(cpp.include_dirs.iter().map(|d| crate::toolchain::include_dir(&cc, d)));
    flags.extend(cpp.defines.iter().map(|d| crate::toolchain::define(&cc, d)));
    if let Some(text) = &program.foreign {
        let text = format!("{}{text}", dz_c::prelude(ws));
        made.object = Some(over_headers(dir, &cc, &flags, &text).map_err(failed)?);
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
/// backend's `dz_rt.c`, and what this backend asks of a C compiler beside it.
fn runtime(dir: &Path, tcc: &Path) -> Result<Vec<PathBuf>, String> {
    use std::hash::{Hash, Hasher};
    let files = [
        ("dz_rt.h", dz_c::runtime_header()),
        ("dz_rt.c", dz_c::runtime_source()),
        ("dz_clif.c", dz_clif::RUNTIME_C),
    ];
    let mut h = std::hash::DefaultHasher::new();
    "cranelift 1".hash(&mut h);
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
            run(c, "compile the runtime")?;
            crate::shared::place(&temp, &object).map_err(bad)?;
        }
        objects.push(object);
    }
    Ok(objects)
}
