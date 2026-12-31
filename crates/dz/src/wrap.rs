//! The C++ wrappers' objects (T-0352): what lets the C output call a C++ library.
//!
//! For each C++ header a program imports, `dz_c` writes the wrappers over everything it
//! declares, one translation unit to each declaration (`dz_c::wrapper_units`), and this
//! compiles them with the C compiler's C++ mode, under the flags the header was read with.
//! They are kept in the project's `build/wrap/`, in a folder named for the module, the compiler
//! and its flags, so calling a function the program never called before compiles nothing, nor do
//! its tests after it; an object is compiled again only when its text or a header it read
//! changed (`native::up_to_date`), which one stamp says of a whole folder (`checked.rs`). The
//! link takes the objects of the wrappers the C names, so a declaration the library never
//! defines (ImGui's demo window, from a source the recipe leaves out) costs nothing until it is
//! called. That is why each has an object of its own: no linker leaves out one wrapper of an
//! object whose others it needs, and one that calls what is not defined fails the link.
//!
//! What every wrapper of a header reads first, the library's headers, is compiled once for
//! them all ([`Shared`], T-0765): parsed for each, it was nearly all of what a wrapper cost.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use dz_project::Workspace;

use crate::checked::Folder;
use crate::native::fnv1a;

/// One wrapper to compile.
struct Job {
    module: String,
    source: PathBuf,
    /// What `source` is to hold.
    text: String,
    object: PathBuf,
    /// When the stale object at `object` was written, if there is one.
    stale: Option<std::time::SystemTime>,
    /// Whether the C calls it, which makes its failing to compile an error.
    called: bool,
    /// What its module's units are compiled with.
    flags: Arc<Vec<String>>,
    /// The module's prelude, compiled, or `None` to compile it with this unit.
    shared: Option<Arc<Shared>>,
}

/// A module's prelude compiled for its units to be compiled over, for as long as this build
/// compiles them: it is tens of megabytes, and a build with few units to compile is quicker
/// without it ([`WORTH_SHARING`]).
struct Shared {
    /// The arguments that compile a unit over it.
    over: Vec<std::ffi::OsString>,
    /// What it was compiled from, for the stamp of every unit over it.
    inputs: String,
    /// The precompiled header, deleted once no unit needs it.
    file: PathBuf,
}

impl Drop for Shared {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.file);
    }
}

/// How many units of a module make its precompiled header worth its cost: ImGui's and Jolt's
/// was that of 8 or 9 units with clang and `cl`, and of 24 with GCC.
const WORTH_SHARING: usize = 20;

/// Where a wrapper that did not compile keeps what the compiler said, beside the object it
/// would have made: a header can declare what no wrapper passes yet (a `va_list`), and
/// that is an error only for a program that calls it.
///
/// Its stem is its own, so its stamp and its list of headers are too: sharing the object's, a
/// failure under an edited header said that the object of the header before was current
/// (T-0823).
fn failure_of(object: &Path) -> PathBuf {
    let stem = object.file_stem().unwrap_or_default().to_string_lossy();
    object.with_file_name(format!("{stem}-failed.txt"))
}

/// When the file at `path` was written, if there is one.
fn written(path: &Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(path).and_then(|m| m.modified()).ok()
}

/// Part of every folder's name: raised when what an earlier `dz` left in one cannot be
/// trusted. Before 2, a stamp could say that a stale object was current (T-0823). Before 3,
/// each unit held the text of the prelude it now includes.
const FORMAT: &str = "wrappers 3";

