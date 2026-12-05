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

use std::collections::HashSet;

use dz_project::{ModuleId, Optimize};

use crate::native::fnv1a;

pub struct CArgs<'a> {
    pub entry: &'a str,
    pub options: &'a dz_driver::BuildOptions,
    pub cc: Option<&'a str>,
    pub run: bool,
    pub line_directives: bool,
    pub timings: bool,
}

pub fn cmd(args: CArgs<'_>) -> ExitCode {
    let c_dir = crate::project_root(args.entry).join("build").join("c");
    let done = |exe: &Path| {
        if args.run {
            return crate::run_program(exe);
        }
        println!("built {}", exe.display());
        ExitCode::SUCCESS
    };

    // Nothing changed since the last build like this one: say so, with what it warned about,
    // and run what it made, without analysing anything, as the C++ build does (T-0192).
    let key = format!(
        "{}backend c\n",
        crate::fresh::key(args.entry, args.options, args.cc, args.line_directives)
    );
    let started = Instant::now();
    if let Some(found) = crate::fresh::check(&c_dir, &key) {
        eprint!("{}", found.warnings);
        if args.timings {
            let mut timings = dz_driver::Timings::default();
            timings.lap("up to date", started);
            crate::print_timings(&timings);
        }
        return done(&found.exe);
    }

    // What the last build recorded of each module decides which modules this one checks for
    // ownership, instantiates and lowers: the ones an edit can affect (T-0197, T-0349).
    let reuse_mode = crate::reuse::mode();
    let records = reuse_mode.map(|_| crate::reuse::Records::load_c(&c_dir, &key));
    let select =
        |checked: &dz_driver::Checked<'_>| records.as_ref().and_then(|r| r.select(&c_dir, checked));
    // Never freed, as the C++ build's (T-0187).
    let analysis = std::mem::ManuallyDrop::new(crate::analyse_selecting_for_build(
        args.entry,
        args.options,
        None,
        &select,
    ));
    // The ownership warnings of the modules not checked again, as their last build gave them.
    let replayed = match (&records, &analysis.ws) {
        (Some(r), Some(ws)) => r.kept_warnings(ws, analysis.finished.as_ref()),
        _ => String::new(),
    };
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    eprint!("{replayed}");
    if analysis.diags.has_errors() {
        return crate::failure(&analysis.diags);
    }
    let mut timings = analysis.timings.clone();
    let reusing =
        records.as_ref().map(|r| Reusing { records: r, verify: reuse_mode == Some(true) });
    let built = build(
        &analysis,
        &c_dir,
        dz_c::Mode::Program,
        args.options.optimize.unwrap_or(Optimize::Debug),
        args.cc,
        args.line_directives,
        reusing,
        &mut timings,
    );
    if let Ok(b) = &built {
        let started = Instant::now();
        let mut warnings = if analysis.diags.is_empty() {
            String::new()
        } else {
            dz_diag::render_to_string(&analysis.map, &analysis.diags)
        };
        warnings.push_str(&replayed);
        crate::fresh::write_linked(&c_dir, &key, &analysis, &b.cc, &b.exe, &b.libs, &warnings);
        if let Some(r) = &records {
            r.write_c(&analysis, &b.pieces, &b.facts, b.reflects);
        }
        timings.lap("build stamp", started);
    }
    if args.timings {
        crate::print_timings(&timings);
    }
    match built {
        Ok(b) => done(&b.exe),
        Err(code) => code,
    }
}

/// The C files whose text is the same whatever the program (T-0350): `std`'s, and the
/// runtime's in one of two forms, with threads or without. Their objects are compiled once per
/// user and shared (`shared::c_object_dir`).
const SHARED_SOURCES: [&str; 3] = ["std.c", "std.inst.c", "dz_rt.c"];

/// What a compile that succeeded leaves to do: record the key of a project's own object, or
/// move a shared one onto its name.
enum Done {
    Key { path: PathBuf, key: String },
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
    /// for the records (`reuse::Records::write_c`).
    pub pieces: dz_c::Pieces,
    pub facts: Vec<(dz_project::ModuleId, u64)>,
    pub reflects: bool,
}

