//! `dz profile diff a.json b.json` (T-0514, spec §16.7): what got slower, bigger or more
//! frequent between two profiled runs, of two commits or two builds, the largest change first.

use std::collections::HashMap;
use std::fmt::Write as _;

use crate::profile::{bytes, mib, ms, Report};

/// How many rows each table lists.
const SHOWN: usize = 20;

/// A change of time below this is the clock's.
const LEAST_NS: u64 = 10_000;

/// How a measure is written: `ms`, `bytes`, `number`.
type Unit = fn(u64) -> String;

/// What a table of the memory's lines compares: an amount, and how many times.
type OfLine = fn(&crate::profile::MemoryLine) -> (u64, u64);

/// A row of one of the reports: what it is matched by, its line, and what it measured.
struct Entry {
    key: String,
    line: u64,
    amount: u64,
    times: u64,
}

/// The same row of both, `None` in the one it is not in.
struct Change {
    /// Its name and where it is, in the second report if it is there.
    at: String,
    before: Option<(u64, u64)>,
    after: Option<(u64, u64)>,
}

impl Change {
    fn by(&self) -> i128 {
        i128::from(self.after.map_or(0, |a| a.0)) - i128::from(self.before.map_or(0, |b| b.0))
    }
}

/// The rows of two reports side by side. Rows of one key are a function's or its lines, which an
/// edit above them moves: as many in both are taken in order, else those at one line are the
/// same, and the rest are in one report alone.
fn matched(before: Vec<Entry>, after: Vec<Entry>) -> Vec<Change> {
    fn by_key(rows: Vec<Entry>, order: &mut Vec<String>) -> HashMap<String, Vec<Entry>> {
        let mut out: HashMap<String, Vec<Entry>> = HashMap::new();
        for r in rows {
            if !order.contains(&r.key) {
                order.push(r.key.clone());
            }
            out.entry(r.key.clone()).or_default().push(r);
        }
        out.values_mut().for_each(|rows| rows.sort_by_key(|r| r.line));
        out
    }
    let mut keys = Vec::new();
    let mut before = by_key(before, &mut keys);
    let mut after = by_key(after, &mut keys);
    let mut out = Vec::new();
    for key in keys {
        let old = before.remove(&key).unwrap_or_default();
        let new = after.remove(&key).unwrap_or_default();
        let at = |r: &Entry| {
            if r.line == 0 {
                r.key.clone()
            } else {
                format!("{}:{}", r.key, r.line)
            }
        };
        let numbers = |r: &Entry| Some((r.amount, r.times));
        if old.len() == new.len() {
            for (o, n) in old.iter().zip(&new) {
                out.push(Change { at: at(n), before: numbers(o), after: numbers(n) });
            }
            continue;
        }
        for n in &new {
            let o = old.iter().find(|o| o.line == n.line);
            out.push(Change { at: at(n), before: o.and_then(numbers), after: numbers(n) });
        }
        for o in old.iter().filter(|o| new.iter().all(|n| n.line != o.line)) {
            out.push(Change { at: at(o), before: numbers(o), after: None });
        }
    }
    out
}

/// `+1.20 ms`, `-3 `.
fn signed(by: i128, unit: fn(u64) -> String) -> String {
    let size = unit(u64::try_from(by.unsigned_abs()).unwrap_or(u64::MAX));
    format!("{}{size}", if by < 0 { "-" } else { "+" })
}

/// How much more or less `after` is, in hundredths of `before`.
fn percent(before: Option<u64>, after: Option<u64>) -> String {
    match (before, after) {
        (None | Some(0), Some(_)) => "new".to_owned(),
        (_, None) => "gone".to_owned(),
        (Some(b), Some(a)) => format!("{:+.1}%", 100.0 * (a as f64 - b as f64) / b as f64),
    }
}

