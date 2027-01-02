//! The `dz` command line driver.
//!
//! `lex`, `parse` and `fmt` exist at M1. The full subcommand set is in spec §17.3.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

#[macro_use]
mod out;

mod agent;
mod api;
mod bind;
mod build;
mod cbuild;
mod check_steps;
mod checked;
#[cfg(all(feature = "cranelift", not(target_family = "wasm")))]
mod clif;
mod dev;
mod dlls;
mod doc;
mod files;
mod fresh;
mod hot;
mod library;
mod lone;
mod native;
mod profile;
mod profile_diff;
mod project;
mod query;
mod reuse;
mod shared;
mod std_pieces;
mod test_values;
mod toolchain;
mod web;
mod words;
mod wrap;

use dz_project::Optimize;
use dz_span::{FileId, SourceMap};

/// The compiler makes and drops small values all the time, and this takes a quarter off a
/// check on Windows, whose own allocator is slow at it (T-0775).
#[cfg(not(target_family = "wasm"))]
#[global_allocator]
static ALLOC: mimalloc::MiMalloc = mimalloc::MiMalloc;

const USAGE: &str = "\
dz — the Dazzle compiler

usage:
    dz new   <path>             create a project there: a manifest, a hello world, a test
    dz new --agent <path>       the same, with the files that tell an agent the language
    dz agent init [path]        add those files to a project, overwriting none
    dz run   [path]             build a project and execute it
    dz run   [path] -- <args>   the same, giving the program `args`
    dz dev   [path] [-- <args>] run it and stay, to put new code in it as it runs, its state kept
                                (`--watch`: at every save)
    dz dev reload [path]        from another terminal: builds, puts the new code in, and prints the
                                errors or what became of it (also `restart`, `status` and `stop`)
    dz build [path]             build a project
    dz c     [path]             generate C only, no compilation
    dz test  [path]             build the project's `#[test]` functions and run them
    dz bench [path]             build the project's `#[bench]` functions and time them
    dz fetch [path]             fetch the dependencies and build their C and C++ libraries
    dz check [path]             load a project and check it without generating code
    dz check --format=json      the same, every diagnostic as JSON on stdout
    dz fix   [path]             apply the fixes the compiler is certain of
    dz fix --dry-run [path]     list them, changing nothing
    dz placements [path]        where each allocation goes: a region or the heap, and why
    dz placements --format=json the same, as JSON on stdout
    dz placements --heap        only what goes on the heap or in a shared region, and why
    dz hir   [path]             check and print the typed tree
    dz lex   <file.dz>          tokenize and print the token stream
    dz parse <file.dz>          parse and print the syntax tree
    dz expand <file.dz>         print the file with every macro invocation expanded
    dz fmt   [<file.dz>...]     format in place; a folder is the project in it, and none
                                the one here
    dz fmt --check [<file.dz>...] report which files are not formatted (exit 1 if any)
    dz fmt --stdout <file.dz>   print the formatted source without writing
    dz explain <code>...        what a diagnostic means, with a wrong and a right program
    dz explain                  every diagnostic code, one line each
    dz profile <file.json>      a `--profile` run's report, as text
    dz profile diff <a> <b>     what got slower, bigger or more frequent from one to the other
    dz bind  <key>              a first draft of a binding for a C library the project imports
    dz api   [name]             the signatures and comments of std, the dependencies
                                and the project; `dz api search <words>` finds one
    dz query <name>             where a name is declared and what it is; `references`
                                lists its uses, `outline <file>` a file's declarations,
                                `uses` the files, threads, C code and libraries it touches
    dz rename <name> <new>      rename it everywhere, checked first (`--dry-run`)
    dz doc   [§N | words]       the primer, the specification and the decisions
    dz doc search <words>       the sections and examples that say them
    dz examples [show <name>]   the example programs, to read and copy
    dz lsp                      run the language server on stdin/stdout
    dz --version
    dz --help

`path` is a dazzle.toml or a directory containing one; it defaults to the current
directory. `run` and `check` also take one source file that is in no project: it is
built in your cache folder, with nothing written beside it. `expand` finds the project the file belongs to by looking for the
nearest dazzle.toml above it, since a macro may come from a dependency.

`test` and `bench` exit 1 when the project does not build and 2 when a test fails.
With `--format=json` they print one document: `tests` (or `benchmarks`), `passed` and
`failed`, or the diagnostics as `check --format=json` gives them.

`test` and `bench` take a filter: `dz test . name` runs only the ones whose name
contains `name`. Both are functions written beside the code they cover — a
`#[test]` passes by returning and fails by panicking, a `#[bench]` is timed over
as many iterations as it takes to measure — and a normal build leaves both out.
A test with parameters, `fn damage(mut player: Player, amount: u32)`, is run with
many values of each, and the smallest it fails with are printed. They are the same
every time; `dz test --seed N` gives others.
`bench` builds `--release` unless told otherwise, since timing `-O0` measures
nothing anyone ships.

`run`, `build`, `c`, `test` and `bench` take a build mode, which overrides the
manifest's `[build] optimize` for that one command:

    --debug                     not optimised, for a debugger  (the default)
    --release                   -O2, link-time optimised: ThinLTO with clang
    --shipping                  -O3 -DNDEBUG, full link-time optimisation

Link-time optimisation inlines across modules; a toolchain whose linker cannot
do it builds without it and says so.

and build flags, which `#if` reads (spec §12.10):

    --flag NAME                 turn on the package's flag NAME
    --flag engine::NAME         turn on a dependency's flag
    --track-memory              record every allocation; report leaks and bad frees
    --profile                   time every function; the report is written at exit,
                                to build/profile/ (`dz profile` reads it again), with
                                a trace beside it for https://ui.perfetto.dev
    --log LEVEL                 the least the program's log says: `debug`, `info` (without
                                this), `warn` or `error`. A call below it is not built

`check`, `c`, `build` and `run` take a target, the machine the program is for,
which `#if` reads too: `OS_WEB` and `POINTER_32` for the web. Without one, the
manifest's `[build] target`, else this machine (spec §12.10):

    --target web                a browser: `build` makes build/web/index.html through
                                Emscripten's `emcc`, `run` serves it on localhost
    --target <this machine>     `linux`, `windows` or `macos`, over the manifest

The generated C carries a `#line` before each statement, so a debugger, a
profiler and any C error point at the `.dz` source. To read or debug the C
itself instead:

    --no-line-directives        leave them out

and, as `check` does, `--timings`, which prints how long each phase took on
standard error: reading the manifests, importing C headers, each of Dazzle's own
phases, emitting the C, and the C compiler.

A debug build that names no C compiler is made by Cranelift, which is part of
`dz`. A release, `dz c` and what Cranelift does not do yet go through C:

    --backend c                 a debug build through C too

The C compiler is `--cc <compiler>`, else `DZ_CC`, else the manifest's
`[build] cc`, else, for a debug build, the TCC shipped with `dz`, else the first
of cc, clang and gcc, then MSVC on Windows (`--cc cl`). `DZ_CFLAGS` in the environment adds flags to the command that
compiles the generated code and links the program, after `dz`'s own: for example
`DZ_CFLAGS=\"-fsanitize=address,undefined -g\"`. `DZ_LDFLAGS` adds flags to the
link alone. Vendored libraries get neither.

A C++ compiler builds the C wrappers over an imported C++ header and a library's
C++ sources, and links a program that has them: `--cxx <compiler>`, else
`DZ_CXX`, else the manifest's `[build] cxx`, else the C compiler's own C++ driver
(clang++ for clang), else the first of clang++, g++ and c++.";

/// What ends an error about how `dz` was called. The usage itself is a hundred lines, which
/// put the error off the screen (T-0870).
const HELP: &str = "  = help: `dz --help` lists every command and option";

/// The stack every command runs on, the language server's included (T-0270). Each phase
/// walks an expression by recursion, and a debug build's frames are large: on Windows'
/// 1 MiB main thread a chain of twenty additions overflowed it, which killed the editor's
/// analysis along with the process. This is address space reserved, not memory used: the
/// operating system commits a page only once something touches it.
const STACK: usize = 256 << 20;

fn main() -> ExitCode {
    let ran = std::thread::Builder::new().name("dz".to_owned()).stack_size(STACK).spawn(dz_main);
    match ran {
        // A panic has already printed its message; 101 is the code Rust gives one on `main`.
        Ok(thread) => thread.join().unwrap_or(ExitCode::from(101)),
        // No thread to be had: run here, on whatever stack `main` has.
        Err(_) => dz_main(),
    }
}

