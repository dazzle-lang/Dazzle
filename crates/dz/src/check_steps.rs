//! `dz check --steps`: what the reference check over simple instructions says (T-1394), beside
//! what `dz check` does. Not in the usage: it is for whoever works on it, and for
//! `tools/steps_compare.py`, which reads it for thousands of programs at a time.

use std::fmt::Write as _;
use std::process::ExitCode;
use std::time::{Duration, Instant};

use dz_flow::steps;
use dz_span::{FileId, Span};

use crate::cbuild::Compilers;
use crate::{analyse_for_build, lone};

/// Checks each of `paths`, a file or a project; one that is `@list` is a file of them, one to a
/// line. Of each, a line `= path`, then `old code file:line function` for each error `dz check`
/// gives, `new …` for each this one does, and `time`, in microseconds: `parts` is that of the
/// lowering and of the check, of the program's own bodies and then of `std`'s. `DZ_STEPS_TIMES`
/// tells the same of each body, on standard error. With `std`, what it says of
/// `std`'s own bodies is told too, as `std …`. With `states`, only the body of that name, and what
/// each slot views after each of its instructions.
pub fn cmd(
    path: &str,
    options: &dz_driver::BuildOptions,
    compilers: Compilers<'_>,
    with_std: bool,
    states: Option<&str>,
) -> ExitCode {
    let paths: Vec<String> = match path.strip_prefix('@') {
        Some(list) => match std::fs::read_to_string(list) {
            Ok(text) => text.lines().filter(|l| !l.is_empty()).map(str::to_owned).collect(),
            Err(e) => {
                eprintln!("error: `{list}`: {e}");
                return ExitCode::FAILURE;
            }
        },
        None => vec![path.to_owned()],
    };
    let mut any = false;
    for path in &paths {
        let folder = match lone::project_of(path) {
            Ok(Some(folder)) => folder.to_string_lossy().into_owned(),
            Ok(None) => path.clone(),
            Err(why) => {
                println!("= {path}\nnone {why}");
                continue;
            }
        };
        let said = one(&folder, options, compilers, with_std, states);
        any |= said.lines().any(|l| l.starts_with("new "));
        print!("= {path}\n{said}");
    }
    match any {
        true => ExitCode::FAILURE,
        false => ExitCode::SUCCESS,
    }
}