/// The last build's records, which a build that analysed only some modules lowers the others
/// from; with `verify`, `DZ_INCREMENTAL=verify`, it lowers the whole program too and fails on
/// any file that differs (T-0349).
#[derive(Clone, Copy)]
pub struct Reusing<'a> {
    pub records: &'a crate::reuse::Records,
    pub verify: bool,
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
    cc: Option<&str>,
    line_directives: bool,
    reusing: Option<Reusing<'_>>,
    timings: &mut dz_driver::Timings,
) -> Result<Built, ExitCode> {
    let (Some(ws), Some(res), Some(table), Some(hir), Some(mono)) =
        (&analysis.ws, &analysis.resolution, &analysis.table, &analysis.hir, &analysis.mono)
    else {
        eprintln!("error: analysis did not finish");
        return Err(ExitCode::FAILURE);
    };

    let started = Instant::now();
    let emit =
        |mono: &dz_mono::Mono, lower: Option<&HashSet<ModuleId>>, kept: Option<dz_c::Pieces>| {
            dz_c::emit(
                ws,
                res,
                table,
                hir,
                mono,
                &analysis.map,
                &analysis.files,
                line_directives,
                optimize != Optimize::Debug,
                // Generic instances copied into each file that calls them, as C++ templates are
                // compiled in each: a shipping build's. A release build leaves them in their
                // module's instances file, so an edit compiles only its own code again
                // (`dz_c::copied_body` has the measurements).
                optimize == Optimize::Shipping,
                // Memory is placed as the C++ build places it: unless the root manifest says
                // `regions = false`, or `DZ_REGIONS=0` builds the heap-only program (spec §14.6).
                analysis.placements.as_ref().filter(|_| {
                    ws.module(ws.root).build.regions
                        && !std::env::var_os("DZ_REGIONS").is_some_and(|v| v == "0")
                }),
                mode,
                lower,
                kept,
            )
        };
    // Only the modules analysis finished are lowered, around the others' recorded pieces;
    // a kept module above one whose facts changed is lowered too, instantiated again for it,
    // and a program that reads the type table is lowered whole (T-0349).
    let mut lower: Option<HashSet<ModuleId>> =
        analysis.finished.clone().filter(|_| reusing.is_some());
    let mut again: Option<dz_mono::Mono> = None;
    let mut out = loop {
        let mono = again.as_ref().unwrap_or(mono);
        let (Some(chosen), Some(r)) = (&lower, reusing) else {
            break emit(mono, None, None);
        };
        let Some(store) = r.records.store() else {
            lower = None;
            again = Some(dz_mono::monomorphize_only(res, table, hir, None));
            continue;
        };
        let out = emit(mono, Some(chosen), Some(store));
        if out.reflects {
            lower = None;
            again = Some(dz_mono::monomorphize_only(res, table, hir, None));
            continue;
        }
        let extra = r.records.facts_changed(ws, chosen, &out.facts);
        if extra.is_empty() {
            break out;
        }
        let mut more = chosen.clone();
        more.extend(extra);
        let mut instantiate = more.clone();
        instantiate.insert(ws.prelude);
        again = Some(dz_mono::monomorphize_only(res, table, hir, Some(&instantiate)));
        lower = Some(more);
    };
    if let (Some(r), true) = (reusing, lower.is_some()) {
        if r.verify {
            let whole = emit(&dz_mono::monomorphize_only(res, table, hir, None), None, None);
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
            if !differing.is_empty() {
                eprintln!(
                    "error: DZ_INCREMENTAL=verify: lowering only some modules wrote files a whole build does not: {}",
                    differing.join(", ")
                );
                return Err(ExitCode::FAILURE);
            }
        }
    }
    // `std` is compiled into `dz` and has no files, so its `#line`s name copies in the cache,
    // which a debugger opens on stepping into `List::push` (spec §16.3); a project named by a
    // relative path has its sources named absolutely, so the C is the same however `dz` was
    // run and a debugger started elsewhere finds them. Only the directives change: a panic
    // still says `<std>/collections/list.dz`.
    if line_directives {
        let mut renames = crate::shared::c_std_sources(c_dir);
        if let Ok(cwd) = std::env::current_dir() {
            for file in analysis.map.iter() {
                let name = file.name().replace('\\', "/");
                if !name.starts_with('<') && Path::new(&name).is_relative() {
                    let absolute = cwd.join(file.path()).display().to_string().replace('\\', "/");
                    renames.insert(name, absolute);
                }
            }
        }
        for (_, text) in &mut out.files {
            *text = crate::build::with_embedded_lines(text, &renames);
        }
    }
    let obj_dir = c_dir.join("obj");
    // Not `build/bin`: the C++ build's stamp would take this executable for its own and
    // skip linking, so each backend keeps its program apart.
    let bin_dir = c_dir.join("bin");
    for d in [c_dir, &obj_dir, &bin_dir] {
        if let Err(e) = std::fs::create_dir_all(d) {
            eprintln!("error: cannot create {}: {e}", d.display());
            return Err(ExitCode::FAILURE);
        }
    }
    for (name, text) in &out.files {
        let path = c_dir.join(name);
        let same = std::fs::read_to_string(&path).is_ok_and(|old| old == *text);
        if !same {
            if let Err(e) = std::fs::write(&path, text) {
                eprintln!("error: cannot write {}: {e}", path.display());
                return Err(ExitCode::FAILURE);
            }
        }
    }
    // A module deleted or renamed, or one left with no instances to hold, leaves its files from
    // an earlier build: never compiled or linked again, but taken away with their objects so
    // that `build/c` holds this program's C and nothing else.
    let written: std::collections::HashSet<&str> =
        out.files.iter().map(|(n, _)| n.as_str()).collect();
    for entry in std::fs::read_dir(c_dir).into_iter().flatten().flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        if let Some(stem) = name.strip_suffix(".c").filter(|_| !written.contains(name.as_str())) {
            let _ = std::fs::remove_file(entry.path());
            for ext in ["o", "obj", "key"] {
                let _ = std::fs::remove_file(obj_dir.join(format!("{stem}.{ext}")));
            }
        }
    }
    let started = timings.lap("emit C", started);
    if !out.unsupported.is_empty() {
        eprintln!("error: the C backend does not handle these yet (T-0338):");
        for u in &out.unsupported {
            eprintln!("  - {u}");
        }
        // Most often a C++ class imported with `import cpp`, which C cannot call (D-0145).
        eprintln!(
            "help: `--backend cpp` builds it through C++, which stays until C is the only output (T-0342)"
        );
        return Err(ExitCode::FAILURE);
    }

    let cc = c_compiler(cc, optimize, ws);
    let tcc =
        Path::new(&cc).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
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
        // `/W4`, warning-clean, as the C++ output is under it (invariant 7), with the warnings
        // about a correct program off. C4100, "unreferenced parameter", and C4189, "local
        // variable is initialized but not referenced": what `DZ_UNUSED` says to GCC and
        // clang, which MSVC's C has no way to say; one Dazzle leaves unread has had its
        // DZ0406, and one only the lowering leaves unread is no mistake. C4702, "unreachable
        // code", off for the C++ output's reason (`toolchain.rs`): the trap after a body whose
        // every path returns, and a check the optimiser saw fail.
        for f in ["/nologo", "/std:c11", "/experimental:c11atomics", "/utf-8", "/W4"] {
            flags.push(f.into());
        }
        for w in ["/wd4100", "/wd4189", "/wd4702"] {
            flags.push(w.into());
        }
    } else if !tcc {
        flags.push("-std=c11".into());
        // `-fwrapv` is not needed: signed arithmetic goes through the unsigned type.
        flags.push("-fno-strict-aliasing".into());
        // The generated C compiles warning-clean, as the C++ does under the same flags
        // (invariant 7): a warning in it is the compiler's mistake, shown so it is seen.
        flags.push("-Wall".into());
        flags.push("-Wextra".into());
    }
    let mut opt: Vec<String> = Vec::new();
    match optimize {
        // `cl.exe`'s, as the C++ build's: `/Z7` keeps each object's debug information in it.
        _ if msvc => opt = crate::toolchain::optimisation(&cc, optimize),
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
    if !tcc && !msvc && optimize != Optimize::Debug && crate::build::is_gcc(&cc) {
        for p in ["max-inline-insns-auto=70", "inline-unit-growth=100"] {
            opt.push("--param".into());
            opt.push(p.into());
        }
    }
    flags.extend(opt.iter().cloned());
    // An optimised build is optimised across files too, as the C++ build is (T-0154): each
    // module is a file, and without it a call into `std` is never inlined. The same kind as
    // the C++ build's (`toolchain::lto`): ThinLTO through clang, GCC's own in parallel.
    // Only Dazzle's code: the libraries below stay as their recipes build them. TCC has none.
    let lto = (!tcc && optimize != Optimize::Debug)
        .then(|| crate::toolchain::lto(&cc, optimize, !msvc && crate::build::is_gcc(&cc)));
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

    // The project's own C libraries, by the same recipes as the C++ build's, compiled by
    // the C compiler into `build/c/obj/` (spec §15.1). A C++ source among them fails here:
    // what C output does with C++ is D-0145's open question.
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    let lib_objects = match crate::native::build_libraries(ws, &cc, c_dir, &opt, &standard) {
        Ok(objects) => objects,
        Err(diags) => {
            dz_diag::emit_to_stderr(&analysis.map, &diags);
            return Err(crate::failure(&diags));
        }
    };
    let started = timings.lap("C libraries", started);

    // Each `.c` file compiled at once, each into its object, unless the object is current:
    // its text, the headers' and the command are what built it.
    let header_files: Vec<&(String, String)> =
        out.files.iter().filter(|(n, _)| n.ends_with(".h")).collect();
    let headers: String = header_files.iter().map(|(_, t)| t.as_str()).collect();
    let ext = crate::toolchain::object_ext(&cc);
    // The compiler's file, so an upgraded compiler at the same path compiles `std` again.
    let tool = crate::fresh::tool_line(&cc).unwrap_or_default();
    let compile = |src_path: &Path, obj: &Path, flags: &[String]| {
        let mut c = crate::toolchain::command(&cc);
        c.args(flags);
        if msvc {
            let mut fo = std::ffi::OsString::from("/Fo");
            fo.push(obj);
            c.arg("/c").arg(src_path).arg(fo);
        } else {
            c.arg("-c").arg(src_path).arg("-o").arg(obj);
        }
        c
    };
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
                compile(&dir.join(src), &temp, &flags),
                Done::Shared { temp, obj },
            ));
            continue;
        }
        let obj = obj_dir.join(format!("{stem}.{ext}"));
        let key_path = obj.with_extension("key");
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&text, &headers, &cc, &flags).hash(&mut h);
        let key = format!("{:016x}", h.finish());
        objects.push(obj.clone());
        let current = obj.exists() && std::fs::read_to_string(&key_path).is_ok_and(|k| k == key);
        if current {
            continue;
        }
        jobs.push((
            src.clone(),
            compile(&src_path, &obj, &flags),
            Done::Key { path: key_path, key },
        ));
    }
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
    for h in handles {
        let (src, out, done) = h.join().expect("a compile thread");
        match out {
            // What the compiler said, wherever it said it: `cl.exe` writes to standard output.
            Ok(o) if o.status.success() => {
                match done {
                    Done::Key { path, key } => {
                        let _ = std::fs::write(&path, key);
                    }
                    // Another build may have put the same object there first, and may be
                    // linking it: it is kept, never replaced. GCC's LTO objects differ from
                    // one compile to the next, and `lto1` reading one replaced under the
                    // link stopped with "resolution sub id … not in object file". A hard
                    // link creates the name only if it is not there; a file system without
                    // them renames, which is as safe once the name is checked.
                    Done::Shared { temp, obj } => {
                        let placed = std::fs::hard_link(&temp, &obj).is_ok()
                            || (!obj.is_file() && std::fs::rename(&temp, &obj).is_ok());
                        let _ = std::fs::remove_file(&temp);
                        if !placed && !obj.is_file() {
                            eprintln!("error: cannot write {}", obj.display());
                            failed = true;
                        }
                    }
                }
                let warnings = crate::toolchain::complaints(&cc, &o);
                if !warnings.trim().is_empty() {
                    eprintln!("{}", warnings.trim_end());
                }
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
                eprintln!("error: cannot run `{cc}`: {e}");
                done.discard();
                failed = true;
            }
        }
    }
    let started = timings.lap("C compiler", started);
    if failed {
        return Err(ExitCode::FAILURE);
    }

    let name = ws.module(ws.root).name.replace("::", "_");
    let exe: PathBuf = bin_dir.join(if cfg!(windows) { format!("{name}.exe") } else { name });
    // What the libraries the root reaches link against, a CMake build's included, as the
    // C++ build's link (spec §15.1).
    let inputs = ws.link_inputs();
    if msvc {
        let link =
            msvc_link(&cc, &opt, lto.is_some(), optimize, &objects, &lib_objects, &exe, &inputs);
        let exe = link_with(link, &cc, exe, timings, started)?;
        return Ok(Built {
            exe,
            cc,
            libs: lib_objects,
            pieces: out.pieces,
            facts: out.facts,
            reflects: out.reflects,
        });
    }
    // A library with C++ sources needs the C++ runtime, which only the C++ driver adds: the
    // same compiler's, so its objects and flags still agree.
    let driver = match has_cpp_sources(ws) {
        true => crate::native::cxx_driver_for(&cc).unwrap_or_else(|| cc.clone()),
        false => cc.clone(),
    };
    let mut link = crate::toolchain::command(&driver);
    link.args(&objects).args(&lib_objects).arg("-o").arg(&exe);
    link.args(crate::toolchain::libraries(&cc, &inputs.dirs, &inputs.libs));
    for f in &inputs.frameworks {
        link.args(["-framework", f.as_str()]);
    }
    link.args(&inputs.flags);
    // Windows' C library has its maths in it, and no `m.lib` to name.
    if cfg!(not(windows)) {
        link.arg("-lm");
    } else if tcc {
        // `CommandLineToArgvW`: the runtime's `#pragma comment(lib, "shell32")` asks MSVC's
        // and clang's link for it, and MinGW's links it anyway; TCC reads the pragma only in a
        // compile that also links.
        link.arg("-lshell32");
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
                link.arg(format!("-Wl,/lldltocache:{}", cache.display()));
            }
        }
    }
    // TCC's linker drops the objects' DWARF unless it is asked for it again.
    if matches!(optimize, Optimize::Debug) {
        link.arg(if tcc { "-gdwarf" } else { "-g" });
    }
    link.args(&extra);
    let exe = link_with(link, &driver, exe, timings, started)?;
    Ok(Built {
        exe,
        cc,
        libs: lib_objects,
        pieces: out.pieces,
        facts: out.facts,
        reflects: out.reflects,
    })
}