fn dz_main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    // A command that analyses the program once and exits hands the checked standard library
    // to that analysis rather than copying it out of a cache no later analysis will read:
    // 8 of the ~45 ms `dz check` spent on `std` (T-0025). `fix` and `rename` analyse again
    // after their edit, and the server for as long as it runs, so they keep it.
    if matches!(
        args.first().map(String::as_str),
        Some("check" | "placements" | "hir" | "steps" | "test" | "bench" | "api" | "query")
    ) {
        dz_driver::analyse_once();
    }
    // These make no C++, so memory is placed only where something reads it.
    if matches!(
        args.first().map(String::as_str),
        Some("check" | "placements" | "hir" | "steps" | "api" | "query")
    ) {
        dz_driver::generates_no_code();
    }
    // `dz <command> --help` is that command's part of the usage, on standard output, and
    // success, as every other tool takes it (T-0416). `api`, `query` and `rename` print
    // their own, longer usage.
    if let [command, rest @ ..] = args.as_slice() {
        let own_usage = matches!(command.as_str(), "api" | "query" | "rename");
        if !own_usage && rest.iter().any(|a| a == "--help" || a == "-h") {
            if let Some(help) = command_help(command) {
                println!("{help}");
                return ExitCode::SUCCESS;
            }
        }
    }
    match args.first().map(String::as_str) {
        Some("check") if args.iter().any(|a| a.starts_with("--steps")) => {
            let std = args.iter().any(|a| a == "--steps=std");
            let states = args.iter().find_map(|a| a.strip_prefix("--steps=states:"));
            let states = states.map(str::to_owned);
            let rest: Vec<String> =
                args.into_iter().filter(|a| !a.starts_with("--steps")).collect();
            match build_args(&rest) {
                Ok(b) => {
                    check_steps::cmd(&b.path, &b.options, b.compilers(), std, states.as_deref())
                }
                Err(code) => code,
            }
        }
        Some("check") => match build_args(&args).and_then(one_file) {
            Ok(b) if b.json => cmd_check_json(&b.path, &b.options, b.compilers()),
            Ok(b) => cmd_check(&b.path, &b.options, b.compilers(), b.timings),
            Err(code) => code,
        },
        Some("fix") => match build_args(&args) {
            Ok(b) => cmd_fix(&b.path, &b.options, b.compilers(), b.dry_run),
            Err(code) => code,
        },
        Some("placements") => match build_args(&args) {
            Ok(b) => cmd_placements(&b.path, &b.options, b.compilers(), b.json, b.heap),
            Err(code) => code,
        },
        // Not in the usage: it shows what the compiler makes of a body, for whoever works on it.
        Some("steps") => match build_args(&args).and_then(one_file) {
            Ok(b) => cmd_steps(&b.path, &b.options, b.compilers(), b.function.as_deref()),
            Err(code) => code,
        },
        Some("hir") => match build_args(&args) {
            Ok(b) => cmd_hir(&b.path, &b.options, b.compilers()),
            Err(code) => code,
        },
        Some("c") => with_mode(&args, Stage::C),
        Some("cpp") => {
            eprintln!("error: `dz cpp` is gone: Dazzle's output is C (D-0145); `dz c` writes it");
            ExitCode::FAILURE
        }
        Some("fetch") => match build_args(&args) {
            Ok(b) => cmd_fetch(&b),
            Err(code) => code,
        },
        Some("build") => with_mode(&args, Stage::Build),
        Some("run") => with_mode(&args, Stage::Run),
        Some("dev") => dev::command(&args[1..]),
        Some("test") => cmd_harness(&args, dz_c::Mode::Tests),
        Some("bench") => cmd_harness(&args, dz_c::Mode::Benches),
        Some("lex") => with_file(&args, cmd_lex),
        Some("parse") => with_file(&args, cmd_parse),
        Some("expand") => with_file(&args, cmd_expand),
        Some("fmt") => cmd_fmt(&args[1..]),
        Some("lsp") => cmd_lsp(),
        Some("explain") => cmd_explain(&args[1..]),
        Some("profile") => profile::command(&args[1..]),
        Some("new") => cmd_new(&args[1..]),
        Some("api") => api::api(&args[1..]),
        Some("bind") => bind::bind(&args[1..]),
        Some("query") => query::query(&args[1..]),
        Some("rename") => query::rename(&args[1..]),
        Some("doc") => doc::doc(&args[1..]),
        Some("examples") => doc::examples_command(&args[1..]),
        Some("agent") => cmd_agent(&args[1..]),
        Some("--version" | "-V") => {
            // A release build is named by its tag (`0.5.0`), set by the release workflow,
            // so a bug report says which build it came from. Any other is the crate's version,
            // the next release's with `-dev`, and the commit it was built from and its day,
            // which `build.rs` asks git for: `0.6.0-dev+2511047 (2026-12-26)`.
            let version = option_env!("DZ_RELEASE").unwrap_or(env!("CARGO_PKG_VERSION"));
            let built = option_env!("DZ_COMMIT").zip(option_env!("DZ_COMMIT_DATE"));
            match (option_env!("DZ_RELEASE"), built) {
                (None, Some((commit, date))) => println!("dz {version}+{commit} ({date})"),
                _ => println!("dz {version}"),
            }
            ExitCode::SUCCESS
        }
        Some("--help" | "-h") | None => {
            println!("{USAGE}");
            ExitCode::SUCCESS
        }
        Some(other) => {
            eprintln!("error: unknown subcommand `{other}`\n{HELP}");
            ExitCode::FAILURE
        }
    }
}

/// `command`'s lines of [`USAGE`], each with the lines that continue it, or `None` for a
/// word that is no command. Taken from the one usage text so the two cannot disagree.
fn command_help(command: &str) -> Option<String> {
    let mut lines = Vec::new();
    let mut taking = false;
    for line in USAGE.lines().skip_while(|l| *l != "usage:").skip(1) {
        if line.is_empty() {
            break;
        }
        let mut words = line.split_whitespace();
        if words.next() == Some("dz") {
            taking = words.next() == Some(command);
        }
        if taking {
            lines.push(line);
        }
    }
    if lines.is_empty() {
        return None;
    }
    let mut help = format!("usage:\n{}", lines.join("\n"));
    let builds =
        ["run", "build", "c", "test", "bench", "check", "fix", "placements", "hir", "fetch"];
    if builds.contains(&command) {
        help.push_str(
            "\n\n`dz --help` has the rest: the build modes (`--release`), the build flags \
             (`--flag`) and how the C compiler is chosen (`--cc`).",
        );
    }
    Some(help)
}

fn with_file(args: &[String], f: impl Fn(&str) -> ExitCode) -> ExitCode {
    match args.get(1) {
        Some(path) => f(path),
        None => {
            eprintln!("error: `dz {}` needs a file\n{HELP}", args[0]);
            ExitCode::FAILURE
        }
    }
}

