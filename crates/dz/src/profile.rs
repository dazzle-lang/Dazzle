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

/// How many lines or regions each table of its memory lists.
const SHOWN_MEMORY: usize = 20;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Function {
    pub name: String,
    pub file: String,
    pub line: u64,
    pub calls: u64,
    pub self_ns: u64,
    pub total_ns: u64,
}

/// What was allocated at one line of the program, by it or by what it called in `std`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct MemoryLine {
    /// The function, empty for what no line of the program asked for.
    pub function: String,
    pub file: String,
    pub line: u64,
    pub heap_allocations: u64,
    pub heap_bytes: u64,
    pub region_allocations: u64,
    pub region_bytes: u64,
    /// Bytes of the heap held when the program held the most, and when it had ended.
    pub held_at_peak: u64,
    pub held_at_end: u64,
}

/// The regions opened at one place (spec §14.6).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Region {
    pub function: String,
    pub file: String,
    pub line: u64,
    pub opened: u64,
    /// The most one of them held.
    pub most_held: u64,
    pub held_at_peak: u64,
}

/// The run's memory (T-0511), as `std`'s allocators gave it out.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Memory {
    /// The run panicked or exited part-way, so what it held at the end is what it was using.
    pub ended_early: bool,
    /// The most it held at once, on the heap and in regions.
    pub most_held: u64,
    pub lines: Vec<MemoryLine>,
    pub regions: Vec<Region>,
}

impl Memory {
    fn parse(v: &Value) -> Memory {
        let all = |key: &str| v.get(key).and_then(Value::as_array).into_iter().flatten();
        let mut m = Memory {
            ended_early: v.get("ended_early").and_then(Value::as_bool).unwrap_or(false),
            most_held: v.get("most_held").and_then(Value::as_u64).unwrap_or(0),
            ..Memory::default()
        };
        for l in all("lines") {
            let s = |key: &str| l.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            let n = |key: &str| l.get(key).and_then(Value::as_u64).unwrap_or(0);
            m.lines.push(MemoryLine {
                function: s("function"),
                file: s("file"),
                line: n("line"),
                heap_allocations: n("heap_allocations"),
                heap_bytes: n("heap_bytes"),
                region_allocations: n("region_allocations"),
                region_bytes: n("region_bytes"),
                held_at_peak: n("held_at_peak"),
                held_at_end: n("held_at_end"),
            });
        }
        for r in all("regions") {
            let s = |key: &str| r.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
            let n = |key: &str| r.get(key).and_then(Value::as_u64).unwrap_or(0);
            m.regions.push(Region {
                function: s("function"),
                file: s("file"),
                line: n("line"),
                opened: n("opened"),
                most_held: n("most_held"),
                held_at_peak: n("held_at_peak"),
            });
        }
        m.merge_instances();
        m
    }

    /// Each line and each region once: a generic's instances, and a small function's copies in
    /// the files that call it, are at the same one.
    fn merge_instances(&mut self) {
        let mut lines: Vec<MemoryLine> = Vec::new();
        for l in self.lines.drain(..) {
            match lines.iter_mut().find(|o| o.line == l.line && o.file == l.file) {
                Some(o) => {
                    o.heap_allocations += l.heap_allocations;
                    o.heap_bytes += l.heap_bytes;
                    o.region_allocations += l.region_allocations;
                    o.region_bytes += l.region_bytes;
                    o.held_at_peak += l.held_at_peak;
                    o.held_at_end += l.held_at_end;
                }
                None => lines.push(l),
            }
        }
        self.lines = lines;
        let mut regions: Vec<Region> = Vec::new();
        for r in self.regions.drain(..) {
            match regions.iter_mut().find(|o| o.line == r.line && o.file == r.file) {
                Some(o) => {
                    o.opened += r.opened;
                    o.most_held = o.most_held.max(r.most_held);
                    o.held_at_peak += r.held_at_peak;
                }
                None => regions.push(r),
            }
        }
        self.regions = regions;
    }