/// One table: what changed by `least` or more, the largest first.
fn table(
    out: &mut String,
    title: &str,
    unit: fn(u64) -> String,
    least: u64,
    times: &str,
    rows: Vec<Change>,
) {
    let mut rows: Vec<Change> =
        rows.into_iter().filter(|c| c.by().unsigned_abs() >= u128::from(least.max(1))).collect();
    if rows.is_empty() {
        return;
    }
    rows.sort_by(|a, b| b.by().unsigned_abs().cmp(&a.by().unsigned_abs()).then(a.at.cmp(&b.at)));
    let _ = writeln!(out, "\n{title}:");
    let _ = writeln!(
        out,
        "  {:>12} {:>8} {:>11} {:>11} {:>21}  where",
        "change", "%", "before", "after", times
    );
    for c in rows.iter().take(SHOWN) {
        let of = |side: Option<(u64, u64)>| side.map_or("-".to_owned(), |s| unit(s.0));
        let count = |side: Option<(u64, u64)>| side.map_or("-".to_owned(), |s| s.1.to_string());
        let times = match (times.is_empty(), count(c.before), count(c.after)) {
            (true, ..) => String::new(),
            (_, b, a) if a == b => a,
            (_, b, a) => format!("{b} to {a}"),
        };
        let _ = writeln!(
            out,
            "  {:>12} {:>8} {:>11} {:>11} {times:>21}  {}",
            signed(c.by(), unit),
            percent(c.before.map(|b| b.0), c.after.map(|a| a.0)),
            of(c.before),
            of(c.after),
            c.at,
        );
    }
    if rows.len() > SHOWN {
        let _ = writeln!(out, "  … and {} more", rows.len() - SHOWN);
    }
}

/// `game::step  src/main.dz`, the line added once the rows are matched.
fn place(function: &str, file: &str) -> String {
    if file.is_empty() {
        return "no line of the program".to_owned();
    }
    format!("{function}  {file}")
}

fn number(n: u64) -> String {
    n.to_string()
}