/// Read a file into a fresh [`SourceMap`], reporting encoding problems.
fn load(path: &str) -> Option<(SourceMap, FileId)> {
    let bytes = match std::fs::read(path) {
        Ok(b) => b,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return None;
        }
    };
    let mut map = SourceMap::new();
    match map.add_bytes(path, &bytes) {
        Ok(id) => Some((map, id)),
        Err(e) => {
            eprintln!("error[{}]: {e}", dz_diag::codes::BAD_ENCODING);
            None
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Stage {
    C,
    Build,
    Run,
}

/// The directory a project's `build/` should live in.
fn project_root(entry: &str) -> std::path::PathBuf {
    let p = Path::new(entry);
    if p.is_dir() {
        p.to_path_buf()
    } else {
        p.parent().unwrap_or(Path::new(".")).to_path_buf()
    }
}

/// Print the typed tree the checker built (spec §17.1). A development aid: it is how you
/// see what the compiler actually concluded, rather than inferring it from the C++.
fn cmd_hir(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
) -> ExitCode {
    let analysis = analyse_for_build(entry, options, compilers);
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    if analysis.diags.has_errors() {
        return failure(&analysis.diags);
    }
    match (&analysis.hir, &analysis.resolution) {
        (Some(hir), Some(res)) => {
            print!("{}", dz_hir::dump::dump(hir, &dz_check::Names { res }));
            ExitCode::SUCCESS
        }
        _ => ExitCode::FAILURE,
    }
}

fn cmd_check(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    show_timings: bool,
) -> ExitCode {
    // Never freed: the process exits next, and freeing every tree and type one at a time
    // was a twentieth of a `dz check` of a small program (T-0025).
    let analysis = std::mem::ManuallyDrop::new(analyse_for_build(entry, options, compilers));
    if show_timings {
        print_timings(&analysis.timings);
    }
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    if analysis.diags.has_errors() {
        return failure(&analysis.diags);
    }
    let modules = analysis.ws.as_ref().map(|w| w.len()).unwrap_or(0);
    let files: usize = analysis.files.values().map(Vec::len).sum();
    println!(
        "checked {modules} module{}, {files} file{}",
        if modules == 1 { "" } else { "s" },
        if files == 1 { "" } else { "s" }
    );
    ExitCode::SUCCESS
}

/// `dz fetch`: what a first build of this mode does before it reads a line of Dazzle, and
/// nothing else (T-0418): every git source fetched at the commit `dazzle.lock` pins, every
/// library with a CMake build configured, built and installed, and every one built from its
/// recipe's sources compiled, by the compilers the build would use. A build or check that
/// follows finds it all up to date; one that runs first still does it itself, so a fresh
/// checkout builds with one command. Its point is doing the slow part up front, or in the
/// background: SDL's first CMake build takes minutes.
fn cmd_fetch(b: &BuildArgs) -> ExitCode {
    // A web build's libraries are compiled by `emcc` (T-0501).
    if dz_project::build_target(Path::new(&b.path), b.options.target) == dz_project::Target::Web
        && b.compilers().cc.is_none()
        && web::find_emcc().is_none()
    {
        eprintln!("{}", web::NO_EMCC);
        return ExitCode::FAILURE;
    }
    native::FETCHING.store(true, std::sync::atomic::Ordering::Relaxed);
    let compilers = b.compilers();
    let mut map = SourceMap::new();
    let mut diags = dz_diag::Diagnostics::new();
    let loaded = dz_project::load_for(
        Path::new(&b.path),
        &mut map,
        &mut diags,
        b.options.optimize,
        b.options.target,
        true,
        &mut |ws, diags| native::build_cmake_libraries(ws, compilers, diags),
    );
    if let Some(ws) = &loaded {
        let this = dz_project::compat::Version::this();
        dz_project::compat::note_older_modules(ws, &map, this, &mut diags);
    }
    let ws = match loaded {
        Some(ws) if !diags.has_errors() => ws,
        _ => {
            dz_diag::emit_to_stderr(&map, &diags);
            return failure(&diags);
        }
    };
    if !diags.is_empty() {
        dz_diag::emit_to_stderr(&map, &diags);
    }
    let optimize = ws.module(ws.root).build.optimize;
    let c_dir = project_root(&b.path).join("build").join("c");
    let _held = native::TreeLock::of_build(&c_dir);
    if let Err(lib_diags) = cbuild::build_libraries_for(&ws, &c_dir, optimize, compilers) {
        dz_diag::emit_to_stderr(&map, &lib_diags);
        return failure(&lib_diags);
    }
    let libs =
        ws.cpp_libs().iter().filter(|(_, l)| l.cmake.is_some() || !l.sources.is_empty()).count();
    println!(
        "fetched: {libs} librar{} built for a {} build",
        if libs == 1 { "y" } else { "ies" },
        match optimize {
            Optimize::Debug => "debug",
            Optimize::Release => "release",
            Optimize::Shipping => "shipping",
        }
    );
    ExitCode::SUCCESS
}

/// `dz check --format=json`: every diagnostic, warnings included, as one JSON document on
/// stdout and nothing else there — the shape is `dz_diag::render_json`'s. The exit code is
/// still the verdict: failure when there is an error.
fn cmd_check_json(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
) -> ExitCode {
    let analysis = analyse_for_build(entry, options, compilers);
    print!("{}", dz_diag::render_json(&analysis.map, &analysis.diags));
    if analysis.diags.has_errors() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `dz fix`: apply every certain fix the diagnostics carry, then report what is left.
///
/// Only a fix marked certain is applied — a suggestion such as "did you mean `count`?" is a
/// guess, and `dz fix` runs unattended (see `dz_diag::Fix`). Edits are byte ranges in the
/// file as it is on disk (invariant 2), applied last first so earlier offsets stay true;
/// one that overlaps an edit already taken waits for the next run, as does anything a fix
/// uncovers, since fixing one mistake can let a later phase see the next.
fn cmd_fix(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    dry_run: bool,
) -> ExitCode {
    // A fix can uncover the next mistake: a `kills` clause written on a function is then
    // missing from each of its callers, one call further up every pass. So the passes are
    // run until one has nothing to apply, which a chain of calls six deep used to leave to
    // six runs by hand (T-0308). The bound is for a fix that would undo another.
    let mut total = 0;
    let mut last = FixPass::default();
    let mut written = Written::default();
    for _ in 0..FIX_PASSES {
        last = fix_pass(entry, options, compilers, dry_run, &mut written);
        total += last.applied;
        if dry_run || last.applied == 0 || last.failed {
            break;
        }
    }
    println!(
        "{} {total} fix{}; {} diagnostic{} not fixed{}",
        if dry_run { "would apply" } else { "applied" },
        if total == 1 { "" } else { "es" },
        last.left,
        if last.left == 1 { "" } else { "s" },
        if last.applied > 0 && !dry_run && !last.failed {
            " — run `dz fix` again: there was more to fix than its passes reached"
        } else {
            ""
        }
    );
    // What is left is the reader's to do, so it is said, as `dz check` says it.
    if let Some((map, left)) = &last.rest {
        dz_diag::emit_to_stderr(map, left);
    }
    if last.failed || (last.left > 0 && last.errors) {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// How many times `dz fix` analyses a project before it stops.
const FIX_PASSES: usize = 32;

/// What one pass of `dz fix` did: the fixes it applied, the diagnostics it left, whether
/// any of those is an error, and whether a file could not be written.
#[derive(Default)]
struct FixPass {
    applied: usize,
    left: usize,
    errors: bool,
    failed: bool,
    /// The diagnostics no fix was applied for, and the text they are of.
    rest: Option<(SourceMap, dz_diag::Diagnostics)>,
}

/// The text `dz fix` has inserted in this run, as byte ranges in each file as it now is on
/// disk. A suggestion that revises a fix (`dz_diag::Fix::revises_fix`) is applied only
/// where every edit lands inside one: a `kills` clause `dz fix` wrote as `kills self` and a
/// caller turns out to need narrower is `dz fix`'s to write again, and one its author wrote
/// is a promise it leaves alone (D-0142).
#[derive(Default)]
struct Written {
    ranges: std::collections::HashMap<PathBuf, Vec<(usize, usize)>>,
}

impl Written {
    fn holds(&self, path: &Path, span: dz_span::Span) -> bool {
        let (start, end) = (span.start as usize, span.end as usize);
        self.ranges
            .get(path)
            .is_some_and(|ranges| ranges.iter().any(|(a, b)| *a <= start && end <= *b))
    }

    /// Follow one edit to `path`, of `start..end` to `len` bytes of new text. Edits are
    /// given last first, so every range after one has already been through its own.
    fn follow(&mut self, path: &Path, start: usize, end: usize, len: usize) {
        let ranges = self.ranges.entry(path.to_owned()).or_default();
        let mut inside = false;
        ranges.retain_mut(|(a, b)| {
            if *a <= start && end <= *b && (start < end || *a < start && start < *b) {
                // Inside text that is `dz fix`'s own: still its own, at its new length.
                *b = *b + len - (end - start);
                inside = true;
                true
            } else if end <= *a {
                *a = *a + len - (end - start);
                *b = *b + len - (end - start);
                true
            } else {
                // Before the edit it stays put; half over it, it is no longer known.
                *b <= start
            }
        });
        // Text put where there was none is `dz fix`'s own. What it wrote over was not.
        if start == end && !inside {
            ranges.push((start, start + len));
        }
    }
}

/// Whether a fix would change its files. One that writes what is there already leaves the same
/// error for the next pass, so it is not a fix, and the error is the reader's (T-1374).
fn changes_anything(map: &SourceMap, fix: &dz_diag::Fix) -> bool {
    fix.edits.iter().any(|e| {
        let there = map.try_get(e.file).and_then(|f| f.text().get(e.span.range()));
        there != Some(e.text.as_str())
    })
}

/// One analysis, and every certain fix it offers applied.
fn fix_pass(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    dry_run: bool,
    written: &mut Written,
) -> FixPass {
    let analysis = analyse_for_build(entry, options, compilers);
    let map = &analysis.map;
    let mut by_file: std::collections::BTreeMap<FileId, Vec<&dz_diag::Edit>> =
        std::collections::BTreeMap::new();
    let mut applied: Vec<(&dz_diag::Diagnostic, &dz_diag::Fix)> = Vec::new();
    let mut left = dz_diag::Diagnostics::new();
    // A file that cannot be written is found before anything is: a fix that edits it is not
    // applied, there or anywhere else.
    let mut closed: std::collections::BTreeMap<FileId, String> = std::collections::BTreeMap::new();
    let mut open: std::collections::BTreeSet<FileId> = std::collections::BTreeSet::new();
    let mut can_write = |file: FileId| {
        if open.contains(&file) || closed.contains_key(&file) {
            return open.contains(&file);
        }
        match std::fs::OpenOptions::new().write(true).open(map.get(file).path()) {
            Ok(_) => open.insert(file),
            Err(e) => {
                closed.insert(file, e.to_string());
                false
            }
        }
    };
    for d in analysis.diags.iter() {
        let own = |f: &dz_diag::Fix| {
            f.revises_fix
                && f.edits.iter().all(|e| {
                    map.try_get(e.file).is_some_and(|file| written.holds(file.path(), e.span))
                })
        };
        let ready = |f: &&dz_diag::Fix| (f.certain || own(f)) && changes_anything(map, f);
        let Some(fix) = d.fix.as_ref().filter(ready) else {
            left.push(d.clone());
            continue;
        };
        // A fix whose edits cannot all be taken is not taken at all: half a fix is a
        // different program.
        let clashes = fix.edits.iter().any(|e| {
            by_file.get(&e.file).is_some_and(|taken| {
                taken.iter().any(|t| {
                    e.span.start < t.span.end.max(t.span.start + 1)
                        && t.span.start < e.span.end.max(e.span.start + 1)
                })
            })
        });
        // Only a file that is the project's own, on disk: never the standard library's
        // sources, which the compiler carries, nor a fetched library's, which are read-only
        // and known by their commit (T-0782).
        let ours = |path: &Path| path.is_file() && !dz_project::fetch::is_pinned_checkout(path);
        let ours = fix.edits.iter().all(|e| map.try_get(e.file).is_some_and(|f| ours(f.path())));
        if clashes || !ours || !fix.edits.iter().all(|e| can_write(e.file)) {
            left.push(d.clone());
            continue;
        }
        for e in &fix.edits {
            by_file.entry(e.file).or_default().push(e);
        }
        applied.push((d, fix));
    }

    for (file, why) in &closed {
        eprintln!("error: cannot write {}: {why}", map.get(*file).path().display());
    }
    for (d, fix) in &applied {
        let at = d
            .primary_span()
            .and_then(|(f, s)| map.try_get(f).map(|file| (file, file.location(s.start as usize))))
            .map(|(file, loc)| {
                format!("{}:{}:{}", file.name().replace('\\', "/"), loc.line, loc.column)
            })
            .unwrap_or_default();
        let code = d.code.unwrap_or("");
        let would = if dry_run { "would " } else { "" };
        println!("{at}: {code} {would}{}", fix.title);
    }

    let mut failed = !closed.is_empty();
    if !dry_run {
        for (file, mut edits) in by_file {
            let source = map.get(file);
            let mut text = source.text().to_owned();
            edits.sort_by_key(|e| std::cmp::Reverse((e.span.start, e.span.end)));
            for e in edits {
                let new = with_the_files_line_ends(&e.text, source.text());
                text.replace_range(e.span.range(), &new);
                written.follow(
                    source.path(),
                    e.span.start as usize,
                    e.span.end as usize,
                    new.len(),
                );
            }
            if let Err(e) = std::fs::write(source.path(), text) {
                eprintln!("error: cannot write {}: {e}", source.path().display());
                failed = true;
            }
        }
    }

    let applied = applied.len();
    // A fix applied is a diagnostic gone. A note is about the others, and nothing to fix.
    let count = left.iter().filter(|d| d.severity != dz_diag::Severity::Note).count();
    let errors = left.has_errors();
    FixPass { applied, left: count, errors, failed, rest: Some((analysis.map, left)) }
}

/// A fix's text with the line ends of the file it goes into, whose own may be `\r\n`.
fn with_the_files_line_ends<'a>(new: &'a str, file: &str) -> std::borrow::Cow<'a, str> {
    let ends = file.find('\n').is_some_and(|at| file[..at].ends_with('\r'));
    if !ends || !new.contains('\n') {
        return new.into();
    }
    new.replace("\r\n", "\n").replace('\n', "\r\n").into()
}

/// `dz steps`: each body of the project as the graph of simple instructions the reference
/// checker reads (T-1390), and what its own checks say of it. With `function`, only those of
/// that name, `add` or `World::step`, `std`'s among them.
fn cmd_steps(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    function: Option<&str>,
) -> ExitCode {
    use dz_flow::steps;
    let analysis = analyse_for_build(entry, options, compilers);
    let errors = analysis.diags.has_errors();
    if errors {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    let (Some(hir), Some(table), Some(res)) =
        (&analysis.hir, &analysis.table, &analysis.resolution)
    else {
        return failure(&analysis.diags);
    };
    let own = |b: &dz_hir::Body| analysis.map.try_get(b.file).is_some_and(|f| f.path().is_file());
    let mut wrong = false;
    for (_, body) in hir.bodies() {
        let name = steps::print::owner_name(&body.owner, table, res);
        let wanted = match function {
            Some(f) => name == f || name.rsplit("::").next() == Some(f),
            None => own(body),
        };
        if !wanted {
            continue;
        }
        for b in body.with_closures() {
            for s in steps::lower_body(b, hir, table, res) {
                let printer = steps::print::Printer { body: b, table, res };
                println!("{}", printer.print(&s));
                for (why, _) in &s.unknown {
                    println!("unknown: {why}");
                }
                for f in steps::check::check(&s, table) {
                    println!("fault: b{}: {}: {}", f.block.0, f.what, f.about);
                    wrong = true;
                }
            }
        }
    }
    if errors {
        return failure(&analysis.diags);
    }
    if wrong {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// `dz placements`: where each allocation goes, a scope's region, the caller's result
/// placement or the heap, and why (spec §14.6, T-0117). Read off `Analysis::placements`, the
/// answer codegen and the editor's hint read, through the same label. Only the project's
/// own files: `std`'s sites are decided too, but are not the reader's to change.
///
/// With `heap`, only the sites that cost more than a region: on the heap, or in a shared
/// region, which takes a lock. A result or a home goes where its caller's site says, which
/// is listed in its own right, so neither is shown.
fn cmd_placements(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    json: bool,
    heap: bool,
) -> ExitCode {
    let analysis = analyse_for_build(entry, options, compilers);
    if analysis.diags.has_errors() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
        return failure(&analysis.diags);
    }
    // A project that turned regions off places nothing: every value is on the heap.
    if analysis.ws.as_ref().is_some_and(|ws| !ws.module(ws.root).build.regions) {
        if json {
            println!("{}", serde_json::json!({ "regions": false, "sites": [] }));
        } else {
            println!("regions are off (`[build] regions = false`): every value is on the heap");
        }
        return ExitCode::SUCCESS;
    }
    let map = &analysis.map;
    let mut sites: Vec<(&dz_span::SourceFile, &dz_flow::placement::Site)> = Vec::new();
    if let Some(placements) = analysis.placements() {
        for (_, body) in placements.iter() {
            let Some(file) = map.try_get(body.file).filter(|f| f.path().is_file()) else {
                continue;
            };
            // Not the call a library's event is to its handler, which nobody wrote.
            let to_a_handler = format!("::{}", dz_ast::EVENT);
            let written = body.sites.iter().filter(|s| !s.callee.contains(&to_a_handler));
            sites.extend(written.map(|s| (file, s)));
        }
    }
    sites.sort_by_key(|(file, s)| (file.name(), s.span.start));
    let total = sites.len();
    if heap {
        sites.retain(|(_, s)| {
            matches!(
                s.decision,
                dz_flow::placement::Decision::Heap { .. }
                    | dz_flow::placement::Decision::Shared { .. }
            )
        });
    }

    let place = |file: &dz_span::SourceFile, offset: u32| {
        let loc = file.location(offset as usize);
        (file.name().replace('\\', "/"), loc.line, loc.column)
    };
    if json {
        let out: Vec<serde_json::Value> = sites
            .iter()
            .map(|(file, s)| {
                let (name, line, column) = place(file, s.span.start);
                let mut v = serde_json::json!({
                    "file": name,
                    "line": line,
                    "column": column,
                    "callee": s.callee,
                    "label": s.label(),
                    "drop_skipped": s.drop_skipped,
                    "per_instance": s.per_instance,
                });
                match &s.decision {
                    dz_flow::placement::Decision::Region { scope, .. } => {
                        v["placement"] = "region".into();
                        v["scope"] = scope.as_str().into();
                    }
                    dz_flow::placement::Decision::Turn { name, .. } => {
                        v["placement"] = "turn".into();
                        v["local"] = name.as_str().into();
                    }
                    dz_flow::placement::Decision::Shared { scope, .. } => {
                        v["placement"] = "shared".into();
                        v["scope"] = scope.as_str().into();
                    }
                    dz_flow::placement::Decision::Result { function } => {
                        v["placement"] = "result".into();
                        v["function"] = function.as_str().into();
                    }
                    dz_flow::placement::Decision::Home { name, .. } => {
                        v["placement"] = "home".into();
                        v["container"] = name.as_str().into();
                    }
                    dz_flow::placement::Decision::Arena { name, field_name, .. } => {
                        v["placement"] = "arena".into();
                        v["owner"] = name.as_str().into();
                        v["field"] = field_name.as_str().into();
                    }
                    dz_flow::placement::Decision::Heap { why, at } => {
                        v["placement"] = "heap".into();
                        v["why"] = why.as_str().into();
                        if let Some(at) = at {
                            let (_, line, column) = place(file, at.start);
                            v["at"] = serde_json::json!({ "line": line, "column": column });
                        }
                    }
                }
                v
            })
            .collect();
        let doc = serde_json::json!({ "sites": out });
        println!("{}", serde_json::to_string_pretty(&doc).unwrap_or_default());
        return ExitCode::SUCCESS;
    }

    if heap {
        for (file, s) in &sites {
            let (name, line, column) = place(file, s.span.start);
            // The use that decided it, where it is on another line: `names.append` three
            // lines below the string it hands on.
            let mut why = s.label();
            if let dz_flow::placement::Decision::Heap { at: Some(at), .. } = &s.decision {
                let (_, at_line, _) = place(file, at.start);
                if at_line != line {
                    why.push_str(&format!(" (line {at_line})"));
                }
            }
            println!("{name}:{line}:{column}: {}  {why}", s.callee);
        }
        let on_heap = sites
            .iter()
            .filter(|(_, s)| matches!(s.decision, dz_flow::placement::Decision::Heap { .. }))
            .count();
        let shared = sites.len() - on_heap;
        let of = format!("{total} allocation{}", if total == 1 { "" } else { "s" });
        if sites.is_empty() {
            println!("{of}, none on the heap or in a shared region");
        } else {
            println!("{of}: {on_heap} on the heap, {shared} in a shared region");
        }
        return ExitCode::SUCCESS;
    }
    let regions = sites
        .iter()
        .filter(|(_, s)| {
            use dz_flow::placement::Decision;
            matches!(s.decision, Decision::Region { .. } | Decision::Turn { .. })
        })
        .count();
    // A lent container's home is the caller's: a region or the heap, known only at run
    // time, so it is counted on its own (D-0097).
    let homes = sites
        .iter()
        .filter(|(_, s)| matches!(s.decision, dz_flow::placement::Decision::Home { .. }))
        .count();
    let arenas = sites
        .iter()
        .filter(|(_, s)| matches!(s.decision, dz_flow::placement::Decision::Arena { .. }))
        .count();
    for (file, s) in &sites {
        let (name, line, column) = place(file, s.span.start);
        println!("{name}:{line}:{column}: {}  {}", s.callee, s.label());
    }
    let homes =
        if homes == 0 { String::new() } else { format!(", {homes} in a lent container's home") };
    let homes = if arenas == 0 { homes } else { format!("{homes}, {arenas} in an owner arena") };
    println!(
        "{} allocation{}, {regions} in a region{homes}",
        sites.len(),
        if sites.len() == 1 { "" } else { "s" }
    );
    ExitCode::SUCCESS
}

/// The exit code of `dz test` and `dz bench` when what ran failed, apart from the 1 of a
/// project that could not be built.
const TESTS_FAILED: u8 = 2;

/// `dz test` and `dz bench` — build a harness binary and drive it (spec §19 M14, M15).
///
/// Each test runs in its own process. A failing test panics, a panic aborts (§9.8) and
/// there are no exceptions to catch (§16.5), so calling them all in one process would stop
/// at the first failure and report nothing about the rest. Spawning once per test costs a
/// process and buys a complete report, which is what a test runner is for.
fn cmd_harness(args: &[String], kind: dz_c::Mode) -> ExitCode {
    let benching = kind == dz_c::Mode::Benches;
    let what = if benching { "benchmark" } else { "test" };
    let mut path = ".";
    let mut filter: Option<&str> = None;
    // Timing an unoptimised build measures the debug build and nothing else, so
    // `dz bench` optimises by default; `dz bench --debug` is still available for
    // anyone who wants to see what the debug build costs.
    let mut mode: Option<Optimize> = if benching { Some(Optimize::Release) } else { None };
    let mut cxx: Option<String> = None;
    let mut cc: Option<String> = None;
    let mut build_flags = dz_driver::BuildOptions::default();
    let mut line_directives = true;
    let mut json = false;
    let mut seed = 0;
    let mut positional = 0;
    let mut rest = args[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--seed" if !benching => match rest.next().and_then(|n| n.parse::<u64>().ok()) {
                Some(n) => seed = n,
                None => {
                    eprintln!("error: `--seed` needs a whole number\n{HELP}");
                    return ExitCode::FAILURE;
                }
            },
            "--backend" => {
                if let Err(code) = backend(rest.next(), false) {
                    return code;
                }
            }
            "--cc" => match rest.next() {
                Some(c) => cc = Some(c.clone()),
                None => {
                    eprintln!("error: `--cc` needs a compiler\n{HELP}");
                    return ExitCode::FAILURE;
                }
            },
            "--cxx" => match rest.next() {
                Some(c) => cxx = Some(c.clone()),
                None => {
                    eprintln!("error: `--cxx` needs a compiler\n{HELP}");
                    return ExitCode::FAILURE;
                }
            },
            other if other.starts_with("--cxx=") => cxx = Some(other[6..].to_owned()),
            "--debug" => mode = Some(Optimize::Debug),
            "--release" => mode = Some(Optimize::Release),
            "--shipping" => mode = Some(Optimize::Shipping),
            "--track-memory" => build_flags.track_memory = true,
            "--profile" => build_flags.profile = true,
            "--log" => match log_level(rest.next().map(String::as_str)) {
                Ok(l) => build_flags.log = Some(l),
                Err(code) => return code,
            },
            other if other.starts_with("--log=") => match log_level(Some(&other[6..])) {
                Ok(l) => build_flags.log = Some(l),
                Err(code) => return code,
            },
            "--no-line-directives" => line_directives = false,
            "--format=json" => json = true,
            "--format=human" => json = false,
            "--flag" => match rest.next() {
                Some(f) => build_flags.flags.push(f.clone()),
                None => {
                    eprintln!("error: `--flag` needs a flag name\n{HELP}");
                    return ExitCode::FAILURE;
                }
            },
            other if other.starts_with("--flag=") => build_flags.flags.push(other[7..].to_owned()),
            other if other.starts_with("--") => {
                eprintln!("error: unknown option `{other}`\n{HELP}");
                return ExitCode::FAILURE;
            }
            other => {
                match positional {
                    0 => path = other,
                    1 => filter = Some(other),
                    _ => {
                        eprintln!(
                            "error: `dz {}` takes a project and a name, and `{other}` is one more",
                            args[0]
                        );
                        return ExitCode::FAILURE;
                    }
                }
                positional += 1;
            }
        }
    }
    let cxx = cxx.as_deref();
    let compilers = cbuild::Compilers { cc: cc.as_deref(), cxx };

    build_flags.optimize = mode;
    // Each harness builds into its own directory, so building tests never overwrites the
    // program's objects, benchmarks never overwrite the tests', and `dz run` afterwards
    // does not relink somebody else's entry point.
    let dir = if benching { "bench" } else { "test" };
    // Under `build/c`, beside the program's own.
    let mut c_dir = project_root(path).join("build").join("c").join(dir);
    if build_flags.profile {
        c_dir = c_dir.join("profile");
    }
    // `std`'s C, as a program's build before it may have left it (T-1578).
    let reuse_mode = reuse::mode();
    let records = reuse_mode.map(|_| {
        let std = std_pieces::StdPieces::new(&c_dir, line_directives, build_flags.profile, false);
        reuse::Records::of_std(std)
    });
    let select: &dyn dz_driver::Selector = match &records {
        Some(r) => r,
        None => &dz_driver::Everything,
    };
    let mut analysis = analyse_selecting_for_build(path, &build_flags, compilers, select);
    // What was said of the program as it is written: what is added for a test with parameters has
    // warnings that are nobody's.
    let mut of_the_program = None;
    if let (Some(ws), Some(res), Some(table), false) = (
        &analysis.ws,
        &analysis.resolution,
        &analysis.table,
        analysis.diags.has_errors() || benching,
    ) {
        let (map, files) = (&analysis.map, &analysis.files);
        let added = dz_check::test_values::sources(
            ws,
            res,
            table,
            |m| files.get(&m).map_or(&[], Vec::as_slice),
            |f| map.get(f).text(),
        );
        if !added.is_empty() {
            let added: std::collections::HashMap<PathBuf, String> =
                added.into_iter().map(|(f, text)| (map.get(f).path().to_owned(), text)).collect();
            let overlay = |p: &Path| added.get(p).cloned();
            let again = analyse_overlaid(path, &overlay, &build_flags, compilers, select);
            of_the_program = Some(std::mem::replace(&mut analysis, again));
        }
    }
    // With `--format=json` standard output is one document and nothing else: the results,
    // or, for a project that does not compile, what `dz check --format=json` prints. Its
    // exit code says which as well: 1 for that, 2 for tests that ran and failed.
    let not_built = |diags: &dz_diag::Diagnostics| {
        if json {
            print!("{}", dz_diag::render_json(&analysis.map, diags));
            ExitCode::FAILURE
        } else {
            dz_diag::emit_to_stderr(&analysis.map, diags);
            failure(diags)
        }
    };
    if analysis.diags.has_errors() {
        return not_built(&analysis.diags);
    }
    let said = of_the_program.as_ref().unwrap_or(&analysis);
    if !said.diags.is_empty() {
        dz_diag::emit_to_stderr(&said.map, &said.diags);
    }
    let key = if benching { "benchmarks" } else { "tests" };
    let report = |rows: Vec<serde_json::Value>, failed: usize| {
        let passed = rows.len() - failed;
        println!("{}", serde_json::json!({key: rows, "passed": passed, "failed": failed}));
    };

    // Those of the project's own modules, which are the ones the harness runs (spec §17.3).
    let count = match (&analysis.table, &analysis.resolution, &analysis.ws) {
        (Some(t), Some(res), Some(ws)) => {
            let found = if benching { &t.benches } else { &t.tests };
            found.iter().filter(|s| ws.is_the_projects(res.symbol(**s).module)).count()
        }
        _ => 0,
    };
    if count == 0 {
        let attr = if benching { "bench" } else { "test" };
        if json {
            report(Vec::new(), 0);
        } else {
            println!(
                "no {what}s found; write `#[{attr}] fn name() {{ … }}` beside the code it covers"
            );
        }
        return ExitCode::SUCCESS;
    }

    let mut timings = dz_driver::Timings::default();
    let optimize = cbuild::optimize_of(&analysis);
    let held = native::TreeLock::of_build(&c_dir);
    let exe = match cbuild::build(
        &analysis,
        &c_dir,
        kind,
        optimize,
        compilers,
        line_directives,
        records.as_ref().map(|r| cbuild::Reusing { records: r, verify: reuse_mode == Some(true) }),
        &mut timings,
    ) {
        Ok(b) => {
            if let (Some(r), Some(ws)) = (&records, &analysis.ws) {
                r.keep_std(ws, &b.store, &b.facts);
            }
            b.exe
        }
        Err(code) => return code,
    };
    drop(held);

    // `--profile`: each test is a run of its own, so each writes its profile to a file of
    // its own, and they are added up into one report once all have run (T-0510).
    let profile_dir = build_flags.profile.then(|| {
        let d = project_root(path).join("build").join("profile").join(dir);
        let _ = std::fs::remove_dir_all(&d);
        let _ = std::fs::create_dir_all(&d);
        d
    });
    let command = |arg: &str, run: usize| {
        let mut c = std::process::Command::new(&exe);
        c.arg(arg);
        if let Some(d) = &profile_dir {
            c.env("DZ_PROFILE_OUT", d.join(format!("run{run}.json")));
        }
        c
    };
    let profiled = |runs: usize| {
        let Some(d) = &profile_dir else { return };
        let mut total: Option<profile::Report> = None;
        for run in 1..=runs {
            let Ok(text) = std::fs::read_to_string(d.join(format!("run{run}.json"))) else {
                continue;
            };
            match (profile::Report::parse(&text), &mut total) {
                (Ok(r), Some(t)) => t.add(r),
                (Ok(r), None) => total = Some(r),
                (Err(_), _) => {}
            }
        }
        match total {
            Some(t) => {
                let name = exe.file_stem().and_then(|s| s.to_str()).unwrap_or("program").to_owned();
                profile::write_text(&t, &d.with_extension("json"), &name);
            }
            None => eprintln!("profile: no {what} wrote a profile"),
        }
    };

    let listed = match command("--list", 0).output() {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).into_owned(),
        Ok(o) => {
            eprintln!("error: the {what} binary could not list its {what}s: {}", o.status);
            return ExitCode::FAILURE;
        }
        Err(e) => {
            eprintln!("error: cannot run {}: {e}", exe.display());
            return ExitCode::FAILURE;
        }
    };

    // What each is called, and the name to start it with: a test with parameters is called by one
    // that `dz` wrote.
    let of_values = |l: &str| l.contains(dz_check::test_values::PREFIX);
    let names: Vec<(String, &str)> = listed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|l| (l.replacen(dz_check::test_values::PREFIX, "", 1), l))
        .filter(|(shown, _)| filter.is_none_or(|f| shown.contains(f)))
        .collect();
    let with_values = |name: &str, run: usize| {
        let start = |given: &[&str], looking: bool| {
            let mut c = command(name, if looking { 0 } else { run });
            c.args(given);
            c
        };
        test_values::run(&start, seed)
    };
    if names.is_empty() {
        if json {
            report(Vec::new(), 0);
        } else {
            println!("no {what} matches `{}`", filter.unwrap_or(""));
        }
        return ExitCode::SUCCESS;
    }

    if json {
        let mut rows = Vec::new();
        let mut failed = 0;
        for (i, (shown, name)) in names.iter().enumerate() {
            let started = std::time::Instant::now();
            if of_values(name) {
                let Some(ran) = with_values(name, i + 1) else {
                    failed += 1;
                    rows.push(serde_json::json!({"name": shown, "ok": false, "stderr": "it did not start"}));
                    continue;
                };
                failed += usize::from(!ran.ok);
                let ms = started.elapsed().as_millis() as u64;
                let mut row = serde_json::json!({
                    "name": shown, "ok": ran.ok, "stdout": ran.stdout, "stderr": ran.stderr, "ms": ms,
                });
                if ran.ok {
                    row["runs"] = serde_json::json!(ran.runs);
                    row["returned_early"] = serde_json::json!(ran.early);
                }
                for (key, said) in
                    [("values", ran.values), ("note", ran.note), ("crashed", ran.crashed)]
                {
                    if let Some(said) = said {
                        row[key] = serde_json::json!(said);
                    }
                }
                rows.push(row);
                continue;
            }
            let ran = command(name, i + 1).output();
            let ms = started.elapsed().as_millis() as u64;
            let ok = ran.as_ref().is_ok_and(|o| o.status.success());
            failed += usize::from(!ok);
            let (stdout, stderr) = match &ran {
                Ok(o) => (
                    String::from_utf8_lossy(&o.stdout).into_owned(),
                    String::from_utf8_lossy(&o.stderr).into_owned(),
                ),
                Err(e) => (String::new(), e.to_string()),
            };
            let mut row = serde_json::json!({"name": shown, "ok": ok, "stderr": stderr});
            if let Some(what) = ran.as_ref().ok().and_then(|o| build::crash(o.status)) {
                row["crashed"] = serde_json::json!(what);
            }
            if benching {
                // The harness prints "<ns per iteration> <iterations>".
                let mut parts = stdout.split_whitespace();
                let per = parts.next().and_then(|p| p.parse::<f64>().ok());
                row["ns_per_iteration"] = serde_json::json!(per);
                row["iterations"] =
                    serde_json::json!(parts.next().and_then(|n| n.parse::<u64>().ok()));
            } else {
                row["stdout"] = serde_json::json!(stdout);
                row["ms"] = serde_json::json!(ms);
            }
            rows.push(row);
        }
        report(rows, failed);
        profiled(names.len());
        return if failed == 0 { ExitCode::SUCCESS } else { ExitCode::from(TESTS_FAILED) };
    }

    println!("running {} {what}{}", names.len(), if names.len() == 1 { "" } else { "s" });
    let mut failed = Vec::new();
    for (i, (shown, name)) in names.iter().enumerate() {
        if of_values(name) {
            let Some(ran) = with_values(name, i + 1) else {
                println!("  ERROR {shown}: it did not start");
                failed.push(shown);
                continue;
            };
            if ran.ok {
                let early = match ran.early {
                    0 => String::new(),
                    n => format!(", {n} returned early"),
                };
                println!("  {:<6}{shown}  ({} values{early})", "ok", ran.runs);
                continue;
            }
            println!("  {:<6}{shown}", "FAIL");
            for line in ran.values.iter().chain(&ran.note) {
                println!("          {line}");
            }
            for line in ran.stdout.lines().chain(ran.stderr.lines()) {
                println!("          {line}");
            }
            if let Some(what) = ran.crashed {
                println!("          crashed: {what}");
            }
            failed.push(shown);
            continue;
        }
        let name = shown;
        match command(name, i + 1).output() {
            Ok(o) if o.status.success() => {
                if benching {
                    // The harness prints "<ns per iteration> <iterations>"; the driver
                    // decides how to show it, so the number stays raw on the wire.
                    let line = String::from_utf8_lossy(&o.stdout);
                    let mut parts = line.split_whitespace();
                    match (parts.next(), parts.next()) {
                        (Some(per), Some(iters)) => {
                            println!("  {name:<40} {per:>12} ns/iter  ({iters} iterations)")
                        }
                        _ => println!("  {name:<40} (no measurement)"),
                    }
                } else {
                    println!("  {:<6}{name}", "ok");
                }
            }
            Ok(o) => {
                println!("  {:<6}{name}", if benching { "FAILED" } else { "FAIL" });
                // The panic message is the code's own report of what went wrong, so it
                // goes through rather than being summarised away, and before it what the test
                // printed on its way there.
                for said in [&o.stdout, &o.stderr] {
                    for line in String::from_utf8_lossy(said).lines() {
                        println!("          {line}");
                    }
                }
                if let Some(what) = build::crash(o.status) {
                    println!("          crashed: {what}");
                }
                failed.push(name);
            }
            Err(e) => {
                println!("  ERROR {name}: {e}");
                failed.push(name);
            }
        }
    }

    profiled(names.len());
    let passed = names.len() - failed.len();
    if failed.is_empty() {
        if benching {
            println!("\n{passed} benchmark{} measured", if passed == 1 { "" } else { "s" });
        } else {
            println!("\n{passed} passed");
        }
        ExitCode::SUCCESS
    } else {
        println!("\n{passed} passed, {} failed:", failed.len());
        for f in &failed {
            println!("  {f}");
        }
        ExitCode::from(TESTS_FAILED)
    }
}

/// A command's path, build options and `--cxx`, read from its arguments.
struct BuildArgs {
    path: String,
    options: dz_driver::BuildOptions,
    cxx: Option<String>,
    /// `--format=json`: diagnostics as one JSON document on stdout, for a program to read.
    json: bool,
    /// `dz fix --dry-run`: say what would change, and change nothing.
    dry_run: bool,
    /// `#line` directives in the generated C, unless `--no-line-directives` (spec §16.3).
    line_directives: bool,
    /// `--timings`: how long each phase took, on standard error once the command is done.
    timings: bool,
    cc: Option<String>,
    /// `--backend`, for `dz build`, `dz run` and `dz dev`.
    backend: Backend,
    /// `dz placements --heap`: only the sites on the heap or in a shared region.
    heap: bool,
    /// `dz steps --fn name`: only the bodies of that name.
    function: Option<String>,
    /// `dz run`, after `--`: what the program is given.
    program_args: Vec<String>,
}

impl BuildArgs {
    fn compilers(&self) -> cbuild::Compilers<'_> {
        cbuild::Compilers { cc: self.cc.as_deref(), cxx: self.cxx.as_deref() }
    }
}