    /// Another run's added: what each allocated is summed, and what was held at the peak is the
    /// run's that held the most.
    fn add(&mut self, mut other: Memory) {
        let zeroed = if other.most_held > self.most_held { &mut *self } else { &mut other };
        zeroed.lines.iter_mut().for_each(|l| l.held_at_peak = 0);
        zeroed.regions.iter_mut().for_each(|r| r.held_at_peak = 0);
        self.most_held = self.most_held.max(other.most_held);
        self.ended_early |= other.ended_early;
        self.lines.extend(other.lines);
        self.regions.extend(other.regions);
        self.merge_instances();
    }

    fn text(&self, out: &mut String) {
        let total = |of: fn(&MemoryLine) -> u64| self.lines.iter().map(of).sum::<u64>();
        let _ = writeln!(
            out,
            "\nmemory: {} held at the most; {} allocation{} of {} on the heap, {} of {} in regions",
            bytes(self.most_held),
            total(|l| l.heap_allocations),
            if total(|l| l.heap_allocations) == 1 { "" } else { "s" },
            bytes(total(|l| l.heap_bytes)),
            total(|l| l.region_allocations),
            bytes(total(|l| l.region_bytes)),
        );
        let mut by_bytes: Vec<&MemoryLine> =
            self.lines.iter().filter(|l| l.heap_allocations + l.region_allocations != 0).collect();
        by_bytes.sort_by_key(|l| std::cmp::Reverse(l.heap_bytes + l.region_bytes));
        if !by_bytes.is_empty() {
            let _ = writeln!(out, "\nallocated, by line, the heap's and the regions':");
            let _ = writeln!(
                out,
                "  {:>11} {:>10} {:>11} {:>10}  line",
                "heap", "times", "regions", "times"
            );
            for l in by_bytes.iter().take(SHOWN_MEMORY) {
                let _ = writeln!(
                    out,
                    "  {:>11} {:>10} {:>11} {:>10}  {}",
                    bytes(l.heap_bytes),
                    l.heap_allocations,
                    bytes(l.region_bytes),
                    l.region_allocations,
                    place(&l.function, &l.file, l.line),
                );
            }
            more(out, by_bytes.len());
        }
        let mut peak: Vec<(u64, String)> = self
            .lines
            .iter()
            .map(|l| (l.held_at_peak, place(&l.function, &l.file, l.line)))
            .chain(self.regions.iter().map(|r| {
                (r.held_at_peak, format!("{}, its region", place(&r.function, &r.file, r.line)))
            }))
            .filter(|(n, _)| *n != 0)
            .collect();
        peak.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        amounts(out, "held when the program held the most", &peak);
        let mut regions: Vec<&Region> = self.regions.iter().collect();
        regions.sort_by_key(|r| std::cmp::Reverse(r.most_held));
        if !regions.is_empty() {
            let _ = writeln!(out, "\nregions, by the most one held:");
            let _ = writeln!(out, "  {:>11} {:>10}  opened in", "most", "times");
            for r in regions.iter().take(SHOWN_MEMORY) {
                let _ = writeln!(
                    out,
                    "  {:>11} {:>10}  {}",
                    bytes(r.most_held),
                    r.opened,
                    place(&r.function, &r.file, r.line),
                );
            }
            more(out, regions.len());
        }
        let mut end: Vec<(u64, String)> = self
            .lines
            .iter()
            .filter(|l| l.held_at_end != 0)
            .map(|l| (l.held_at_end, place(&l.function, &l.file, l.line)))
            .collect();
        end.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        let title = if self.ended_early {
            "held when the program stopped, part-way"
        } else {
            "leaked: still held after the program ended"
        };
        amounts(out, title, &end);
    }
}

/// Where a table's row is in the program.
fn place(function: &str, file: &str, line: u64) -> String {
    if file.is_empty() {
        return "no line of the program".to_owned();
    }
    format!("{function}  {file}:{line}")
}

fn more(out: &mut String, rows: usize) {
    if rows > SHOWN_MEMORY {
        let _ = writeln!(out, "  … and {} more, in the JSON", rows - SHOWN_MEMORY);
    }
}