/// The C compiler: `--cc`, else `DZ_CC`, else for a debug build the TCC shipped with `dz`
/// (T-0347), else the system's ([`system_c_compiler`]). An optimised build never takes TCC
/// unless asked: it barely optimises. Nor does a project with a library TCC cannot build,
/// which says so and builds with the system's compiler.
fn c_compiler(chosen: Option<&str>, optimize: Optimize, ws: &dz_project::Workspace) -> String {
    if let Some(cc) = chosen.map(str::to_owned).or_else(|| std::env::var("DZ_CC").ok()) {
        if !cc.is_empty() {
            return crate::toolchain::resolve(&cc);
        }
    }
    if let (Optimize::Debug, Some(tcc)) = (optimize, crate::toolchain::bundled_tcc()) {
        let Some(why) = beyond_tcc(ws) else {
            return tcc.to_string_lossy().into_owned();
        };
        let cc = system_c_compiler();
        eprintln!("note: {why}, which the TCC shipped with dz cannot build, so `{cc}` builds it");
        return cc;
    }
    system_c_compiler()
}

/// Why the bundled TCC cannot build this project, if it cannot: a library built by its own
/// CMake, one with C++ sources or compiled as Objective-C, or macOS frameworks to link.
fn beyond_tcc(ws: &dz_project::Workspace) -> Option<String> {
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
    if !ws.link_inputs().frameworks.is_empty() {
        return Some("the program links macOS frameworks".to_owned());
    }
    None
}