/// Split `run`/`build`/`c`/`check`/`hir`'s arguments into a path, a build mode and flags.
///
/// The mode overrides the manifest's `[build] optimize` for one command, so a project can
/// keep `debug` as what it is worked on in while `dz run --release` measures it. Written
/// as a flag rather than a subcommand because it is the same command either way. `check`
/// takes the same options because the mode and the flags decide which `#if` branches are
/// checked at all (spec §12.10).
fn build_args(args: &[String]) -> Result<BuildArgs, ExitCode> {
    let mut out = BuildArgs {
        path: ".".to_owned(),
        options: dz_driver::BuildOptions::default(),
        cxx: None,
        json: false,
        dry_run: false,
        line_directives: true,
        timings: false,
        cc: None,
        backend: Backend::Chosen,
        heap: false,
        function: None,
        program_args: Vec::new(),
    };
    let mut named = false;
    let mut rest = args[1..].iter();
    while let Some(a) = rest.next() {
        match a.as_str() {
            "--format" | "--format=json" | "--format=human"
                if matches!(args[0].as_str(), "check" | "placements") =>
            {
                let value = match a.strip_prefix("--format=") {
                    Some(v) => Some(v),
                    None => rest.next().map(String::as_str),
                };
                match value {
                    Some("json") => out.json = true,
                    Some("human") => out.json = false,
                    _ => {
                        eprintln!("error: `--format` is `human` or `json`\n{HELP}");
                        return Err(ExitCode::FAILURE);
                    }
                }
            }
            "--" if args[0] == "run" => out.program_args = rest.by_ref().cloned().collect(),
            "--dry-run" if args[0] == "fix" => out.dry_run = true,
            "--heap" if args[0] == "placements" => out.heap = true,
            "--fn" if args[0] == "steps" => match rest.next() {
                Some(f) => out.function = Some(f.clone()),
                None => {
                    eprintln!("error: `--fn` needs the name of a function\n{HELP}");
                    return Err(ExitCode::FAILURE);
                }
            },
            "--no-line-directives" => out.line_directives = false,
            "--timings" => out.timings = true,
            "--backend" => {
                out.backend = backend(rest.next(), matches!(args[0].as_str(), "build" | "run"))?;
            }
            "--cc" => match rest.next() {
                Some(c) => out.cc = Some(c.clone()),
                None => {
                    eprintln!("error: `--cc` needs a compiler\n{HELP}");
                    return Err(ExitCode::FAILURE);
                }
            },
            // `--cxx g++` and `--cxx=g++` both, since a flag taking a value is usually
            // written either way and guessing wrong is a confusing error.
            "--cxx" => match rest.next() {
                Some(c) => out.cxx = Some(c.clone()),
                None => {
                    eprintln!("error: `--cxx` needs a compiler\n{HELP}");
                    return Err(ExitCode::FAILURE);
                }
            },
            other if other.starts_with("--cxx=") => out.cxx = Some(other[6..].to_owned()),
            "--debug" => out.options.optimize = Some(Optimize::Debug),
            "--release" => out.options.optimize = Some(Optimize::Release),
            "--shipping" => out.options.optimize = Some(Optimize::Shipping),
            "--track-memory" => out.options.track_memory = true,
            "--profile" => out.options.profile = true,
            "--log" => out.options.log = Some(log_level(rest.next().map(String::as_str))?),
            other if other.starts_with("--log=") => {
                out.options.log = Some(log_level(Some(&other[6..]))?)
            }
            "--flag" => match rest.next() {
                Some(f) => out.options.flags.push(f.clone()),
                None => {
                    eprintln!("error: `--flag` needs a flag name\n{HELP}");
                    return Err(ExitCode::FAILURE);
                }
            },
            other if other.starts_with("--flag=") => out.options.flags.push(other[7..].to_owned()),
            "--target" => out.options.target = Some(target(rest.next())?),
            other if other.starts_with("--target=") => {
                out.options.target = Some(target(Some(&other[9..].to_owned()))?)
            }
            other if other.starts_with("--") => {
                eprintln!("error: unknown option `{other}`\n{HELP}");
                return Err(ExitCode::FAILURE);
            }
            other if named => {
                // Taking the last of them said nothing of the others (T-0870).
                eprintln!(
                    "error: `dz {}` takes one project, and `{other}` is another after `{}`{}",
                    args[0],
                    out.path,
                    if args[0] == "run" {
                        "\n  = help: what the program is given goes after `--`"
                    } else {
                        ""
                    }
                );
                return Err(ExitCode::FAILURE);
            }
            other => {
                out.path = other.to_owned();
                named = true;
            }
        }
    }
    Ok(out)
}