fn amounts(out: &mut String, title: &str, rows: &[(u64, String)]) {
    if rows.is_empty() {
        return;
    }
    let _ = writeln!(out, "\n{title}:");
    for (n, at) in rows.iter().take(SHOWN_MEMORY) {
        let _ = writeln!(out, "  {:>11}  {at}", bytes(*n));
    }
    more(out, rows.len());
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
    pub memory: Memory,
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
            memory: v.get("memory").map(Memory::parse).unwrap_or_default(),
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
        self.memory.add(other.memory);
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
        self.memory.text(&mut out);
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

fn bytes(n: u64) -> String {
    match n {
        0..=9999 => format!("{n} B"),
        10_000..=10_239_999 => format!("{:.1} KiB", n as f64 / 1024.0),
        _ => format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0)),
    }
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
    // The run's lines, the first table's first five functions, its memory in a line, and what it
    // leaked, which is never less than wrong.
    let top: Vec<&str> = text.lines().take(3 + 3 + 5).collect();
    let memory = text.lines().find(|l| l.starts_with("memory: ")).unwrap_or("");
    eprintln!("{}\n  …\n\n{memory}", top.join("\n"));
    if !r.memory.ended_early {
        let leaked: u64 = r.memory.lines.iter().map(|l| l.held_at_end).sum();
        if leaked != 0 {
            eprintln!("{} leaked: the profile says which lines allocated it", bytes(leaked));
        }
    }
    eprintln!("profile written to {}", txt.display());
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

    const MEMORY: &str = r#"{
  "dz_profile": 1, "wall_ns": 1, "functions": [],
  "memory": {
    "ended_early": false, "most_held": 5000,
    "lines": [
      {"function": "game::load", "file": "src/main.dz", "line": 7, "heap_allocations": 2, "heap_bytes": 4000, "region_allocations": 1, "region_bytes": 10, "held_at_peak": 4000, "held_at_end": 100},
      {"function": "game::load", "file": "src/main.dz", "line": 7, "heap_allocations": 1, "heap_bytes": 500, "region_allocations": 0, "region_bytes": 0, "held_at_peak": 500, "held_at_end": 0},
      {"function": "", "file": "", "line": 0, "heap_allocations": 1, "heap_bytes": 8, "region_allocations": 0, "region_bytes": 0, "held_at_peak": 0, "held_at_end": 0}
    ],
    "regions": [
      {"function": "game::main", "file": "src/main.dz", "line": 3, "opened": 1, "most_held": 500, "held_at_peak": 500}
    ]
  }
}"#;

    #[test]
    fn memory_is_by_line_once_with_what_leaked() {
        let r = Report::parse(MEMORY).unwrap();
        let load = &r.memory.lines[0];
        assert_eq!((load.heap_allocations, load.heap_bytes, load.held_at_peak), (3, 4500, 4500));
        let text = r.text("game");
        assert!(
            text.contains(
                "memory: 5000 B held at the most; 4 allocations of 4508 B on the heap, 1 of 10 B \
                 in regions"
            ),
            "{text}"
        );
        assert!(text.contains("4500 B  game::load  src/main.dz:7\n"), "{text}");
        assert!(text.contains("500 B  game::main  src/main.dz:3, its region"), "{text}");
        assert!(text.contains("no line of the program"), "{text}");
        assert!(
            text.contains("leaked: still held after the program ended:\n        100 B  game::load"),
            "{text}"
        );
    }

    /// What was held at the peak is one run's, not two runs' added up.
    #[test]
    fn the_peak_of_runs_added_up_is_the_highest_ones() {
        let mut r = Report::parse(MEMORY).unwrap();
        let mut other = Report::parse(MEMORY).unwrap();
        other.memory.most_held = 6000;
        other.memory.lines[0].held_at_peak = 5500;
        r.add(other);
        assert_eq!(r.memory.most_held, 6000);
        let load = &r.memory.lines[0];
        assert_eq!((load.heap_allocations, load.held_at_peak, load.held_at_end), (6, 5500, 200));
        assert_eq!((r.memory.regions[0].opened, r.memory.regions[0].held_at_peak), (2, 500));
    }

    #[test]
    fn something_else_is_refused() {
        assert!(Report::parse("{}").is_err());
        assert!(Report::parse("not json").is_err());
    }
}