/// Whether a library the workspace builds has C++ sources (spec §15.1).
fn has_cpp_sources(ws: &dz_project::Workspace) -> bool {
    ws.cpp_libs().into_iter().any(|(_, lib)| {
        lib.sources
            .iter()
            .any(|s| dz_project::source_language(s) == Some(dz_project::SourceLang::Cpp))
    })
}

/// The system's C compiler: the first of `cc`, `clang` and `gcc` that runs, else Visual
/// Studio's `cl.exe` where there is one, as the C++ build looks for its compiler
/// (`build::find_compiler`); `cc` if none is found, so the error names it. Windows rarely has
/// a `cc`. `cl` is found where Visual Studio put it when it is not on the `PATH`.
fn system_c_compiler() -> String {
    ["cc", "clang", "gcc"]
        .into_iter()
        .find(|c| crate::build::version_of(c).is_some())
        .map(str::to_owned)
        .or_else(crate::toolchain::native_compiler)
        .unwrap_or_else(|| "cc".to_owned())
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
fn link_with(
    mut link: Command,
    cc: &str,
    exe: PathBuf,
    timings: &mut dz_driver::Timings,
    started: Instant,
) -> Result<PathBuf, ExitCode> {
    match link.output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            eprintln!("error: linking failed:\n{}", crate::toolchain::complaints(cc, &o));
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