/// `--log`'s value (spec §12.9).
fn log_level(name: Option<&str>) -> Result<dz_driver::Log, ExitCode> {
    name.and_then(dz_driver::Log::named).ok_or_else(|| {
        match name {
            Some(n) => eprintln!("error: `{n}` is no level of the log"),
            None => eprintln!("error: `--log` needs a level"),
        }
        eprintln!("  = help: `--log` takes `debug`, `info`, `warn` or `error` (spec §12.9)");
        ExitCode::FAILURE
    })
}

/// `--target`'s value: `web`, or the host's own name (spec §12.10, D-0157).
fn target(name: Option<&String>) -> Result<dz_project::Target, ExitCode> {
    let names = dz_project::Target::names().join(", ");
    let Some(name) = name else {
        eprintln!("error: `--target` needs a target: {names}\n{HELP}");
        return Err(ExitCode::FAILURE);
    };
    dz_project::Target::named(name).ok_or_else(|| {
        eprintln!("error: unknown target `{name}`: the targets are {names}\n{HELP}");
        ExitCode::FAILURE
    })
}

/// `dz run` and `dz check` take a source file that is in no project, as a project of its own
/// (spec §3.1, D-0234).
fn one_file(mut b: BuildArgs) -> Result<BuildArgs, ExitCode> {
    match lone::project_of(&b.path) {
        Ok(Some(folder)) => b.path = folder.to_string_lossy().into_owned(),
        Ok(None) => {}
        Err(why) => {
            eprintln!("error: {why}");
            return Err(ExitCode::FAILURE);
        }
    }
    Ok(b)
}

