//! The profiler's report (T-0510, spec §16.7): what a program built with `--profile` wrote
//! at exit, as JSON, read again and written as text for a person or an agent to read.
//!
//! The program writes one entry per function it timed. A generic function's instances are
//! each timed on their own and share a name, so they are added up here, by the name and the
//! line. Times are what the runtime measured, less what timing each call cost its caller.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// How many functions each table of the text report lists.
const SHOWN: usize = 30;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Function {
    pub name: String,
    pub file: String,
    pub line: u64,
    pub calls: u64,
    pub self_ns: u64,
    pub total_ns: u64,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub wall_ns: u64,
    pub peak_memory_kib: u64,
    pub page_faults: u64,
    pub threads: u64,
    pub timed_calls: u64,
    pub call_cost_ns: f64,
    /// How many runs were added up: one, but `dz test` adds up every test's.
    pub runs: u64,
    pub functions: Vec<Function>,
}

impl Report {
    pub fn parse(text: &str) -> Result<Report, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not a profile: {e}"))?;
        if v.get("dz_profile").and_then(Value::as_u64) != Some(1) {
            return Err("not a profile written by a Dazzle program".to_owned());
        }
        let n = |key: &str| v.get(key).and_then(Value::as_u64).unwrap_or(0);
        let mut r = Report {
            wall_ns: n("wall_ns"),
            peak_memory_kib: n("peak_memory_kib"),
            page_faults: n("page_faults"),
            threads: n("threads"),
            timed_calls: n("timed_calls"),
            call_cost_ns: v.get("call_cost_ns").and_then(Value::as_f64).unwrap_or(0.0),
            runs: 1,
            functions: Vec::new(),
        };
        for f in v.get("functions").and_then(Value::as_array).into_iter().flatten() {
            let s = |key: &str| f.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            let n = |key: &str| f.get(key).and_then(Value::as_u64).unwrap_or(0);
            r.functions.push(Function {
                name: s("name"),
                file: s("file"),
                line: n("line"),
                calls: n("calls"),
                self_ns: n("self_ns"),
                total_ns: n("total_ns"),
            });
        }
        r.merge_instances();
        Ok(r)
    }

    /// Each function once: a generic's instances, which share its name and line, added up.
    fn merge_instances(&mut self) {
        let mut by: std::collections::HashMap<(String, String, u64), usize> =
            std::collections::HashMap::new();
        let mut out: Vec<Function> = Vec::new();
        for f in self.functions.drain(..) {
            match by.get(&(f.name.clone(), f.file.clone(), f.line)) {
                Some(&i) => {
                    out[i].calls += f.calls;
                    out[i].self_ns += f.self_ns;
                    out[i].total_ns += f.total_ns;
                }
                None => {
                    by.insert((f.name.clone(), f.file.clone(), f.line), out.len());
                    out.push(f);
                }
            }
        }
        self.functions = out;
    }

    /// Another run's report added to this one: `dz test`'s, one run per test.
    pub fn add(&mut self, other: Report) {
        self.wall_ns += other.wall_ns;
        self.peak_memory_kib = self.peak_memory_kib.max(other.peak_memory_kib);
        self.page_faults += other.page_faults;
        self.threads = self.threads.max(other.threads);
        let calls = self.timed_calls + other.timed_calls;
        if calls != 0 {
            self.call_cost_ns = (self.call_cost_ns * self.timed_calls as f64
                + other.call_cost_ns * other.timed_calls as f64)
                / calls as f64;
        }
        self.timed_calls = calls;
        self.runs += other.runs;
        self.functions.extend(other.functions);
        self.merge_instances();
    }

    /// The report as text: the run, then the functions by their own time and by their time
    /// with what they call.
    pub fn text(&self, program: &str) -> String {
        let mut out = String::new();
        let runs =
            if self.runs > 1 { format!(", {} runs added up", self.runs) } else { String::new() };
        let _ = writeln!(
            out,
            "profile of {program}: {} wall, about {} without the profiler; {} thread{}, peak \
             memory {}, {} page faults{runs}",
            ms(self.wall_ns),
            ms(self.untimed_ns()),
            self.threads,
            if self.threads == 1 { "" } else { "s" },
            mib(self.peak_memory_kib),
            self.page_faults,
        );
        let _ = writeln!(
            out,
            "{} calls timed, each costing its caller about {:.1} ns, which the times leave out",
            self.timed_calls, self.call_cost_ns
        );
        out.push_str(
            "a function of under 40 expressions, or `#[inline]`, is counted in its caller's time, \
             as the C compiler inlines it\n",
        );
        let mut by_self: Vec<&Function> = self.functions.iter().collect();
        by_self.sort_by(|a, b| b.self_ns.cmp(&a.self_ns).then(a.name.cmp(&b.name)));
        self.table(&mut out, "by own time", &by_self);
        let mut by_total: Vec<&Function> = self.functions.iter().collect();
        by_total.sort_by(|a, b| b.total_ns.cmp(&a.total_ns).then(a.name.cmp(&b.name)));
        self.table(&mut out, "by time with what they call", &by_total);
        out
    }

    /// How long the run would have taken untimed: its wall time less what timing each call
    /// cost, and never less than the longest a function took. The tables' percentages are
    /// of it, so a function that took all of the program's own time shows 100%.
    pub fn untimed_ns(&self) -> u64 {
        let cost = (self.timed_calls as f64 * self.call_cost_ns) as u64;
        let longest = self.functions.iter().map(|f| f.total_ns).max().unwrap_or(0);
        self.wall_ns.saturating_sub(cost).max(longest)
    }

    fn table(&self, out: &mut String, title: &str, rows: &[&Function]) {
        let _ = writeln!(out, "\n{title}:");
        let _ = writeln!(
            out,
            "  {:>10} {:>6} {:>10} {:>6} {:>11}  function",
            "own", "%", "total", "%", "calls"
        );
        let base = self.untimed_ns();
        let pct = |ns: u64| if base == 0 { 0.0 } else { 100.0 * ns as f64 / base as f64 };
        for f in rows.iter().take(SHOWN) {
            let _ = writeln!(
                out,
                "  {:>10} {:>5.1}% {:>10} {:>5.1}% {:>11}  {}  {}:{}",
                ms(f.self_ns),
                pct(f.self_ns),
                ms(f.total_ns),
                pct(f.total_ns),
                f.calls,
                f.name,
                f.file,
                f.line
            );
        }
        if rows.len() > SHOWN {
            let _ = writeln!(out, "  … and {} more, in the JSON", rows.len() - SHOWN);
        }
    }
}

