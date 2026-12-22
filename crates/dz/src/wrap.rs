//! The C++ wrappers' objects (T-0352): what lets the C output call a C++ library.
//!
//! For each C++ header a program imports, `dz_c` writes the wrappers over everything it
//! declares, one translation unit to each declaration (`dz_c::wrapper_units`), and this
//! compiles them with the C compiler's C++ mode, under the flags the header was read with.
//! They are kept in the per-user cache, in a folder named for the compiler, its flags and
//! the module, so another project importing the same library, or this one after calling a
//! function it never called before, compiles nothing; an object is compiled again only when
//! its text or a header it read changed (`native::up_to_date`). The link takes the objects
//! of the wrappers the C names, so a declaration the library never defines (ImGui's demo
//! window, from a source the recipe leaves out) costs nothing until it is called.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::process::Stdio;

use dz_project::Workspace;

use crate::native::fnv1a;

/// One wrapper to compile.
struct Job {
    module: String,
    source: PathBuf,
    object: PathBuf,
    /// When the stale object at `object` was written, if there is one.
    stale: Option<std::time::SystemTime>,
    /// Whether the C calls it, which makes its failing to compile an error.
    called: bool,
    /// What its module's units are compiled with.
    flags: std::sync::Arc<Vec<String>>,
}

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
/// trusted. Before 2, a stamp could say that a stale object was current (T-0823).
const FORMAT: &str = "wrappers 2";

/// Compiles the wrappers of every C++ header the program imports, and returns the objects
/// the C in `c_sources` calls into, each with its header's module. `Ok(None)` when it imports
/// none.
pub fn build(
    ws: &Workspace,
    cc: &str,
    build_dir: &Path,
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
    // importing module's, not the whole program's: the program's own folders in the key made
    // every project over a binding compile its wrappers again, and every program that added
    // a recipe of its own (T-0757).
    let flags_over = |cpp: &dz_project::CppFlags, dirs: &[PathBuf]| {
        let mut flags: Vec<String> = language(cc, false, cpp_standard);
        flags.extend(opt.iter().cloned());
        // The library's headers are not the project's to fix, nor are the casts a wrapper
        // makes between `void*` and what it points at; a mistake in a wrapper is an error,
        // not a warning.
        flags.push(no_warnings(cc));
        flags.extend(cpp.defines.iter().map(|d| define(cc, d)));
        flags.extend(dirs.iter().map(|d| include_dir(cc, d)));
        flags
    };
    let tool = crate::fresh::tool_line(cc).unwrap_or_default();
    let ext = object_ext(cc);

    // Every unit, then one check of them all: their stamps name the same headers, which are
    // looked up once (T-0756), and read on every core.
    struct Unit<'a> {
        module: &'a str,
        source: PathBuf,
        object: PathBuf,
        calls: bool,
        text: String,
        flags: std::sync::Arc<Vec<String>>,
    }
    let mut units: Vec<Unit> = Vec::new();
    for (module, foreign) in &wrapped {
        let flags = std::sync::Arc::new(flags_over(&foreign.flags, &foreign.flags.include_dirs));
        let mut key = Vec::new();
        // A fetched library's folders are named here without the project that fetched it, so
        // that every project over a library shares its wrappers (T-0782). The name has the
        // commit, which says what the headers there hold, so no stamp lists them (`stamp`).
        let dirs = foreign.flags.include_dirs.iter();
        let dirs = dirs.map(|d| dz_project::fetch::within_checkout(d).unwrap_or_else(|| d.clone()));
        let flags_key = flags_over(&foreign.flags, &dirs.collect::<Vec<_>>());
        for part in [FORMAT, cc, &tool, &module.name]
            .into_iter()
            .chain(flags_key.iter().map(String::as_str))
        {
            key.extend_from_slice(part.as_bytes());
            key.push(0);
        }
        let dir = crate::shared::wrap_dir(build_dir, &format!("{:016x}", fnv1a(&key)));
        for unit in dz_c::wrapper_units(&module.name, &foreign.header) {
            let stem = format!("{}-{:016x}", unit.name, fnv1a(unit.text.as_bytes()));
            // A unit of layout checks only is compiled, to check them, and never linked.
            let calls = unit.symbols.iter().any(|s| called.contains(s));
            units.push(Unit {
                module: &module.name,
                source: dir.join(format!("{stem}.cpp")),
                object: dir.join(format!("{stem}.{ext}")),
                calls,
                text: unit.text,
                flags: flags.clone(),
            });
        }
    }
    let lookups = crate::native::Lookups::default();
    let paths: Vec<PathBuf> = units.iter().map(|u| u.object.clone()).collect();
    let fresh = crate::native::all_up_to_date(&paths, &lookups);

    let mut objects = Vec::new();
    let mut jobs = Vec::new();
    let mut stale: Vec<(&str, usize)> = Vec::new();
    for (unit, fresh) in units.into_iter().zip(fresh) {
        if unit.calls {
            objects.push((unit.module.to_owned(), unit.object.clone()));
        }
        if fresh {
            continue;
        }
        let failure = failure_of(&unit.object);
        if crate::native::up_to_date_in(&failure, &lookups) {
            if unit.calls {
                let said = std::fs::read_to_string(&failure).unwrap_or_default();
                return Err(not_compiled(&unit.source, unit.module, &said));
            }
            continue;
        }
        if let Err(e) = crate::shared::write(&unit.source, unit.text.as_bytes()) {
            return Err(format!("cannot write {}: {e}", unit.source.display()));
        }
        match stale.last_mut() {
            Some((m, n)) if *m == unit.module => *n += 1,
            _ => stale.push((unit.module, 1)),
        }
        jobs.push(Job {
            module: unit.module.to_owned(),
            source: unit.source,
            stale: written(&unit.object),
            object: unit.object,
            called: unit.calls,
            flags: unit.flags,
        });
    }
    for (module, n) in stale {
        eprintln!("   wrapping {module} ({n} file{})", if n == 1 { "" } else { "s" });
    }
    run(cc, jobs)?;
    Ok(Some(objects))
}