/// What changed from `a` to `b`, as text.
pub fn text(a: &Report, b: &Report, names: [&str; 2]) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "from {} to {}, the largest change first", names[0], names[1]);
    let sum = |r: &Report, of: fn(&crate::profile::MemoryLine) -> u64| {
        r.memory.lines.iter().map(of).sum::<u64>()
    };
    let runs: [(&str, Unit, u64, u64); 9] = [
        ("wall time", ms, a.wall_ns, b.wall_ns),
        ("about, without the profiler", ms, a.untimed_ns(), b.untimed_ns()),
        ("calls timed", number, a.timed_calls, b.timed_calls),
        ("drops timed", number, a.timed_drops, b.timed_drops),
        ("peak memory", mib, a.peak_memory_kib, b.peak_memory_kib),
        ("page faults", number, a.page_faults, b.page_faults),
        ("held at the most", bytes, a.memory.most_held, b.memory.most_held),
        ("allocated on the heap", bytes, sum(a, |l| l.heap_bytes), sum(b, |l| l.heap_bytes)),
        ("allocated in regions", bytes, sum(a, |l| l.region_bytes), sum(b, |l| l.region_bytes)),
    ];
    let _ =
        writeln!(out, "\nthe run:\n  {:>12} {:>8} {:>11} {:>11}", "change", "%", "before", "after");
    for (what, unit, before, after) in runs {
        let change = match i128::from(after) - i128::from(before) {
            0 => ("-".to_owned(), "-".to_owned()),
            by => (signed(by, unit), percent(Some(before), Some(after))),
        };
        let _ = writeln!(
            out,
            "  {:>12} {:>8} {:>11} {:>11}  {what}",
            change.0,
            change.1,
            unit(before),
            unit(after)
        );
    }

    let start = out.len();
    let functions = |r: &Report, of: fn(&crate::profile::Function) -> (u64, u64)| {
        let row = |f: &crate::profile::Function| {
            let (amount, times) = of(f);
            Entry { key: place(&f.name, &f.file), line: f.line, amount, times }
        };
        r.functions.iter().map(row).collect::<Vec<_>>()
    };
    for (title, unit, least, times, of) in [
        (
            "functions, by own time",
            ms as Unit,
            LEAST_NS,
            "calls",
            (|f| (f.self_ns, f.calls)) as fn(&crate::profile::Function) -> (u64, u64),
        ),
        ("functions, by time with what they call", ms, LEAST_NS, "calls", |f| {
            (f.total_ns, f.calls)
        }),
        ("functions, by how often they are called", number, 1, "", |f| (f.calls, 0)),
    ] {
        table(&mut out, title, unit, least, times, matched(functions(a, of), functions(b, of)));
    }

    let zones = |r: &Report| {
        let row = |z: &crate::profile::Zone| Entry {
            key: z.name.clone(),
            line: 0,
            amount: z.total_ns,
            times: z.count,
        };
        r.zones.iter().map(row).collect::<Vec<_>>()
    };
    table(&mut out, "the program's zones", ms, LEAST_NS, "times", matched(zones(a), zones(b)));

    let lines = |r: &Report, of: OfLine| {
        let row = |l: &crate::profile::MemoryLine| {
            let (amount, times) = of(l);
            Entry { key: place(&l.function, &l.file), line: l.line, amount, times }
        };
        r.memory.lines.iter().map(row).filter(|e| e.amount != 0).collect::<Vec<_>>()
    };
    let memory: [(&str, &str, OfLine); 4] = [
        ("allocated on the heap, by line", "times", |l| (l.heap_bytes, l.heap_allocations)),
        ("allocated in regions, by line", "times", |l| (l.region_bytes, l.region_allocations)),
        ("held when the program held the most, by line", "", |l| (l.held_at_peak, 0)),
        ("held at the end, by line", "", |l| (l.held_at_end, 0)),
    ];
    for (title, times, of) in memory {
        table(&mut out, title, bytes, 1, times, matched(lines(a, of), lines(b, of)));
    }
    let regions = |r: &Report| {
        let row = |g: &crate::profile::Region| Entry {
            key: place(&g.function, &g.file),
            line: g.line,
            amount: g.most_held,
            times: g.opened,
        };
        r.memory.regions.iter().map(row).collect::<Vec<_>>()
    };
    let title = "regions, by the most one held";
    table(&mut out, title, bytes, 1, "opened", matched(regions(a), regions(b)));

    let drops = |r: &Report| {
        let row = |d: &crate::profile::Drops| Entry {
            key: d.ty.clone(),
            line: 0,
            amount: d.self_ns,
            times: d.drops,
        };
        r.drops.iter().map(row).collect::<Vec<_>>()
    };
    let title = "drops, by type, their own time";
    table(&mut out, title, ms, LEAST_NS, "drops", matched(drops(a), drops(b)));
    let waits = |r: &Report| {
        let row = |w: &crate::profile::Wait| Entry {
            key: format!("for {}  {}", w.for_what(), place(&w.function, &w.file)),
            line: w.line,
            amount: w.wait_ns,
            times: w.waited,
        };
        r.waits.iter().map(row).collect::<Vec<_>>()
    };
    let title = "waited, by line, every thread's added up";
    table(&mut out, title, ms, LEAST_NS, "waits", matched(waits(a), waits(b)));
    if out.len() == start {
        out.push_str("\nno function, line, zone, type or lock changed\n");
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(functions: &str, lines: &str, wall: u64) -> Report {
        Report::parse(&format!(
            "{{\"dz_profile\": 1, \"wall_ns\": {wall}, \"timed_calls\": 9, \"call_cost_ns\": 0, \
             \"functions\": [{functions}], \"memory\": {{\"most_held\": 10, \"lines\": [{lines}]}}}}"
        ))
        .unwrap()
    }

    fn function(name: &str, line: u64, calls: u64, own: u64) -> String {
        format!(
            "{{\"name\": \"{name}\", \"file\": \"src/main.dz\", \"line\": {line}, \"calls\": {calls}, \
             \"self_ns\": {own}, \"total_ns\": {own}}}"
        )
    }

    fn line(function: &str, line: u64, times: u64, bytes: u64) -> String {
        format!(
            "{{\"function\": \"{function}\", \"file\": \"src/main.dz\", \"line\": {line}, \
             \"heap_allocations\": {times}, \"heap_bytes\": {bytes}}}"
        )
    }

    /// The largest change is first, a gain or a loss; a function an edit moved is the same one,
    /// and one in a single report is new or gone.
    #[test]
    fn the_largest_change_is_first() {
        let a = report(
            &[
                function("game::draw", 10, 60, 5_000_000),
                function("game::step", 20, 60, 9_000_000),
                function("game::old", 40, 1, 2_000_000),
                function("game::same", 50, 3, 7_000_000),
            ]
            .join(","),
            "",
            30_000_000,
        );
        let b = report(
            &[
                function("game::draw", 12, 120, 8_000_000),
                function("game::step", 23, 60, 5_000_000),
                function("game::new", 41, 2, 1_000_000),
                function("game::same", 53, 3, 7_000_100),
            ]
            .join(","),
            "",
            33_000_000,
        );
        let text = text(&a, &b, ["a.json", "b.json"]);
        assert!(text.starts_with("from a.json to b.json, the largest change first\n"), "{text}");
        assert!(text.contains("+3.00 ms   +10.0%    30.00 ms    33.00 ms  wall time\n"), "{text}");
        let own: Vec<&str> =
            text.split("functions, by own time:\n").nth(1).unwrap().lines().skip(1).collect();
        assert_eq!(own[0], "      -4.00 ms   -44.4%     9.00 ms     5.00 ms                    60  game::step  src/main.dz:23");
        assert_eq!(own[1], "      +3.00 ms   +60.0%     5.00 ms     8.00 ms             60 to 120  game::draw  src/main.dz:12");
        assert_eq!(own[2], "      -2.00 ms     gone     2.00 ms           -                1 to -  game::old  src/main.dz:40");
        assert_eq!(own[3], "      +1.00 ms      new           -     1.00 ms                - to 2  game::new  src/main.dz:41");
        assert_eq!(own[4], "", "{text}");
        let often = text.split("how often they are called:\n").nth(1).unwrap();
        assert!(often.lines().nth(1).unwrap().ends_with("game::draw  src/main.dz:12"), "{text}");
    }

    /// A line added among a function's lines is new, and those where they were are matched.
    #[test]
    fn a_functions_lines_are_matched_in_order_or_by_line() {
        let a =
            report("", &[line("game::load", 7, 2, 400), line("game::load", 9, 1, 50)].join(","), 1);
        let moved = report(
            "",
            &[line("game::load", 8, 2, 400), line("game::load", 10, 3, 150)].join(","),
            1,
        );
        let text_moved = text(&a, &moved, ["a", "b"]);
        let heap = text_moved.split("allocated on the heap, by line:\n").nth(1).unwrap();
        assert_eq!(heap.lines().count(), 2, "{text_moved}");
        assert!(
            heap.contains("+100 B  +200.0%        50 B       150 B                1 to 3"),
            "{heap}"
        );
        let more = report(
            "",
            &[
                line("game::load", 7, 2, 400),
                line("game::load", 8, 1, 9),
                line("game::load", 9, 1, 50),
            ]
            .join(","),
            1,
        );
        let heap = text(&a, &more, ["a", "b"]);
        let heap = heap.split("allocated on the heap, by line:\n").nth(1).unwrap().to_owned();
        assert_eq!(heap.lines().count(), 2, "{heap}");
        assert!(heap.contains("new           -         9 B"), "{heap}");
    }

    #[test]
    fn two_of_the_same_have_no_change() {
        let a = report(&function("game::main", 3, 1, 5), &line("game::main", 3, 1, 5), 1);
        assert!(text(&a, &a, ["a", "a"]).ends_with("lock changed\n"));
    }
}