fn with_mode(args: &[String], stage: Stage) -> ExitCode {
    // One analysis, then the C compiler: nothing is left to reuse the checked `std` for.
    dz_driver::analyse_once();
    let parsed = build_args(args);
    match if stage == Stage::Run { parsed.and_then(one_file) } else { parsed } {
        Ok(b) => {
            let cargs = cbuild::CArgs {
                entry: &b.path,
                options: &b.options,
                compilers: b.compilers(),
                run: stage == Stage::Run,
                line_directives: b.line_directives,
                timings: b.timings,
                emit_only: stage == Stage::C,
                program_args: &b.program_args,
                ready: None,
                warned: false,
            };
            build_by(b.backend, cargs)
        }
        Err(code) => code,
    }
}

/// What makes a program's machine code (spec §16).
#[derive(Clone, Copy, PartialEq, Eq)]
enum Backend {
    /// Nobody said: Cranelift for a debug build where it can, and C (T-1606, D-0285).
    Chosen,
    C,
    #[cfg_attr(not(all(feature = "cranelift", not(target_family = "wasm"))), allow(dead_code))]
    Cranelift,
}

/// `dz build`, `dz run` or a build of `dz dev`, by `backend`.
fn build_by(backend: Backend, args: cbuild::CArgs<'_>) -> ExitCode {
    #[cfg(all(feature = "cranelift", not(target_family = "wasm")))]
    if backend == Backend::Cranelift || (backend == Backend::Chosen && clif::suits(&args)) {
        return match clif::cmd(&args, backend == Backend::Cranelift) {
            Ok(code) => code,
            Err(clif::ThroughC { warned }) => cbuild::cmd(cbuild::CArgs { warned, ..args }),
        };
    }
    let _ = backend;
    cbuild::cmd(args)
}

/// `--backend`: `c` or `cranelift`, for `dz build`, `dz run` and `dz dev`, which are what
/// `builds` says. `cpp` was the C++ output, removed in 0.4 (D-0145, T-0342).
fn backend(value: Option<&String>, builds: bool) -> Result<Backend, ExitCode> {
    let why = match value.map(String::as_str) {
        Some("c") => return Ok(Backend::C),
        Some("cranelift") if !cfg!(all(feature = "cranelift", not(target_family = "wasm"))) => {
            "this `dz` was built without the Cranelift backend, so it builds through C"
        }
        Some("cranelift") if builds => return Ok(Backend::Cranelift),
        Some("cranelift") => {
            "`--backend cranelift` is for `dz build`, `dz run` and `dz dev` alone so far"
        }
        Some("cpp") => "the C++ backend is gone: Dazzle's output is C (D-0145)",
        _ => {
            eprintln!("error: `--backend` is `c` or `cranelift`\n{HELP}");
            return Err(ExitCode::FAILURE);
        }
    };
    eprintln!("error: {why}");
    Err(ExitCode::FAILURE)
}

/// Analyse one build: its mode and flags decide which `#if` branches exist (spec §12.10).
///
/// A library with a CMake build is built and installed first, by the compiler this build
/// uses, since its headers are the ones its install holds (spec §15.1, D-0090). So `dz
/// check` builds it too, once: a check has to read the headers a build would.
fn analyse_for_build(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
) -> build::Analysis {
    analyse_selecting_for_build(entry, options, compilers, &dz_driver::Everything)
}