/// Compiles the wrappers of every C++ header the program imports, and returns the objects
/// the C in `c_sources` calls into, each with its header's module. `Ok(None)` when it imports
/// none.
pub fn build(
    ws: &Workspace,
    res: &dz_resolve::Resolution,
    cc: &str,
    c_dir: &Path,
    opt: &[String],
    cpp_standard: &str,
    c_sources: &[String],
) -> Result<Option<Vec<(String, PathBuf)>>, String> {
    use crate::toolchain::{define, include_dir, language, no_warnings, object_ext};
    let wrapped: Vec<_> = ws
        .modules()
        .filter_map(|m| m.foreign.as_ref().filter(|f| f.header.cpp).map(|f| (m, f)))
        .collect();
    if wrapped.is_empty() {
        return Ok(None);
    }
    // Every wrapper the C names: a word that starts `dzw_`.
    let mut called: HashSet<String> = HashSet::new();
    for text in c_sources {
        let bytes = text.as_bytes();
        let mut i = 0;
        while let Some(at) = text[i..].find("dzw_") {
            let start = i + at;
            let fresh = start == 0
                || !(bytes[start - 1].is_ascii_alphanumeric() || bytes[start - 1] == b'_');
            let mut end = start;
            while end < bytes.len() && (bytes[end].is_ascii_alphanumeric() || bytes[end] == b'_') {
                end += 1;
            }
            if fresh {
                called.insert(text[start..end].to_owned());
            }
            i = end.max(start + 1);
        }
    }
    // A library's wrappers are compiled under the flags its header was read with, the
    // importing module's, not the whole program's: a program that added a recipe of its own
    // compiled every other library's wrappers again (T-0757).
    let flags_over = |cpp: &dz_project::CppFlags| {
        let mut flags: Vec<String> = language(cc, false, cpp_standard);
        flags.extend(opt.iter().cloned());
        // The library's headers are not the project's to fix, nor are the casts a wrapper
        // makes between `void*` and what it points at; a mistake in a wrapper is an error,
        // not a warning.
        flags.push(no_warnings(cc));
        flags.extend(cpp.defines.iter().map(|d| define(cc, d)));
        flags.extend(cpp.include_dirs.iter().map(|d| include_dir(cc, d)));
        flags
    };
    let tool = crate::fresh::tool_line(cc).unwrap_or_default();
    let ext = object_ext(cc);

    // Every unit, then one check of them all: they read the same headers, which are looked up
    // once (T-0756).
    struct Unit<'a> {
        module: &'a str,
        source: PathBuf,
        object: PathBuf,
        calls: bool,
        text: String,
        /// Which of `wrapped` it is of.
        of: usize,
    }
    struct Prelude {
        dir: PathBuf,
        flags: Arc<Vec<String>>,
        header: PathBuf,
        text: String,
    }
    let elsewhere = dz_c::wrapped_elsewhere(ws, res);
    let mut units: Vec<Unit> = Vec::new();
    let mut preludes: Vec<Prelude> = Vec::new();
    for (module, foreign) in &wrapped {
        let flags = Arc::new(flags_over(&foreign.flags));
        let mut key = Vec::new();
        // A fetched library's folder has its commit in its name, which says what the headers
        // there hold, so no stamp lists them (`stamp`).
        for part in [FORMAT, cc, &tool].into_iter().chain(flags.iter().map(String::as_str)) {
            key.extend_from_slice(part.as_bytes());
            key.push(0);
        }
        let dir = crate::shared::wrap_dir(c_dir, &module.name, &format!("{:016x}", fnv1a(&key)));
        let wrappers = dz_c::wrapper_units(&module.name, &foreign.header, |i| {
            elsewhere.contains(&(module.id, i))
        });
        let prelude = format!("prelude-{:016x}.hpp", fnv1a(wrappers.prelude.as_bytes()));
        for unit in wrappers.units {
            // The prelude by its name, which is of its text, so a unit's own name is too.
            let text = format!("#include \"{prelude}\"\n{}", unit.text);
            let stem = format!("{}-{:016x}", unit.name, fnv1a(text.as_bytes()));
            // A unit of layout checks only is compiled, to check them, and never linked.
            let calls = unit.symbols.iter().any(|s| called.contains(s));
            units.push(Unit {
                module: &module.name,
                source: dir.join(format!("{stem}.cpp")),
                object: dir.join(format!("{stem}.{ext}")),
                calls,
                text,
                of: preludes.len(),
            });
        }
        let header = dir.join(prelude);
        preludes.push(Prelude { dir, flags, header, text: wrappers.prelude });
    }
    let lookups = crate::native::Lookups::default();
    // What each folder's stamp says, and for what it does not, the objects' own (T-0758), which
    // are then in the folder's for the next build. An object goes before a failure to make it.
    let mut names: Vec<HashSet<String>> = preludes.iter().map(|_| HashSet::new()).collect();
    for unit in &units {
        for path in [unit.object.clone(), failure_of(&unit.object)] {
            names[unit.of].extend(path.file_name().map(|n| n.to_string_lossy().into_owned()));
        }
    }
    let mut folders: Vec<Folder> = std::thread::scope(|scope| {
        let opened: Vec<_> = (preludes.iter().zip(&names))
            .map(|(p, names)| scope.spawn(|| Folder::open(&p.dir, names, &lookups)))
            .collect();
        opened
            .into_iter()
            .map(|f| f.join().unwrap_or_else(|panic| std::panic::resume_unwind(panic)))
            .collect()
    });
    let told = |unit: &Unit| {
        let (folder, failure) = (&folders[unit.of], failure_of(&unit.object));
        folder.holds(&unit.object) || folder.holds(&failure) && !folder.has(&unit.object)
    };
    let own: Vec<bool> = units.iter().map(|u| !told(u)).collect();
    let paths: Vec<PathBuf> =
        units.iter().zip(&own).filter(|(_, own)| **own).map(|(u, _)| u.object.clone()).collect();
    let mut stamps = crate::native::all_current(&paths, &lookups).into_iter();

    let mut objects = Vec::new();
    let mut jobs: Vec<Vec<Job>> = preludes.iter().map(|_| Vec::new()).collect();
    let mut refused = None;
    for (unit, own) in units.into_iter().zip(own) {
        if unit.calls {
            objects.push((unit.module.to_owned(), unit.object.clone()));
        }
        let folder = &mut folders[unit.of];
        if own {
            if let Some(stamp) = stamps.next().flatten() {
                folder.add(&unit.object, &unit.source, &stamp);
                continue;
            }
        } else if folder.holds(&unit.object) {
            continue;
        }
        let failure = failure_of(&unit.object);
        let failed = !own || {
            let stamp = crate::native::current_in(&failure, &lookups);
            stamp.map(|s| folder.add(&failure, &unit.source, &s)).is_some()
        };
        if failed {
            if unit.calls && refused.is_none() {
                let said = std::fs::read_to_string(&failure).unwrap_or_default();
                refused = Some(not_compiled(&unit.source, unit.module, &said));
            }
            continue;
        }
        jobs[unit.of].push(Job {
            module: unit.module.to_owned(),
            source: unit.source,
            text: unit.text,
            stale: written(&unit.object),
            object: unit.object,
            called: unit.calls,
            flags: preludes[unit.of].flags.clone(),
            shared: None,
        });
    }
    folders.iter().for_each(Folder::save);
    if let Some(said) = refused {
        return Err(said);
    }
    let gcc = jobs.iter().any(|j| j.len() >= WORTH_SHARING) && crate::build::is_gcc(cc);
    for (prelude, jobs) in preludes.iter().zip(&jobs) {
        let Some(first) = jobs.first() else { continue };
        let (module, n) = (&first.module, jobs.len());
        eprintln!("   wrapping {module} ({n} file{})", if n == 1 { "" } else { "s" });
        crate::shared::write(&prelude.header, prelude.text.as_bytes())
            .map_err(|e| format!("cannot write {}: {e}", prelude.header.display()))?;
    }
    std::thread::scope(|scope| {
        for (prelude, jobs) in preludes.iter().zip(&mut jobs) {
            if jobs.len() >= WORTH_SHARING {
                scope.spawn(move || {
                    let shared = share(cc, gcc, &prelude.header, &prelude.flags).map(Arc::new);
                    jobs.iter_mut().for_each(|j| j.shared = shared.clone());
                });
            }
        }
    });
    run(cc, jobs.into_iter().flatten().collect())?;
    if crate::toolchain::is_msvc(cc) {
        let mut with: Vec<(String, PathBuf)> = Vec::new();
        for (module, object) in &objects {
            for of in shared_objects(object) {
                if !with.iter().any(|(_, o)| *o == of) {
                    with.push((module.clone(), of));
                }
            }
        }
        objects.extend(with);
    }
    Ok(Some(objects))
}

