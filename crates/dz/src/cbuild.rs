//! `dz build --backend c` and `dz run --backend c`: the C backend's prototype build (T-0338).
//!
//! Analysis as for C++, then `dz_c` writes C into `build/c`, a C compiler (`--cc`, or `DZ_CC`,
//! or `cc`) compiles each `.c` file into `build/c/obj`, and links `build/bin/<module>`. An
//! object is reused when its source and flags are what built it, so an edit recompiles only
//! the files whose text changed. Nothing else of the C++ build's machinery is here: no
//! incremental analysis, no shared copy of `std`, no libraries.

use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::time::Instant;

use dz_project::Optimize;

pub struct CArgs<'a> {
    pub entry: &'a str,
    pub options: &'a dz_driver::BuildOptions,
    pub cc: Option<&'a str>,
    pub run: bool,
    pub line_directives: bool,
    pub timings: bool,
}

pub fn cmd(args: CArgs<'_>) -> ExitCode {
    let root = crate::project_root(args.entry).join("build");
    let analysis = crate::analyse_for_build(args.entry, args.options, None);
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    if analysis.diags.has_errors() {
        return crate::failure(&analysis.diags);
    }
    let mut timings = analysis.timings.clone();
    let (Some(ws), Some(res), Some(table), Some(hir), Some(mono)) =
        (&analysis.ws, &analysis.resolution, &analysis.table, &analysis.hir, &analysis.mono)
    else {
        eprintln!("error: analysis did not finish");
        return ExitCode::FAILURE;
    };

    let started = Instant::now();
    let optimize = args.options.optimize.unwrap_or(Optimize::Debug);
    let out = dz_c::emit(
        ws,
        res,
        table,
        hir,
        mono,
        &analysis.map,
        &analysis.files,
        args.line_directives,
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
    );
    let c_dir = root.join("c");
    let obj_dir = c_dir.join("obj");
    // Not `build/bin`: the C++ build's stamp would take this executable for its own and
    // skip linking, so each backend keeps its program apart.
    let bin_dir = c_dir.join("bin");
    for d in [&c_dir, &obj_dir, &bin_dir] {
        if let Err(e) = std::fs::create_dir_all(d) {
            eprintln!("error: cannot create {}: {e}", d.display());
            return ExitCode::FAILURE;
        }
    }
    for (name, text) in &out.files {
        let path = c_dir.join(name);
        let same = std::fs::read_to_string(&path).is_ok_and(|old| old == *text);
        if !same {
            if let Err(e) = std::fs::write(&path, text) {
                eprintln!("error: cannot write {}: {e}", path.display());
                return ExitCode::FAILURE;
            }
        }
    }
    let started = timings.lap("emit C", started);
    if !out.unsupported.is_empty() {
        eprintln!("error: the C backend does not handle these yet (T-0338):");
        for u in &out.unsupported {
            eprintln!("  - {u}");
        }
        return ExitCode::FAILURE;
    }

    let cc = args
        .cc
        .map(str::to_owned)
        .or_else(|| std::env::var("DZ_CC").ok())
        .unwrap_or_else(|| "cc".to_owned());
    let tcc =
        Path::new(&cc).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.contains("tcc"));
    let mut flags: Vec<String> = Vec::new();
    if !tcc {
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
    if !tcc && optimize != Optimize::Debug && crate::build::is_gcc(&cc) {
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
        .then(|| crate::toolchain::lto(&cc, optimize, crate::build::is_gcc(&cc)));
    if let Some(lto) = &lto {
        flags.push(lto.clone());
    }
    // The include directories and defines of everything the root reaches, as the C++
    // build's (spec §15.1): the program's file includes the headers it imports.
    let cpp = ws.cpp_flags(ws.root);
    flags.extend(cpp.include_dirs.iter().map(|dir| crate::toolchain::include_dir(&cc, dir)));
    flags.extend(cpp.defines.iter().map(|define| crate::toolchain::define(&cc, define)));
    if let Ok(extra) = std::env::var("DZ_CFLAGS") {
        flags.extend(extra.split_whitespace().map(str::to_owned));
    }

    // The project's own C libraries, by the same recipes as the C++ build's, compiled by
    // the C compiler into `build/c/obj/` (spec §15.1). A C++ source among them fails here:
    // what C output does with C++ is D-0145's open question.
    let standard = ws.module(ws.root).build.cpp_standard.clone();
    let lib_objects = match crate::native::build_libraries(ws, &cc, &c_dir, &opt, &standard) {
        Ok(objects) => objects,
        Err(diags) => {
            dz_diag::emit_to_stderr(&analysis.map, &diags);
            return crate::failure(&diags);
        }
    };
    let started = timings.lap("C libraries", started);

    // Each `.c` file compiled at once, each into its object, unless the object is current:
    // its text, the headers' and the command are what built it.
    let headers: String =
        out.files.iter().filter(|(n, _)| n.ends_with(".h")).map(|(_, t)| t.as_str()).collect();
    let mut jobs = Vec::new();
    let mut objects = Vec::new();
    for src in &out.sources {
        let src_path = c_dir.join(src);
        let obj = obj_dir.join(format!("{}.o", src.trim_end_matches(".c")));
        let key_path = obj.with_extension("key");
        let text = std::fs::read_to_string(&src_path).unwrap_or_default();
        let mut h = std::collections::hash_map::DefaultHasher::new();
        (&text, &headers, &cc, &flags).hash(&mut h);
        let key = format!("{:016x}", h.finish());
        objects.push(obj.clone());
        let current = obj.exists() && std::fs::read_to_string(&key_path).is_ok_and(|k| k == key);
        if current {
            continue;
        }
        let mut c = Command::new(&cc);
        c.args(&flags).arg("-c").arg(&src_path).arg("-o").arg(&obj);
        jobs.push((src.clone(), c, key_path, key));
    }
    let handles: Vec<_> = jobs
        .into_iter()
        .map(|(src, mut c, key_path, key)| {
            std::thread::spawn(move || {
                let out = c.output();
                (src, out, key_path, key)
            })
        })
        .collect();
    let mut failed = false;
    for h in handles {
        let (src, out, key_path, key) = h.join().expect("a compile thread");
        match out {
            Ok(o) if o.status.success() => {
                let _ = std::fs::write(&key_path, key);
                let warnings = String::from_utf8_lossy(&o.stderr);
                if !warnings.trim().is_empty() {
                    eprint!("{warnings}");
                }
            }
            Ok(o) => {
                eprintln!("error: {cc} failed on {src}:\n{}", String::from_utf8_lossy(&o.stderr));
                failed = true;
            }
            Err(e) => {
                eprintln!("error: cannot run `{cc}`: {e}");
                failed = true;
            }
        }
    }
    let started = timings.lap("C compiler", started);
    if failed {
        if args.timings {
            crate::print_timings(&timings);
        }
        return ExitCode::FAILURE;
    }

    let name = ws.module(ws.root).name.replace("::", "_");
    let exe: PathBuf = bin_dir.join(if cfg!(windows) { format!("{name}.exe") } else { name });
    let mut link = Command::new(&cc);
    link.args(&objects).args(&lib_objects).arg("-o").arg(&exe);
    // What the libraries the root reaches link against, a CMake build's included, as the
    // C++ build's link (spec §15.1).
    let inputs = ws.link_inputs();
    link.args(crate::toolchain::libraries(&cc, &inputs.dirs, &inputs.libs));
    for f in &inputs.frameworks {
        link.args(["-framework", f.as_str()]);
    }
    link.args(&inputs.flags).arg("-lm");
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
    }
    // TCC's linker drops the objects' DWARF unless it is asked for it again.
    if matches!(optimize, Optimize::Debug) {
        link.arg(if tcc { "-gdwarf" } else { "-g" });
    }
    link.args(&extra);
    match link.output() {
        Ok(o) if o.status.success() => {}
        Ok(o) => {
            eprintln!("error: linking failed:\n{}", String::from_utf8_lossy(&o.stderr));
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("error: cannot run `{cc}`: {e}");
            return ExitCode::FAILURE;
        }
    }
    timings.lap("link", started);
    if args.timings {
        crate::print_timings(&timings);
    }
    if args.run {
        return crate::run_program(&exe);
    }
    println!("built {}", exe.display());
    ExitCode::SUCCESS
}