fn ms(ns: u64) -> String {
    format!("{:.2} ms", ns as f64 / 1e6)
}

fn mib(kib: u64) -> String {
    format!("{:.1} MiB", kib as f64 / 1024.0)
}

/// Where a program built in `project` writes its profile: `build/profile/<name>.json`, or
/// what `DZ_PROFILE_OUT` names when it runs.
pub fn path_for(project: &Path, program: &str) -> PathBuf {
    match std::env::var_os("DZ_PROFILE_OUT") {
        Some(p) if !p.is_empty() => PathBuf::from(p),
        _ => project.join("build").join("profile").join(format!("{program}.json")),
    }
}

/// After a profiled run: the report written as text beside the JSON, and where it is said on
/// standard error, with the functions that took the most of their own time, so a person or
/// an agent sees at once where to look.
pub fn after_run(json: &Path, program: &str) {
    // A program that ended, or panicked, before it ran a timed function, a static's
    // initialiser's panic among them, has nothing to report, and writes nothing.
    if !json.exists() {
        eprintln!("profile: {program} ended before it ran a timed function, so it has no profile");
        return;
    }
    let report = match std::fs::read_to_string(json) {
        Ok(text) => Report::parse(&text),
        Err(e) => Err(format!("cannot read {}: {e}", json.display())),
    };
    match report {
        Ok(r) => write_text(&r, json, program),
        Err(e) => eprintln!("profile: {e}"),
    }
}