/// [`analyse_for_build`], with `select` choosing which modules to finish (T-0197).
fn analyse_selecting_for_build(
    entry: &str,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    select: &dyn dz_driver::Selector,
) -> build::Analysis {
    analyse_overlaid(entry, &|_| None, options, compilers, select)
}

/// [`analyse_selecting_for_build`], of a program with other text in the files `overlay` has.
fn analyse_overlaid(
    entry: &str,
    overlay: &dyn Fn(&Path) -> Option<String>,
    options: &dz_driver::BuildOptions,
    compilers: cbuild::Compilers<'_>,
    select: &dyn dz_driver::Selector,
) -> build::Analysis {
    let analyse = |options: &dz_driver::BuildOptions| {
        dz_driver::analyse_selecting(
            Path::new(entry),
            overlay,
            dz_driver::Mode::Build,
            options,
            &mut |ws, diags| native::build_cmake_libraries(ws, compilers, diags),
            select,
        )
    };
    let mut analysis = analyse(&dz_driver::BuildOptions { trim_std: true, ..options.clone() });
    // A misspelt name may be one of a part of `std` that was left out for want of it, and the help
    // of the error says which it is near.
    let trimmed = analysis.ws.as_ref().is_some_and(|ws| !ws.std_unused.is_empty());
    let unknown = |d: &dz_diag::Diagnostic| {
        d.severity == dz_diag::Severity::Error && d.code.is_some_and(|c| c.starts_with("DZ03"))
    };
    if trimmed && analysis.diags.iter().any(unknown) {
        let lock = analysis.ws.and_then(|ws| ws.lockfile_written);
        analysis = analyse(options);
        if let Some(ws) = &mut analysis.ws {
            ws.lockfile_written = ws.lockfile_written.take().or(lock);
        }
    }
    if let Some(ws) = &analysis.ws {
        if let Some(lock) = &ws.lockfile_written {
            let name = lock.file_name().unwrap_or_default().to_string_lossy();
            eprintln!("wrote {name}, which pins what the project fetches: check it in");
        }
        native::explain_unread_headers(ws, compilers, &mut analysis.diags);
    }
    allow_for_fuzzing(&mut analysis.diags);
    analysis
}

/// `DZ_FUZZ_ALLOW=DZ0413,DZ0420` lets those errors through as warnings, so that
/// `tools/fuzz_ties.py` can build a program the ties check refused and see whether it really
/// reaches freed memory: one that runs clean under the sanitizers is a refusal that cost
/// freedom for nothing (T-0134). Only a debug build of `dz` reads it. A release build, which
/// is what a user installs, ignores it, so nothing outside the compiler's own tests can turn
/// a safety check off.
fn allow_for_fuzzing(diags: &mut dz_diag::Diagnostics) {
    if !cfg!(debug_assertions) {
        return;
    }
    let Ok(allowed) = std::env::var("DZ_FUZZ_ALLOW") else { return };
    let allowed: Vec<&str> = allowed.split(',').map(str::trim).collect();
    for d in diags.iter_mut() {
        if d.severity == dz_diag::Severity::Error && d.code.is_some_and(|c| allowed.contains(&c)) {
            d.severity = dz_diag::Severity::Warning;
        }
    }
}

/// What to do about a crash (T-0856).
const CRASHED: &str = if cfg!(windows) {
    "a debugger says where. Safe code cannot do this: it was C code, `unsafe`, or a bug in Dazzle"
} else {
    "`dz run --cc clang` with `DZ_CFLAGS=-fsanitize=address` in the environment says where. Safe \
     code cannot do this: it was C code, `unsafe`, or a bug in Dazzle"
};

/// Run what `dz run` built with `args`, passing its exit code through.
fn run_program(exe: &Path, args: &[String]) -> ExitCode {
    match build::run(exe, args) {
        Ok(status) => {
            if status.success() {
                ExitCode::SUCCESS
            } else {
                // Pass the program's own exit code through, so `dz run` is transparent.
                //
                // A failing status must never come back as 0. Windows reports an abort
                // as 0xC0000409, which is negative as an `i32` and does not fit in a
                // `u8`; anything that cannot be represented becomes 1 rather than being
                // clamped, which would have turned a crash into success. One a signal ended
                // has no code, and gives the one a shell does, 128 and the signal.
                #[cfg(unix)]
                let signal = std::os::unix::process::ExitStatusExt::signal(&status);
                #[cfg(not(unix))]
                let signal: Option<i32> = None;
                if let Some(what) = build::crash(status) {
                    // Windows did not start it at all, for want of a DLL.
                    if what.starts_with("a DLL") {
                        eprintln!("error: the program did not start: {what}");
                    } else {
                        eprintln!("error: the program crashed: {what}\n  = help: {CRASHED}");
                    }
                }
                let code = status
                    .code()
                    .or(signal.map(|s| 128 + s))
                    .and_then(|c| u8::try_from(c).ok())
                    .filter(|c| *c != 0)
                    .unwrap_or(1);
                ExitCode::from(code)
            }
        }
        Err(e) => {
            eprintln!("error: could not run {}: {e}", exe.display());
            ExitCode::FAILURE
        }
    }
}

/// `--timings`: each phase and how long it took, then the total, on standard error so a
/// program's own output on standard output is untouched. One phase to a line, `name  N ms`,
/// which is also what `tools/bench_programs.py` reads.
fn print_timings(timings: &dz_driver::Timings) {
    let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
    eprintln!("timings:");
    for (name, time) in &timings.phases {
        eprintln!("  {name:<24} {:>9.1} ms", ms(*time));
    }
    eprintln!("  {:<24} {:>9.1} ms", "total", ms(timings.total()));
}

