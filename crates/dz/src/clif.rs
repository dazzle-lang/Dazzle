//! `dz build --backend cranelift` and `dz run --backend cranelift`: the program's machine code
//! from Cranelift (T-0343, `dz_clif`), linked with the runtime by the TCC shipped with `dz`, so
//! no compiler is run on the program and none need be installed.
//!
//! In a `dz` built with the `cranelift` feature alone (D-0221). Apart from `cbuild.rs`'s build
//! in everything: its own folder, `build/clif/`, and no stamps or records of the last build yet.

use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::time::Instant;

use dz_project::Optimize;

use crate::cbuild::CArgs;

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
    let built = build(&analysis, &dir, tcc, &mut timings);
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
    let object = dz_clif::compile(&lowered, optimize).map_err(|r| {
        // What it met first may be a type or a macro of a C header, which says little by itself.
        let own = ws.modules().filter(|m| !m.embedded).find_map(|m| m.cpp_deps.first());
        match own {
            Some(dep) => cannot(&format!("it uses the C library `{}`: {r}", dep.alias)),
            None => cannot(&r.to_string()),
        }
    })?;
    let started = timings.lap("cranelift", started);
    let program = obj.join("program.o");
    std::fs::write(&program, &object.bytes)
        .map_err(|e| failed(format!("cannot write {}: {e}", program.display())))?;
    let runtime = runtime(dir, tcc).map_err(failed)?;
    let started = timings.lap("runtime", started);
    let name = root.name.replace("::", "_");
    let exe = bin.join(format!("{name}{}", std::env::consts::EXE_SUFFIX));
    let _aside = crate::shared::Aside::of(&exe);
    let mut link = crate::toolchain::command(&tcc.to_string_lossy());
    link.arg("-o").arg(&exe).arg(&program).args(&runtime);
    if cfg!(windows) {
        // What `cbuild.rs` links with TCC, for the runtime's own calls.
        link.args(["-luser32", "-lshell32", "-ladvapi32"]);
        if !root.build.console {
            link.arg("-Wl,-subsystem=windows");
        }
    } else {
        link.arg("-lm");
    }
    run(link, "link the program").map_err(failed)?;
    timings.lap("link", started);
    Ok(exe)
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