/// Compiles `jobs`, as many at once as there are cores. Each is compiled beside its object
/// and renamed onto it, since another build may be compiling the same one.
fn run(cc: &str, jobs: Vec<Job>) -> Result<(), String> {
    let limit = std::thread::available_parallelism().map(|n| n.get()).unwrap_or(4);
    let mut pending = jobs.into_iter();
    let mut running = Vec::new();
    let mut failed: Option<String> = None;
    loop {
        while running.len() < limit && failed.is_none() {
            let Some(job) = pending.next() else { break };
            let temp = crate::shared::temp_of(&job.object);
            let one =
                crate::toolchain::compile_one(cc, &job.source, &temp, &temp.with_extension("d"));
            let stdout = if crate::toolchain::is_msvc(cc) { Stdio::piped() } else { Stdio::null() };
            let child = crate::toolchain::command(cc)
                .args(job.flags.iter())
                .args(one)
                .stdout(stdout)
                .stderr(Stdio::piped())
                .spawn()
                .map_err(|e| format!("cannot run `{cc}`: {e}"))?;
            running.push((job, temp, child));
        }
        if running.is_empty() {
            break;
        }
        let (job, temp, child) = running.remove(0);
        match child.wait_with_output() {
            Ok(out) if out.status.success() => {
                let depfile = temp.with_extension("d");
                let _ = crate::shared::rename(&depfile, &job.object.with_extension("d"));
                // Another build compiling the same wrapper may have put it there first, from
                // the same text and headers, and may be linking it, which Windows refuses to
                // replace under. The object found stale is not that one: its name does not say
                // which headers it is of, and it is replaced (T-0823).
                let by_another = || written(&job.object).is_some_and(|w| Some(w) != job.stale);
                let placed = if by_another() {
                    Ok(())
                } else {
                    // The old stamp first: stopped between the two, the new object would be
                    // taken for the old one if the header were put back.
                    let _ = std::fs::remove_file(job.object.with_extension("stamp"));
                    crate::shared::rename(&temp, &job.object)
                };
                // Never left behind, whatever happened: until T-0507 a failed rename left
                // both in the shared folder.
                let _ = std::fs::remove_file(&depfile);
                let _ = std::fs::remove_file(&temp);
                if let Err(e) = placed {
                    if !by_another() {
                        failed.get_or_insert(format!("cannot write {}: {e}", job.object.display()));
                        continue;
                    }
                }
                stamp(&job.source, &job.object);
            }
            Ok(out) => {
                let _ = std::fs::remove_file(&temp);
                let said = crate::toolchain::complaints(cc, &out);
                let failure = failure_of(&job.object);
                // Remembered with the headers it read, which every compiler lists though the
                // compile fails, so that a header mended is tried again (T-0823). Without the
                // list, as when a header is not there, it is tried again each time.
                let depfile = temp.with_extension("d");
                let _ = std::fs::remove_file(failure.with_extension("stamp"));
                let listed = crate::shared::rename(&depfile, &failure.with_extension("d")).is_ok();
                if listed && crate::shared::write(&failure, said.as_bytes()).is_ok() {
                    stamp(&job.source, &failure);
                }
                let _ = std::fs::remove_file(&depfile);
                if job.called {
                    failed.get_or_insert(not_compiled(&job.source, &job.module, &said));
                }
            }
            Err(e) => {
                failed.get_or_insert(format!("cannot run `{cc}`: {e}"));
            }
        }
    }
    match failed {
        Some(f) => Err(f),
        None => Ok(()),
    }
}

/// What a wrapper was compiled from, but for a fetched library's headers: those are in one
/// project's folder, which may be deleted while others use the wrapper, and its key names their
/// commit.
fn stamp(source: &Path, object: &Path) {
    crate::native::write_stamp_of(source, object, |p| {
        dz_project::fetch::within_checkout(p).is_none()
    });
}

fn not_compiled(source: &Path, module: &str, said: &str) -> String {
    format!(
        "the C++ wrapper {} over `{module}` did not compile; this is a bug in dz (T-0352):\n{}",
        source.display(),
        said.trim_end()
    )
}