fn one(
    path: &str,
    options: &dz_driver::BuildOptions,
    compilers: Compilers<'_>,
    with_std: bool,
    states: Option<&str>,
) -> String {
    let analysis = analyse_for_build(path, options, compilers);
    let mut out = String::new();
    let (Some(hir), Some(table), Some(res)) =
        (&analysis.hir, &analysis.table, &analysis.resolution)
    else {
        for d in analysis.diags.iter().filter(|d| d.severity == dz_diag::Severity::Error) {
            let _ = writeln!(out, "old {} ?:0 ?", d.code.unwrap_or("-"));
        }
        out.push_str("none not checked\n");
        return out;
    };
    let line = |file: FileId, span: Span| match analysis.map.try_get(file) {
        Some(f) => {
            let name = f.name().replace('\\', "/");
            let name = name.rsplit('/').next().unwrap_or_default().to_owned();
            format!("{name}:{}", f.line_index(span.start as usize) + 1)
        }
        None => "?:0".to_owned(),
    };
    let name = |b: &dz_hir::Body| steps::print::owner_name(&b.owner, table, res).replace(' ', "_");
    // The function a place is in: the last that starts before it, for a body's span is its name's.
    let within = |file: FileId, span: Span| {
        let all = hir.bodies().map(|(_, b)| b);
        let before = all.filter(|b| b.file == file && b.span.start <= span.start);
        before.max_by_key(|b| b.span.start).map_or("?".to_owned(), name)
    };
    for d in analysis.diags.iter().filter(|d| d.severity == dz_diag::Severity::Error) {
        // Where memory lives is the placement's to say, and stays with it.
        let is_of_homes = d.message.contains(" owns to ")
            || d.message.contains(" owns, and its result does not say it lives there");
        let at = d.labels.iter().find(|l| l.primary).or(d.labels.first());
        let code = if is_of_homes { "home" } else { d.code.unwrap_or("-") };
        let _ = match at {
            Some(l) => {
                writeln!(out, "old {code} {} {}", line(l.file, l.span), within(l.file, l.span))
            }
            None => writeln!(out, "old {code} ?:0 ?"),
        };
    }
    let program = steps::ties::Program::of(hir, table, res);
    let mut diags = dz_diag::Diagnostics::default();
    let words = std::env::var_os("DZ_STEPS_WORDS").is_some();
    // Of the program's bodies and of `std`'s: the lowering, and the check.
    let mut times = [[Duration::ZERO; 2]; 2];
    let tell_times = std::env::var_os("DZ_STEPS_TIMES").is_some();
    for (_, body) in hir.bodies() {
        let own = analysis.map.try_get(body.file).is_some_and(|f| f.path().is_file());
        if !own && !with_std && states.is_none() {
            continue;
        }
        let of = name(body);
        if let Some(f) = states {
            if of != f {
                continue;
            }
            for b in body.with_closures() {
                out += &steps::ties::states(b, &program);
            }
        }
        for b in body.with_closures() {
            if std::env::var_os("DZ_STEPS_NAMES").is_some() {
                eprintln!("{of}");
            }
            // Lowered once more to time it: what is told is what `check` says, which is what `dz check`
            // asks, and it does more than check what is lowered here.
            let start = Instant::now();
            let lowered = steps::lower_body(b, hir, table, res);
            let lowering = start.elapsed();
            let start = Instant::now();
            let mut found = steps::ties::check(b, &program);
            found.dedup_by(|a, b| a.code == b.code && a.span == b.span);
            let checking = start.elapsed().saturating_sub(lowering);
            let of_whom = &mut times[usize::from(!own)];
            of_whom[0] += lowering;
            of_whom[1] += checking;
            if tell_times {
                let blocks: usize = lowered.iter().map(|s| s.blocks.len()).sum();
                eprintln!("{} {} {blocks} {of}", lowering.as_micros(), checking.as_micros());
            }
            if own && words {
                for d in steps::ties::tell(b, table, res, &found) {
                    diags.push(d);
                }
            }
            for f in found {
                let who = if own { "new" } else { "std" };
                let _ = writeln!(out, "{who} {} {} {of} {}", f.code, line(b.file, f.span), f.text);
            }
        }
    }
    // What a type has wrong by taking a trait's default is told at its `impl`.
    for (i, imp) in table.impls().iter().enumerate().filter(|_| states.is_none()) {
        let own = analysis.map.try_get(imp.file).is_some_and(|f| f.path().is_file());
        if !own && !with_std {
            continue;
        }
        let start = Instant::now();
        let found = steps::ties::check_impl(i, &program);
        if own {
            times[0][1] += start.elapsed();
        }
        if own && words {
            for d in steps::ties::tell_impl(i, &program, &found) {
                diags.push(d);
            }
        }
        for f in found {
            let who = if own { "new" } else { "std" };
            let of = steps::print::owner_name(&f.of, table, res).replace(' ', "_");
            let (at, f) = (line(imp.file, imp.span), f.finding);
            let _ = writeln!(out, "{who} {} {at} {of} for its type, {}", f.code, f.text);
        }
    }
    dz_diag::emit_to_stderr(&analysis.map, &diags);
    let _ = writeln!(out, "time {}", (times[0][0] + times[0][1]).as_micros());
    let [own, std] = times.map(|t| t.map(|t| t.as_micros()));
    let _ = writeln!(out, "parts own {} {} std {} {}", own[0], own[1], std[0], std[1]);
    out
}