/// Compiles a module's prelude, `header`, for its units to be compiled over. `None` when that
/// fails: each unit is then compiled with it, and says what is wrong.
fn share(cc: &str, gcc: bool, header: &Path, flags: &[String]) -> Option<Shared> {
    discard_abandoned(header.parent()?);
    // Named for this build: another may be compiling the same prelude, and `cl.exe` tells
    // two of them apart by these names where one program links wrappers over both.
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).ok()?;
    let id = format!("{}.{:x}", std::process::id(), since.as_nanos());
    let beside = |ext: &str| {
        let stem = header.file_stem().unwrap_or_default().to_string_lossy();
        header.with_file_name(format!("{stem}.{id}.{ext}"))
    };
    let (to, source, depfile) = (beside("hpp.gch"), beside("cpp"), beside("d"));
    let object = beside(crate::toolchain::object_ext(cc));
    let msvc = crate::toolchain::is_msvc(cc);
    if msvc {
        let name = header.file_name()?.to_string_lossy();
        std::fs::write(&source, format!("#include \"{name}\"\n")).ok()?;
    }
    let precompiled =
        crate::toolchain::Precompiled { header, to: &to, source: &source, object: &object };
    let began = std::time::SystemTime::now();
    let compiled = crate::toolchain::command(cc)
        .args(flags)
        .args(precompiled.compile(cc, gcc, &depfile))
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success());
    // Every unit's stamp names the source it is of, not the one `cl.exe` was given here.
    let read = crate::native::listed(&depfile).filter(|_| compiled).map(|mut read| {
        read.retain(|p| *p != source);
        read
    });
    let _ = std::fs::remove_file(&source);
    let _ = std::fs::remove_file(&depfile);
    // Owned by now, so whatever was written is deleted if this gives up.
    let mut shared =
        Shared { over: precompiled.over(cc, gcc), inputs: String::new(), file: to.clone() };
    // Nor when a header was edited meanwhile: which of the two texts it holds is not known.
    let lines = read.and_then(|r| crate::native::stamp_lines(&r, began, of_no_checkout));
    let Some(mut lines) = lines else {
        let _ = std::fs::remove_file(&object);
        return None;
    };
    if msvc {
        // And the object to link with it, without which it is compiled again.
        let now = std::time::SystemTime::now();
        lines += &crate::native::stamp_lines(&[object], now, |_| true)?;
    }
    shared.inputs = lines;
    Some(shared)
}

