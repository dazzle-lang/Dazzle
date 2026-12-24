//! The profiler's report (T-0510, spec §16.7): what a program built with `--profile` wrote
//! at exit, as JSON, read again and written as text for a person or an agent to read.
//!
//! The program writes one entry per function it timed. A generic function's instances are
//! each timed on their own and share a name, so they are added up here, by the name and the
//! line. Times are what the runtime measured, less what timing each call cost its caller.

use std::collections::{BTreeSet, HashMap};
use std::fmt::Write as _;
use std::hash::Hash;
use std::path::{Path, PathBuf};

use serde_json::Value;

/// How many functions each table of the text report lists.
const SHOWN: usize = 30;

/// How many lines, regions or types each of its other tables lists.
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

/// The program's own zones of one name, `#profile(name) { … }` (spec §16.7).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Zone {
    pub name: String,
    pub count: u64,
    pub total_ns: u64,
    pub most_ns: u64,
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

/// One type's drops (T-0515).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Drops {
    pub ty: String,
    pub file: String,
    pub line: u64,
    pub drops: u64,
    /// Less the drops of other types inside it, and with them.
    pub self_ns: u64,
    pub total_ns: u64,
}

/// What was waited for at one line of the program (T-0515).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Wait {
    /// What for: `mutex`, `once`, `channel`, `region`, `receive` or `parallel`.
    pub what: String,
    pub function: String,
    pub file: String,
    pub line: u64,
    /// How many times it was locked, or asked for, and how many of those had to wait.
    pub times: u64,
    pub waited: u64,
    pub wait_ns: u64,
    pub longest_ns: u64,
    /// The threads that had to wait, by number.
    pub threads: BTreeSet<u64>,
}

impl Wait {
    /// What it was waiting for, as the table says it.
    pub fn for_what(&self) -> &str {
        match self.what.as_str() {
            "mutex" => "a Mutex",
            "once" => "a Once",
            "channel" => "a channel's lock",
            "region" => "a shared region",
            "receive" => "a message",
            "parallel" => "the other jobs",
            other => other,
        }
    }
}

/// The threads one line started (T-0515).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Starts {
    /// `spawn`, or `parallel` for the workers its first use starts.
    pub by: String,
    pub function: String,
    pub file: String,
    pub line: u64,
    pub threads: u64,
    /// How long the line that started them was held up, and how long each took to begin.
    pub spawn_ns: u64,
    pub start_ns: u64,
    pub longest_start_ns: u64,
    pub run_ns: u64,
    pub joined: u64,
    /// How long the joins waited, and how much of that was after the thread's work was done.
    pub join_ns: u64,
    pub join_end_ns: u64,
    pub longest_join_end_ns: u64,
}

fn rows<'v, T>(v: &'v Value, key: &str, row: impl Fn(&Row<'v>) -> T) -> Vec<T> {
    let all = v.get(key).and_then(Value::as_array).into_iter().flatten();
    all.map(|r| row(&Row(r))).collect()
}

/// A row of one of the report's lists: what it does not have is empty, or 0.
struct Row<'v>(&'v Value);

impl Row<'_> {
    fn text(&self, key: &str) -> String {
        self.0.get(key).and_then(Value::as_str).unwrap_or("").to_owned()
    }

    fn n(&self, key: &str) -> u64 {
        self.0.get(key).and_then(Value::as_u64).unwrap_or(0)
    }
}

/// Rows of the same `key` made one by `add`, in the order each was first met.
fn merged<T, K: Eq + Hash>(rows: Vec<T>, key: impl Fn(&T) -> K, add: impl Fn(&mut T, T)) -> Vec<T> {
    let mut by: HashMap<K, usize> = HashMap::new();
    let mut out: Vec<T> = Vec::new();
    for r in rows {
        match by.get(&key(&r)) {
            Some(&i) => add(&mut out[i], r),
            None => {
                by.insert(key(&r), out.len());
                out.push(r);
            }
        }
    }
    out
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
    pub zones: Vec<Zone>,
    pub memory: Memory,
    /// Drops timed, each at the cost of a call.
    pub timed_drops: u64,
    pub drops: Vec<Drops>,
    pub waits: Vec<Wait>,
    pub thread_starts: Vec<Starts>,
    /// How many of the trace's earliest calls, zones and lines of the log were let go, to keep
    /// it in bounds (T-0514).
    pub trace_left_out: u64,
}