/// `r` written as text beside `json`, and the top of it on standard error.
pub fn write_text(r: &Report, json: &Path, program: &str) {
    let text = r.text(program);
    let txt = json.with_extension("txt");
    if let Err(e) = std::fs::write(&txt, &text) {
        eprintln!("profile: cannot write {}: {e}", txt.display());
        return;
    }
    // The run's lines and the first table's first five functions.
    let top: Vec<&str> = text.lines().take(3 + 3 + 5).collect();
    eprintln!("{}\n  …\nprofile written to {}", top.join("\n"), txt.display());
}

/// `dz profile <file.json>`: a profile read again and printed as text.
pub fn command(args: &[String]) -> std::process::ExitCode {
    let Some(file) = args.first() else {
        eprintln!("error: `dz profile` needs a profile: `dz profile build/profile/game.json`");
        return std::process::ExitCode::FAILURE;
    };
    let path = Path::new(file);
    let report = match std::fs::read_to_string(path) {
        Ok(text) => Report::parse(&text),
        Err(e) => Err(format!("cannot read {file}: {e}")),
    };
    match report {
        Ok(r) => {
            let program = path.file_stem().and_then(|s| s.to_str()).unwrap_or("program");
            print!("{}", r.text(program));
            std::process::ExitCode::SUCCESS
        }
        Err(e) => {
            eprintln!("error: {e}");
            std::process::ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ONE: &str = r#"{
  "dz_profile": 1, "wall_ns": 2000000, "peak_memory_kib": 2048, "page_faults": 10,
  "threads": 1, "timed_calls": 5, "call_cost_ns": 10.0,
  "functions": [
    {"name": "game::main", "file": "src/main.dz", "line": 3, "calls": 1, "self_ns": 500000, "total_ns": 2000000},
    {"name": "std::List::push", "file": "<std>/collections/list.dz", "line": 116, "calls": 3, "self_ns": 300000, "total_ns": 300000},
    {"name": "std::List::push", "file": "<std>/collections/list.dz", "line": 116, "calls": 1, "self_ns": 200000, "total_ns": 200000}
  ]
}"#;

    #[test]
    fn a_generics_instances_are_one_function() {
        let r = Report::parse(ONE).unwrap();
        assert_eq!(r.functions.len(), 2);
        let push = r.functions.iter().find(|f| f.name == "std::List::push").unwrap();
        assert_eq!((push.calls, push.self_ns, push.total_ns), (4, 500000, 500000));
    }

    #[test]
    fn runs_add_up() {
        let mut r = Report::parse(ONE).unwrap();
        r.add(Report::parse(ONE).unwrap());
        assert_eq!((r.runs, r.wall_ns, r.peak_memory_kib, r.timed_calls), (2, 4000000, 2048, 10));
        let main = r.functions.iter().find(|f| f.name == "game::main").unwrap();
        assert_eq!(main.calls, 2);
    }

    #[test]
    fn the_text_ranks_by_own_time_then_total() {
        let text = Report::parse(ONE).unwrap().text("game");
        let own = text.find("by own time").unwrap();
        let total = text.find("by time with what they call").unwrap();
        let first = |from: usize| text[from..].lines().nth(2).unwrap().to_owned();
        assert!(first(own).contains("game::main"), "{text}");
        assert!(first(total).contains("game::main  src/main.dz:3"), "{text}");
        assert!(
            text.starts_with(
                "profile of game: 2.00 ms wall, about 2.00 ms without the profiler; 1 thread, \
                 peak memory 2.0 MiB"
            ),
            "{text}"
        );
        // `main` took all of the program's time that was not the profiler's.
        assert!(text.contains("2.00 ms 100.0%"), "{text}");
    }

    #[test]
    fn something_else_is_refused() {
        assert!(Report::parse("{}").is_err());
        assert!(Report::parse("not json").is_err());
    }
}