/// `dz new <path>`: a project that runs, so the first thing a newcomer writes is Dazzle
/// rather than a manifest. The module is named after the folder, with `-` read as `_`.
fn cmd_new(args: &[String]) -> ExitCode {
    let with_agent = args.iter().any(|a| a == "--agent");
    if let Some(unknown) = args.iter().find(|a| a.starts_with("--") && *a != "--agent") {
        eprintln!("error: `dz new` has no `{unknown}`\n{HELP}");
        return ExitCode::FAILURE;
    }
    let Some(path) = args.iter().map(String::as_str).find(|a| !a.starts_with("--")) else {
        eprintln!("error: `dz new` needs the folder to create, as in `dz new hello`");
        return ExitCode::FAILURE;
    };
    let dir = Path::new(path);
    // `dz new .` names the project after the folder it is run in.
    let folder = std::fs::canonicalize(dir)
        .ok()
        .as_deref()
        .and_then(Path::file_name)
        .or_else(|| dir.file_name())
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let name = folder.replace('-', "_");
    // The manifest's own rule for a name (spec §3.2), checked here so the project made is
    // one that loads.
    let valid = name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_')
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
        && dz_lex::keyword(&name).is_none()
        && name != "std";
    if !valid {
        eprintln!(
            "error: `{folder}` cannot name a module; use letters, digits, `_` or `-`, \
             starting with a letter, and not a keyword or `std`"
        );
        return ExitCode::FAILURE;
    }
    if dir.exists() && dir.read_dir().map_or(true, |mut d| d.next().is_some()) {
        eprintln!("error: `{path}` already exists and is not empty");
        return ExitCode::FAILURE;
    }
    let dazzle = dz_project::compat::Version::this().line();
    // `[fmt]` says the defaults out loud, so a new project, and an agent writing in it, sees
    // the compact layout it is formatted in and the one line that changes it (D-0133).
    let manifest = format!(
        "[module]\nname    = \"{name}\"\n\
         dazzle  = \"{dazzle}\"    # the oldest Dazzle it is for\nsources = [\"src/**/*.dz\"]\n\n\
         [dependencies]\nstd = {{ open = true }}\n\n\
         [build]\noutput = \"executable\"\n\n\
         [fmt]\n\
         max_width    = 100    # where lists, literals and arrays break\n\
         compact_arms = true   # a `switch` arm of one value on its line: case 0 {{ Kind::Rat }}\n"
    );
    // One function, one call of it, and one test of it, so `dz run` and `dz test` both have
    // something to show (T-0064). Formatted as `dz fmt` writes it.
    let main = "\
on start() {
    println!(\"{}\", greeting(\"world\"))
}

fn greeting(name: &str) -> String {
    return format!(\"Hello, {}!\", name)
}

// `dz test` runs every `#[test]`; `dz run` and `dz build` leave them out.
#[test]
fn greets_by_name() {
    assert(greeting(\"Dazzle\").as_str() == \"Hello, Dazzle!\")
}
";
    let written = std::fs::create_dir_all(dir.join("src"))
        .and_then(|()| std::fs::write(dir.join("dazzle.toml"), manifest))
        .and_then(|()| std::fs::write(dir.join("src").join("main.dz"), main))
        .and_then(|()| std::fs::write(dir.join(".gitignore"), "build/\n"))
        .and_then(|()| if with_agent { agent::add(dir).map(|_| ()) } else { Ok(()) });
    if let Err(e) = written {
        eprintln!("error: cannot create `{path}`: {e}");
        return ExitCode::FAILURE;
    }
    // `cd .` is no step: the project made here is run from here (T-0417).
    let here = std::env::current_dir().and_then(std::fs::canonicalize).ok();
    let cd = if here.is_some() && std::fs::canonicalize(dir).ok() == here {
        String::new()
    } else {
        format!("    cd {path}\n")
    };
    println!(
        "created `{name}` in {path}; run it, or its test, with:\n\n{cd}    dz run\n    dz test"
    );
    if with_agent {
        warn_inside_the_compiler(dir);
    }
    ExitCode::SUCCESS
}

/// `dz agent init [path]`: [`agent::add`] to the project at `path`, or here.
fn cmd_agent(args: &[String]) -> ExitCode {
    let (Some("init"), true) = (args.first().map(String::as_str), args.len() <= 2) else {
        eprintln!("error: `dz agent` takes `init` and a project\n{HELP}");
        return ExitCode::FAILURE;
    };
    let path = args.get(1).map_or(".", String::as_str);
    let dir = Path::new(path);
    if !dir.join("dazzle.toml").is_file() {
        eprintln!("error: `{path}` has no `dazzle.toml`; `dz new --agent <name>` makes a project");
        return ExitCode::FAILURE;
    }
    match agent::add(dir) {
        Ok((written, kept)) => {
            for name in written {
                println!("wrote {name}");
            }
            for name in kept {
                println!("kept {name}, which is already there");
            }
            warn_inside_the_compiler(dir);
            ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: cannot write into `{path}`: {e}");
            ExitCode::FAILURE
        }
    }
}

fn warn_inside_the_compiler(dir: &Path) {
    if agent::inside_the_compiler(dir) {
        eprintln!(
            "warning: this project is inside the Dazzle compiler's checkout, so an agent here \
             also loads the compiler's `CLAUDE.md`; make it somewhere else"
        );
    }
}

/// `dz explain DZ0401` (or `0401`, `401`): the rule behind a diagnostic, why it exists, and
/// a program that breaks it beside one that does not — every example compiled by a test,
/// so it says what the compiler does. Several codes are explained one after another. With
/// none, the list of every code.
fn cmd_explain(codes: &[String]) -> ExitCode {
    if codes.is_empty() {
        print!("{}", dz_diag::explain::index());
        return ExitCode::SUCCESS;
    }
    let mut code = ExitCode::SUCCESS;
    for (i, arg) in codes.iter().enumerate() {
        if i > 0 {
            println!();
        }
        match dz_diag::explain::normalise(arg).and_then(|c| dz_diag::explain::explain(&c)) {
            Some(e) => print!("{}", dz_diag::explain::render(&e)),
            None => {
                eprintln!("error: `{arg}` is not a diagnostic code; `dz explain` lists them all");
                code = ExitCode::FAILURE;
            }
        }
    }
    code
}

/// The language server (spec §17.4). It speaks the protocol on stdout, so nothing else
/// may print there.
fn cmd_lsp() -> ExitCode {
    match dz_lsp::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("error: language server: {e}");
            ExitCode::FAILURE
        }
    }
}

fn failure(diags: &dz_diag::Diagnostics) -> ExitCode {
    let n = diags.error_count();
    if n > 0 {
        eprintln!(
            "
{n} error{} emitted",
            if n == 1 { "" } else { "s" }
        );
    }
    ExitCode::FAILURE
}

fn cmd_lex(path: &str) -> ExitCode {
    let Some((map, id)) = load(path) else { return ExitCode::FAILURE };
    let file = map.get(id);
    let result = dz_lex::lex(id, file.text());

    print!("{}", dz_lex::dump_tokens(file, &result.tokens));

    let mut diags = result.diagnostics;
    diags.sort_by_position();
    report(&map, &diags)
}

fn cmd_parse(path: &str) -> ExitCode {
    let Some((map, id)) = load(path) else { return ExitCode::FAILURE };
    let file = map.get(id);
    let lexed = dz_lex::lex(id, file.text());
    let parsed = dz_parse::parse(id, file.text(), &lexed.tokens);

    print!("{}", dz_ast::dump::dump(file.text(), &parsed.ast));

    let mut diags = lexed.diagnostics;
    diags.extend(parsed.diagnostics);
    diags.sort_by_position();
    report(&map, &diags)
}

/// `dz expand file.dz`: the file as resolution sees it, every invocation replaced by its
/// expansion and printed by the formatter (spec §12.6). A name hygiene renamed prints with
/// its `·N`, which is exactly how it differs from the caller's.
fn cmd_expand(path: &str) -> ExitCode {
    let real = match std::fs::canonicalize(path) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("error: cannot read {path}: {e}");
            return ExitCode::FAILURE;
        }
    };
    if real.is_dir() {
        eprintln!(
            "error: {path} is a folder, and `dz expand` prints one file: name a `.dz` file in it"
        );
        return ExitCode::FAILURE;
    }
    // Not `real`, which Windows writes as `//?/C:/…`, as diagnostics then would.
    let manifest = crate::fresh::absolute(Path::new(path))
        .ancestors()
        .skip(1)
        .map(|d| d.join("dazzle.toml"))
        .find(|m| m.is_file());
    let Some(manifest) = manifest else {
        eprintln!("error: {path} is not inside a project: no dazzle.toml above it");
        return ExitCode::FAILURE;
    };
    let analysis = dz_driver::analyse_for(
        &manifest,
        &|_| None,
        dz_driver::Mode::Editor,
        &dz_driver::BuildOptions { keep_expanded: true, ..Default::default() },
    );
    if !analysis.diags.is_empty() {
        dz_diag::emit_to_stderr(&analysis.map, &analysis.diags);
    }
    let found = analysis.files.values().flatten().find(|pf| {
        std::fs::canonicalize(analysis.map.get(pf.file).path()).is_ok_and(|p| p == real)
    });
    let Some(pf) = found else {
        eprintln!("error: {path} is not one of its project's sources");
        return ExitCode::FAILURE;
    };
    let file = analysis.map.get(pf.file);
    let lexed = dz_lex::lex(pf.file, file.text());
    let synthetic = analysis
        .expansions
        .iter()
        .filter(|r| r.file == pf.file)
        .map(|r| r.name_span.start)
        .collect();
    // As the program writes it: a declaration inside a function stays there (T-1169).
    let ast = analysis.expanded.get(&pf.file).unwrap_or(&pf.ast);
    print!("{}", dz_fmt::format_expanded(file, ast, &lexed.comments, &synthetic));
    if analysis.diags.has_errors() {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

/// The layout `path` is formatted in: its project's `[fmt]`, from the nearest `dazzle.toml`
/// in its folder or above, or the defaults for a file in no project (D-0133). `None`, after
/// saying why, when that table is wrong.
fn fmt_style(path: &str) -> Option<dz_fmt::Style> {
    let mut map = SourceMap::new();
    let mut diags = dz_diag::Diagnostics::default();
    let cfg = dz_project::fmt_config_near(std::path::Path::new(path), &mut map, &mut diags);
    if diags.has_errors() {
        eprintln!("error: {path} was not formatted: its project's `[fmt]` is wrong");
        dz_diag::emit_to_stderr(&map, &diags);
        return None;
    }
    Some(dz_fmt::Style { max_width: cfg.max_width, compact_arms: cfg.compact_arms })
}

/// Every Dazzle source the manifest in `folder` names, as `dz check` takes a project
/// (T-0287). Its dependencies are theirs to format, so they are read offline and not formatted.
fn project_sources(folder: &Path) -> Result<Vec<String>, ExitCode> {
    let mut map = SourceMap::new();
    let mut diags = dz_diag::Diagnostics::new();
    let loaded =
        dz_project::load_for(folder, &mut map, &mut diags, None, None, false, &mut |_, _| {});
    let Some(ws) = loaded else {
        dz_diag::emit_to_stderr(&map, &diags);
        return Err(ExitCode::FAILURE);
    };
    let sources = ws.module(ws.root).sources.iter();
    Ok(sources
        .filter(|p| p.extension().is_some_and(|e| e == "dz"))
        .map(|p| p.to_string_lossy().into_owned())
        .collect())
}

fn cmd_fmt(args: &[String]) -> ExitCode {
    let mut check = false;
    let mut to_stdout = false;
    let mut paths: Vec<String> = Vec::new();
    let mut folders = 0;
    for a in args {
        match a.as_str() {
            "--check" => check = true,
            "--stdout" => to_stdout = true,
            other if other.starts_with("--") => {
                eprintln!("error: unknown flag `{other}`\n{HELP}");
                return ExitCode::FAILURE;
            }
            other if Path::new(other).is_dir() => {
                folders += 1;
                if !Path::new(other).join("dazzle.toml").is_file() {
                    eprintln!(
                        "error: `dz fmt` takes a file or a project, and there is no dazzle.toml in {other}"
                    );
                    return ExitCode::FAILURE;
                }
                match project_sources(Path::new(other)) {
                    Ok(found) => paths.extend(found),
                    Err(code) => return code,
                }
            }
            other => paths.push(other.to_owned()),
        }
    }
    // No file: the project in this folder.
    if paths.is_empty() && folders == 0 {
        if !Path::new("dazzle.toml").is_file() {
            eprintln!(
                "error: `dz fmt` needs a file, or a project: there is no dazzle.toml here\n{HELP}"
            );
            return ExitCode::FAILURE;
        }
        match project_sources(Path::new(".")) {
            Ok(found) => paths = found,
            Err(code) => return code,
        }
    }

    let mut failed = false;
    let mut unformatted = Vec::new();

    for path in paths.iter().map(String::as_str) {
        let Some((map, id)) = load(path) else {
            failed = true;
            continue;
        };
        let file = map.get(id);
        let lexed = dz_lex::lex(id, file.text());
        let parsed = dz_parse::parse(id, file.text(), &lexed.tokens);

        let mut diags = lexed.diagnostics;
        diags.extend(parsed.diagnostics);
        // Formatting source with syntax errors would silently discard the broken parts,
        // so refuse rather than mangle the file.
        if diags.has_errors() {
            diags.sort_by_position();
            eprintln!("error: {path} has syntax errors and was not formatted");
            dz_diag::emit_to_stderr(&map, &diags);
            failed = true;
            continue;
        }

        let Some(style) = fmt_style(path) else {
            failed = true;
            continue;
        };
        let file = map.get(id);
        let formatted = match dz_fmt::format_checked(file, &parsed.ast, &lexed.comments, style) {
            Ok(text) => text,
            // The formatter's fault, not the file's, which is left as it is (T-0826).
            Err(why) => {
                eprintln!(
                    "error: {path} was not formatted: {why}. This is a fault in `dz fmt`; the \
                     file is unchanged"
                );
                failed = true;
                continue;
            }
        };

        if to_stdout {
            print!("{formatted}");
        } else if check {
            if formatted != file.text() {
                unformatted.push(path.to_owned());
            }
        } else if formatted != file.text() {
            if let Err(e) = std::fs::write(path, &formatted) {
                eprintln!("error: cannot write {path}: {e}");
                failed = true;
            } else {
                println!("formatted {path}");
            }
        }
    }

    if !unformatted.is_empty() {
        for p in &unformatted {
            println!("not formatted: {p}");
        }
        return ExitCode::FAILURE;
    }
    if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

fn report(map: &SourceMap, diags: &dz_diag::Diagnostics) -> ExitCode {
    if diags.is_empty() {
        return ExitCode::SUCCESS;
    }
    println!();
    dz_diag::emit_to_stderr(map, diags);
    if diags.has_errors() {
        eprintln!(
            "\n{} error{} emitted",
            diags.error_count(),
            if diags.error_count() == 1 { "" } else { "s" }
        );
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `DZ0415` on a clause that already says what it asks for was rewritten on every pass, and
    /// `dz fix` stopped at its last one saying there was more to fix (T-1374).
    #[test]
    fn a_fix_that_writes_what_is_there_changes_nothing() {
        let mut map = SourceMap::new();
        let file = map.add("a.dz", "fn a(w: &mut World) kills w {}\n".to_owned());
        let fix = |text: &str| dz_diag::Fix {
            title: "write the clause".to_owned(),
            edits: vec![dz_diag::Edit {
                file,
                span: dz_span::Span::new(20, 27),
                text: text.to_owned(),
            }],
            certain: true,
            revises_fix: false,
        };
        assert!(!changes_anything(&map, &fix("kills w")));
        assert!(changes_anything(&map, &fix("kills w.bus")));
    }
}