impl Report {
    pub fn parse(text: &str) -> Result<Report, String> {
        let v: Value = serde_json::from_str(text).map_err(|e| format!("not a profile: {e}"))?;
        if v.get("traceEvents").is_some() {
            return Err("this is a run's trace, which https://ui.perfetto.dev opens; its profile \
                        is the file beside it, without `.trace`"
                .to_owned());
        }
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
            zones: v
                .get("zones")
                .and_then(Value::as_array)
                .into_iter()
                .flatten()
                .map(|z| {
                    let n = |key: &str| z.get(key).and_then(Value::as_u64).unwrap_or(0);
                    Zone {
                        name: z.get("name").and_then(Value::as_str).unwrap_or("").to_owned(),
                        count: n("count"),
                        total_ns: n("total_ns"),
                        most_ns: n("most_ns"),
                    }
                })
                .collect(),
            memory: v.get("memory").map(Memory::parse).unwrap_or_default(),
            timed_drops: n("timed_drops"),
            trace_left_out: n("trace_left_out"),
            drops: rows(&v, "drops", |d| Drops {
                ty: d.text("type"),
                file: d.text("file"),
                line: d.n("line"),
                drops: d.n("drops"),
                self_ns: d.n("self_ns"),
                total_ns: d.n("total_ns"),
            }),
            waits: rows(&v, "waits", |w| Wait {
                what: w.text("for"),
                function: w.text("function"),
                file: w.text("file"),
                line: w.n("line"),
                times: w.n("times"),
                waited: w.n("waited"),
                wait_ns: w.n("wait_ns"),
                longest_ns: w.n("longest_ns"),
                threads: rows(w.0, "by_thread", |t| (t.n("thread"), t.n("waited")))
                    .into_iter()
                    .filter(|(_, waited)| *waited != 0)
                    .map(|(thread, _)| thread)
                    .collect(),
            }),
            thread_starts: rows(&v, "thread_starts", |t| Starts {
                by: t.text("by"),
                function: t.text("function"),
                file: t.text("file"),
                line: t.n("line"),
                threads: t.n("threads"),
                spawn_ns: t.n("spawn_ns"),
                start_ns: t.n("start_ns"),
                longest_start_ns: t.n("longest_start_ns"),
                run_ns: t.n("run_ns"),
                joined: t.n("joined"),
                join_ns: t.n("join_ns"),
                join_end_ns: t.n("join_end_ns"),
                longest_join_end_ns: t.n("longest_join_end_ns"),
            }),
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

    /// Each function once: a generic's instances, which share its name and line, added up. And
    /// each type, and each line that waited or started a thread, once.
    fn merge_instances(&mut self) {
        self.functions = merged(
            std::mem::take(&mut self.functions),
            |f| (f.name.clone(), f.file.clone(), f.line),
            |to, f| {
                to.calls += f.calls;
                to.self_ns += f.self_ns;
                to.total_ns += f.total_ns;
            },
        );
        // A type's runs, added up.
        self.drops = merged(
            std::mem::take(&mut self.drops),
            |d| (d.ty.clone(), d.file.clone(), d.line),
            |to, d| {
                to.drops += d.drops;
                to.self_ns += d.self_ns;
                to.total_ns += d.total_ns;
            },
        );
        self.waits = merged(
            std::mem::take(&mut self.waits),
            |w| (w.what.clone(), w.file.clone(), w.line),
            |to, w| {
                to.times += w.times;
                to.waited += w.waited;
                to.wait_ns += w.wait_ns;
                to.longest_ns = to.longest_ns.max(w.longest_ns);
                to.threads.extend(w.threads);
            },
        );
        self.thread_starts = merged(
            std::mem::take(&mut self.thread_starts),
            |t| (t.by.clone(), t.file.clone(), t.line),
            |to, t| {
                to.threads += t.threads;
                to.spawn_ns += t.spawn_ns;
                to.start_ns += t.start_ns;
                to.longest_start_ns = to.longest_start_ns.max(t.longest_start_ns);
                to.run_ns += t.run_ns;
                to.joined += t.joined;
                to.join_ns += t.join_ns;
                to.join_end_ns += t.join_end_ns;
                to.longest_join_end_ns = to.longest_join_end_ns.max(t.longest_join_end_ns);
            },
        );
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
        self.timed_drops += other.timed_drops;
        self.runs += other.runs;
        self.functions.extend(other.functions);
        self.drops.extend(other.drops);
        self.waits.extend(other.waits);
        self.thread_starts.extend(other.thread_starts);
        self.merge_instances();
        for z in other.zones {
            match self.zones.iter_mut().find(|o| o.name == z.name) {
                Some(o) => {
                    o.count += z.count;
                    o.total_ns += z.total_ns;
                    o.most_ns = o.most_ns.max(z.most_ns);
                }
                None => self.zones.push(z),
            }
        }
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
            "{} calls and {} drops timed, each costing its caller about {:.1} ns, which the times \
             leave out",
            self.timed_calls, self.timed_drops, self.call_cost_ns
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
        self.drops_text(&mut out);
        self.waits_text(&mut out);
        self.threads_text(&mut out);
        if !self.zones.is_empty() {
            let mut zones: Vec<&Zone> = self.zones.iter().collect();
            zones.sort_by_key(|z| std::cmp::Reverse(z.total_ns));
            let _ = writeln!(out, "\nthe program's zones:");
            let _ = writeln!(
                out,
                "  {:>11} {:>10} {:>11} {:>11}  zone",
                "total", "times", "each", "longest"
            );
            for z in zones {
                let _ = writeln!(
                    out,
                    "  {:>11} {:>10} {:>11} {:>11}  {}",
                    ms(z.total_ns),
                    z.count,
                    ms(z.total_ns / z.count.max(1)),
                    ms(z.most_ns),
                    z.name,
                );
            }
        }
        self.memory.text(&mut out);
        out
    }

    /// The types whose drops took the most, by their own time.
    fn drops_text(&self, out: &mut String) {
        if self.drops.is_empty() {
            return;
        }
        let mut by: Vec<&Drops> = self.drops.iter().collect();
        by.sort_by(|a, b| b.self_ns.cmp(&a.self_ns).then(a.ty.cmp(&b.ty)));
        let _ = writeln!(out, "\ndrops, by type, their own time and with the drops inside them:");
        let _ = writeln!(out, "  {:>10} {:>10} {:>11}  type", "own", "total", "drops");
        for d in by.iter().take(SHOWN_MEMORY) {
            let _ = writeln!(
                out,
                "  {:>10} {:>10} {:>11}  {}",
                ms(d.self_ns),
                ms(d.total_ns),
                d.drops,
                d.ty
            );
        }
        more(out, by.len());
    }

    /// The lines that waited the longest, and how much was locked with no wait.
    fn waits_text(&self, out: &mut String) {
        let locks = |w: &&Wait| !matches!(w.what.as_str(), "receive" | "parallel");
        let (times, waited, wait_ns) = (self.waits.iter().filter(locks))
            .fold((0, 0, 0), |a, w| (a.0 + w.times, a.1 + w.waited, a.2 + w.wait_ns));
        if times != 0 {
            let _ = writeln!(
                out,
                "\nlocks: {times} taken, {waited} after a wait, {} waited in all",
                ms(wait_ns)
            );
        }
        let mut by: Vec<&Wait> = self.waits.iter().filter(|w| w.waited != 0).collect();
        by.sort_by_key(|w| std::cmp::Reverse(w.wait_ns));
        if by.is_empty() {
            return;
        }
        let _ = writeln!(out, "\nwaited, by line, every thread's added up:");
        let _ = writeln!(
            out,
            "  {:>11} {:>10} {:>9} {:>10} {:>7}  {:<16}  line",
            "waited", "longest", "waits", "of", "threads", "for"
        );
        for w in by.iter().take(SHOWN_MEMORY) {
            let _ = writeln!(
                out,
                "  {:>11} {:>10} {:>9} {:>10} {:>7}  {:<16}  {}",
                ms(w.wait_ns),
                ms(w.longest_ns),
                w.waited,
                w.times,
                w.threads.len(),
                w.for_what(),
                place(&w.function, &w.file, w.line),
            );
        }
        more(out, by.len());
    }

    /// The lines that started threads, and what a thread cost each: to start, and to join once
    /// its work was done.
    fn threads_text(&self, out: &mut String) {
        if self.thread_starts.is_empty() {
            return;
        }
        let mut by: Vec<&Starts> = self.thread_starts.iter().collect();
        by.sort_by_key(|t| std::cmp::Reverse(t.spawn_ns + t.start_ns + t.join_end_ns));
        let _ = writeln!(
            out,
            "\nthreads, by the line that started them, each one's time on average and the longest:"
        );
        let _ = writeln!(
            out,
            "  {:>7} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}  line",
            "threads", "to spawn", "to begin", "longest", "ran", "to join", "longest"
        );
        for t in by.iter().take(SHOWN_MEMORY) {
            let each = |ns: u64, of: u64| match ns.checked_div(of) {
                Some(ns) => us(ns),
                None => "-".to_owned(),
            };
            let _ = writeln!(
                out,
                "  {:>7} {:>10} {:>10} {:>10} {:>10} {:>10} {:>10}  {}{}",
                t.threads,
                each(t.spawn_ns, t.threads),
                each(t.start_ns, t.threads),
                us(t.longest_start_ns),
                each(t.run_ns, t.threads),
                each(t.join_end_ns, t.joined),
                if t.joined == 0 { "-".to_owned() } else { us(t.longest_join_end_ns) },
                place(&t.function, &t.file, t.line),
                if t.by == "parallel" { ", `parallel`'s workers" } else { "" },
            );
        }
        more(out, by.len());
    }

    /// How long the run would have taken untimed: its wall time less what timing each call and
    /// drop cost, and never less than the longest a function took. The tables' percentages are
    /// of it, so a function that took all of the program's own time shows 100%.
    pub fn untimed_ns(&self) -> u64 {
        let cost = ((self.timed_calls + self.timed_drops) as f64 * self.call_cost_ns) as u64;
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

pub fn ms(ns: u64) -> String {
    format!("{:.2} ms", ns as f64 / 1e6)
}

/// A thread's times, some of a few microseconds.
fn us(ns: u64) -> String {
    if ns < 10_000_000 {
        format!("{:.1} us", ns as f64 / 1e3)
    } else {
        ms(ns)
    }
}

pub fn bytes(n: u64) -> String {
    match n {
        0..=9999 => format!("{n} B"),
        10_000..=10_239_999 => format!("{:.1} KiB", n as f64 / 1024.0),
        _ => format!("{:.1} MiB", n as f64 / (1024.0 * 1024.0)),
    }
}

pub fn mib(kib: u64) -> String {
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
        Ok(r) => {
            write_text(&r, json, program);
            let trace = trace_for(json);
            if trace.exists() {
                eprintln!("trace written to {}, for https://ui.perfetto.dev", trace.display());
                if r.trace_left_out != 0 {
                    eprintln!(
                        "it has the end of the run: {} earlier calls, zones and lines of the log \
                         were let go",
                        r.trace_left_out
                    );
                }
            }
        }
        Err(e) => eprintln!("profile: {e}"),
    }
}

/// The trace a program writes beside its report (T-0514): `game.trace.json`.
pub fn trace_for(json: &Path) -> PathBuf {
    let path = json.to_string_lossy();
    PathBuf::from(format!("{}.trace.json", path.strip_suffix(".json").unwrap_or(&path)))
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
    if r.waits.iter().any(|w| w.waited != 0) {
        if let Some(locks) = text.lines().find(|l| l.starts_with("locks: ")) {
            eprintln!("{locks}");
        }
    }
    if !r.memory.ended_early {
        let leaked: u64 = r.memory.lines.iter().map(|l| l.held_at_end).sum();
        if leaked != 0 {
            eprintln!("{} leaked: the profile says which lines allocated it", bytes(leaked));
        }
    }
    eprintln!("profile written to {}", txt.display());
}

/// The report in `file`.
fn read(file: &str) -> Result<Report, String> {
    let text = std::fs::read_to_string(file).map_err(|e| format!("cannot read {file}: {e}"))?;
    Report::parse(&text).map_err(|e| format!("{file}: {e}"))
}

/// `dz profile <file.json>`: a profile read again and printed as text; and `dz profile diff`,
/// what changed from one to another.
pub fn command(args: &[String]) -> std::process::ExitCode {
    let Some(file) = args.first() else {
        eprintln!("error: `dz profile` needs a profile: `dz profile build/profile/game.json`");
        return std::process::ExitCode::FAILURE;
    };
    if file == "diff" {
        let [_, a, b] = args else {
            eprintln!("error: `dz profile diff` needs two profiles, the one before first");
            eprintln!("  = help: `dz profile diff before.json after.json` (spec §16.7)");
            return std::process::ExitCode::FAILURE;
        };
        return match (read(a), read(b)) {
            (Ok(ra), Ok(rb)) => {
                print!("{}", crate::profile_diff::text(&ra, &rb, [a, b]));
                std::process::ExitCode::SUCCESS
            }
            (ra, rb) => {
                for e in [ra.err(), rb.err()].into_iter().flatten() {
                    eprintln!("error: {e}");
                }
                std::process::ExitCode::FAILURE
            }
        };
    }
    let path = Path::new(file);
    match read(file) {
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

    const THREADS: &str = r#"{
  "dz_profile": 1, "wall_ns": 90000000, "timed_drops": 7, "functions": [],
  "drops": [
    {"type": "game::Enemy", "file": "src/enemy.dz", "line": 4, "drops": 2, "self_ns": 1000000, "total_ns": 5000000},
    {"type": "std::String", "file": "<std>/text/string.dz", "line": 9, "drops": 5, "self_ns": 4000000, "total_ns": 4000000}
  ],
  "waits": [
    {"for": "mutex", "function": "game::add", "file": "src/main.dz", "line": 7, "times": 90, "waited": 3, "wait_ns": 6000000, "longest_ns": 5000000, "by_thread": [{"thread": 2, "times": 50, "waited": 3, "wait_ns": 6000000}, {"thread": 3, "times": 40, "waited": 0, "wait_ns": 0}]},
    {"for": "mutex", "function": "game::add", "file": "src/main.dz", "line": 7, "times": 10, "waited": 1, "wait_ns": 1000000, "longest_ns": 1000000, "by_thread": [{"thread": 4, "times": 10, "waited": 1, "wait_ns": 1000000}]},
    {"for": "region", "function": "game::free", "file": "src/main.dz", "line": 9, "times": 5, "waited": 0, "wait_ns": 0, "longest_ns": 0, "by_thread": [{"thread": 1, "times": 5, "waited": 0, "wait_ns": 0}]},
    {"for": "receive", "function": "game::main", "file": "src/main.dz", "line": 20, "times": 1, "waited": 1, "wait_ns": 9000000, "longest_ns": 9000000, "by_thread": [{"thread": 1, "times": 1, "waited": 1, "wait_ns": 9000000}]}
  ],
  "thread_starts": [
    {"by": "spawn", "function": "game::main", "file": "src/main.dz", "line": 18, "threads": 2, "spawn_ns": 60000, "start_ns": 200000, "longest_start_ns": 150000, "run_ns": 4000000, "joined": 1, "join_ns": 3000000, "join_end_ns": 40000, "longest_join_end_ns": 40000, "each": []},
    {"by": "parallel", "function": "game::main", "file": "src/main.dz", "line": 25, "threads": 7, "spawn_ns": 7, "start_ns": 7, "longest_start_ns": 1, "run_ns": 7, "joined": 0, "join_ns": 0, "join_end_ns": 0, "longest_join_end_ns": 0, "each": []}
  ]
}"#;

    #[test]
    fn drops_waits_and_threads_are_told() {
        let r = Report::parse(THREADS).unwrap();
        assert_eq!((r.waits.len(), r.waits[0].threads.len()), (3, 2), "{r:?}");
        let text = r.text("game");
        for expected in [
            "drops, by type, their own time and with the drops inside them:\n",
            "\n     4.00 ms    4.00 ms           5  std::String\n     1.00 ms    5.00 ms           2  game::Enemy\n",
            "\nlocks: 105 taken, 4 after a wait, 7.00 ms waited in all\n",
            "\n      9.00 ms    9.00 ms         1          1       1  a message         game::main  src/main.dz:20\n",
            "\n      7.00 ms    5.00 ms         4        100       2  a Mutex           game::add  src/main.dz:7\n",
            "\n        2    30.0 us   100.0 us   150.0 us  2000.0 us    40.0 us    40.0 us  game::main  src/main.dz:18\n",
            "-          -  game::main  src/main.dz:25, `parallel`'s workers\n",
        ] {
            assert!(text.contains(expected), "no {expected:?} in\n{text}");
        }
        assert!(!text.contains("a shared region"), "a lock nobody waited for is a row\n{text}");
    }

    #[test]
    fn drops_waits_and_threads_of_runs_add_up() {
        let mut r = Report::parse(THREADS).unwrap();
        r.add(Report::parse(THREADS).unwrap());
        assert_eq!((r.timed_drops, r.drops[0].drops, r.drops[0].total_ns), (14, 4, 10000000));
        assert_eq!((r.waits[0].waited, r.waits[0].longest_ns), (8, 5000000));
        assert_eq!((r.thread_starts[0].threads, r.thread_starts[0].longest_start_ns), (4, 150000));
    }

    #[test]
    fn something_else_is_refused() {
        assert!(Report::parse("{}").is_err());
        assert!(Report::parse("not json").is_err());
    }
}