/// Deletes the precompiled headers a build that was stopped left in `dir`: none is used for
/// an hour.
fn discard_abandoned(dir: &Path) {
    let hour = std::time::Duration::from_secs(60 * 60);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let path = entry.path();
        if path.extension().is_some_and(|e| e == "gch")
            && written(&path).and_then(|w| w.elapsed().ok()).is_some_and(|age| age > hour)
        {
            let _ = std::fs::remove_file(&path);
        }
    }
}

/// The preludes' objects that `cl.exe` wants linked with `object`, which its stamp names
/// ([`share`]).
fn shared_objects(object: &Path) -> Vec<PathBuf> {
    // Another build may have put the object there and be about to stamp it (`run`).
    let start = std::time::Instant::now();
    let read = loop {
        match crate::native::stamped(object) {
            None if start.elapsed() < std::time::Duration::from_secs(2) => {
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            read => break read.unwrap_or_default(),
        }
    };
    let prelude = |p: &PathBuf| {
        p.extension() == object.extension()
            && p.file_name().is_some_and(|n| n.to_string_lossy().starts_with("prelude-"))
    };
    read.into_iter().filter(prelude).collect()
}

/// Compiles `jobs`, as many at once as there are cores, and stops at the first that fails.
///
/// A thread to each, which does all of a unit's work: a compile over a shared prelude is short
/// enough that writing the sources, starting the compilers and stamping the objects from one
/// thread kept the others waiting (T-0765).
fn run(cc: &str, jobs: Vec<Job>) -> Result<(), String> {
    let threads = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let next = AtomicUsize::new(0);
    // The one that comes first among the jobs, of those that failed at once.
    let failed: Mutex<Option<(usize, String)>> = Mutex::new(None);
    std::thread::scope(|scope| {
        for _ in 0..threads.min(jobs.len()) {
            scope.spawn(|| loop {
                if failed.lock().unwrap_or_else(|e| e.into_inner()).is_some() {
                    break;
                }
                let i = next.fetch_add(1, Ordering::Relaxed);
                let Some(job) = jobs.get(i) else { break };
                if let Err(said) = compile(cc, job) {
                    let mut failed = failed.lock().unwrap_or_else(|e| e.into_inner());
                    if !failed.as_ref().is_some_and(|(first, _)| *first < i) {
                        *failed = Some((i, said));
                    }
                }
            });
        }
    });
    match failed.into_inner().unwrap_or_else(|e| e.into_inner()) {
        Some((_, said)) => Err(said),
        None => Ok(()),
    }
}

/// Compiles one unit. An error is what stops the build: a unit the C calls that does not
/// compile, or an object that cannot be written.
fn compile(cc: &str, job: &Job) -> Result<(), String> {
    crate::shared::write(&job.source, job.text.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", job.source.display()))?;
    // With its prelude when it does not compile over the shared one, so that whether it
    // compiles, and what the compiler says, never depend on how many were compiled at once.
    if let Some(shared) = &job.shared {
        if compile_over(cc, job, Some(shared))?.is_none() {
            return Ok(());
        }
    }
    let Some(said) = compile_over(cc, job, None)? else { return Ok(()) };
    if job.called {
        return Err(not_compiled(&job.source, &job.module, &said));
    }
    Ok(())
}

/// Compiles one unit, over its module's compiled prelude or with it, beside its object, and
/// renames it onto that, since another build may be compiling the same one. `Some` is what the
/// compiler said of a unit it refused.
fn compile_over(
    cc: &str,
    job: &Job,
    shared: Option<&Arc<Shared>>,
) -> Result<Option<String>, String> {
    let msvc = crate::toolchain::is_msvc(cc);
    let temp = crate::shared::temp_of(&job.object);
    // One over a compiled prelude read what that did, which was listed then.
    let depfile = temp.with_extension("d");
    let list = shared.is_none().then_some(depfile.as_path());
    let began = std::time::SystemTime::now();
    let out = crate::toolchain::command(cc)
        .args(job.flags.iter())
        .args(shared.iter().flat_map(|s| &s.over))
        .args(crate::toolchain::compile_one(cc, &job.source, &temp, list))
        .stdin(Stdio::null())
        .stdout(if msvc { Stdio::piped() } else { Stdio::null() })
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|child| child.wait_with_output())
        .map_err(|e| format!("cannot run `{cc}`: {e}"))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&temp);
        let said = crate::toolchain::complaints(cc, &out);
        if shared.is_none() {
            // Remembered with the headers it read, which every compiler lists though the
            // compile fails, so that a header mended is tried again (T-0823). Without the
            // list, as when a header is not there, it is tried again each time.
            let failure = failure_of(&job.object);
            let _ = std::fs::remove_file(failure.with_extension("stamp"));
            let listed = crate::shared::rename(&depfile, &failure.with_extension("d")).is_ok();
            if listed && crate::shared::write(&failure, said.as_bytes()).is_ok() {
                stamp(&job.source, &failure, began);
            }
            let _ = std::fs::remove_file(&depfile);
        }
        return Ok(Some(said));
    }
    if shared.is_none() {
        let _ = crate::shared::rename(&depfile, &job.object.with_extension("d"));
    }
    // Another build compiling the same wrapper may have put it there first, from the same text
    // and headers, and may be linking it, which Windows refuses to replace under. The object
    // found stale is not that one: its name does not say which headers it is of, and it is
    // replaced (T-0823).
    let by_another = || written(&job.object).is_some_and(|w| Some(w) != job.stale);
    let mut kept = by_another();
    let mut placed = Ok(());
    if !kept {
        // The old stamp first: stopped between the two, the new object would be taken for the
        // old one if the header were put back.
        let _ = std::fs::remove_file(job.object.with_extension("stamp"));
        placed = crate::shared::rename(&temp, &job.object);
        kept = placed.is_err() && by_another();
    }
    // Never left behind, whatever happened: until T-0507 a failed rename left both in the
    // shared folder.
    let _ = std::fs::remove_file(&depfile);
    let _ = std::fs::remove_file(&temp);
    match placed {
        Err(e) if !kept => return Err(format!("cannot write {}: {e}", job.object.display())),
        _ => {}
    }
    match shared {
        // The other build's object is over its own prelude, which its stamp names.
        Some(_) if kept && msvc => {}
        Some(shared) => {
            crate::native::write_stamp_over(&job.source, &job.object, &shared.inputs);
        }
        None => stamp(&job.source, &job.object, began),
    }
    Ok(None)
}

/// What a wrapper was compiled from, but for a fetched library's headers: they are never edited,
/// and their folder, whose name has their commit, is in the name of the wrapper's own.
fn stamp(source: &Path, object: &Path, began: std::time::SystemTime) {
    crate::native::write_stamp_of(source, object, began, of_no_checkout);
}

fn of_no_checkout(path: &Path) -> bool {
    dz_project::fetch::within_checkout(path).is_none()
}

fn not_compiled(source: &Path, module: &str, said: &str) -> String {
    format!(
        "the C++ wrapper {} over `{module}` did not compile; this is a bug in dz (T-0352):\n{}",
        source.display(),
        said.trim_end()
    )
}
