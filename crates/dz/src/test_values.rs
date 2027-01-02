//! A test with parameters, run (spec §17.3, T-1636): what its program says of each run is read, and when
//! one fails, smaller values are tried until none that is smaller fails.
//!
//! The program makes each value from whole numbers, 0 the simplest of each, and says them before the run
//! begins (`dz_check::test_values`). So smaller values are smaller numbers, whatever the types are, and a
//! try is the program run again with the numbers given, since a panic ends it.

use std::collections::HashSet;
use std::io::Read;
use std::process::{Command, ExitStatus, Stdio};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::time::{Duration, Instant};

/// How long one run of a test may take before it is said to have no end.
const LONGEST: Duration = Duration::from_secs(10);

/// How long, and how often, smaller values are looked for, and how long one of those runs may take.
const LOOKING: Duration = Duration::from_secs(10);
const TRIES: usize = 2000;
const ONE_TRY: Duration = Duration::from_secs(2);

/// How long the program may take to begin, and to end once it has panicked, which is not the test's doing:
/// on a machine with other work to do that can be longer than any run of it.
const SLOW: Duration = Duration::from_secs(60);

/// Whether every value is to be made and every smaller one tried, however long that takes, by
/// `DZ_TEST_PATIENT`: `dz`'s own tests say which those are, and no time may change it.
fn patient() -> bool {
    std::env::var_os("DZ_TEST_PATIENT").is_some()
}

/// What the program writes before each thing it says to `dz`, which ends with its line.
const MARK: &str = "\u{1}dz ";

/// How a test with parameters went.
pub struct Ran {
    pub ok: bool,
    /// How many values it was run with, and how many of those runs returned before its end.
    pub runs: u64,
    pub early: u64,
    /// The values it failed with, as a program writes them.
    pub values: Option<String>,
    /// What is to be said of them.
    pub note: Option<String>,
    /// What the test printed in the run that failed, or in all of them.
    pub stdout: String,
    pub stderr: String,
    pub crashed: Option<String>,
}

/// One start of the program.
#[derive(Default)]
struct Start {
    status: Option<ExitStatus>,
    stdout: String,
    /// Without what was said to `dz`, and of the last run only.
    stderr: String,
    /// The numbers of the last run.
    values: Vec<u64>,
    /// Where its lists are in them: how long it is, where each item begins, and where the last ends.
    lists: Vec<Vec<usize>>,
    made: String,
    runs: u64,
    early: u64,
    /// It ended while the values of that run were made, in a constructor.
    making: bool,
    /// The last run was stopped, since it did not end.
    endless: bool,
}

impl Start {
    fn ok(&self) -> bool {
        self.status.is_some_and(|s| s.success())
    }

    /// Where it failed: the line a panic names, which smaller values must name too, or what it crashed
    /// of.
    fn place(&self) -> String {
        let named = |l: &&str| l.contains(".dz:") && !l.starts_with("panic: ");
        match self.stderr.lines().find(named) {
            Some(line) => line.trim().to_owned(),
            None => format!("{:?}", self.status.map(|s| s.code())),
        }
    }
}

/// Starts the program and reads what it says, and ends it when one run has taken `longest` from when its
/// values were said, and has not panicked.
fn start(mut command: Command, longest: Duration) -> Option<Start> {
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().ok()?;
    let mut out = child.stdout.take()?;
    let mut err = child.stderr.take()?;
    let printed = std::thread::spawn(move || {
        let mut all = Vec::new();
        let _ = out.read_to_end(&mut all);
        all
    });
    let (send, said) = channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut part = vec![0; 1 << 16];
        while let Ok(n @ 1..) = err.read(&mut part) {
            if send.send(part[..n].to_vec()).is_err() {
                break;
            }
        }
    });
    let mut all = Vec::new();
    let mut begun = Instant::now();
    let mut endless = false;
    // Where what the last run printed begins.
    let mut of_run = None;
    loop {
        let panicked = |from: usize| all[from..].windows(7).any(|w| w == b"panic: ");
        let most = if of_run.is_none_or(panicked) { longest.max(SLOW) } else { longest };
        match said.recv_timeout(most.saturating_sub(begun.elapsed())) {
            Ok(part) => {
                if let Some(at) = part.iter().rposition(|b| *b == 1) {
                    begun = Instant::now();
                    of_run = Some(all.len() + at);
                }
                all.extend(part);
            }
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {
                endless = true;
                let _ = child.kill();
                break;
            }
        }
    }
    let status = child.wait().ok();
    let stdout = printed.join().unwrap_or_default();
    let mut start = Start { status, endless, ..Start::default() };
    start.stdout = String::from_utf8_lossy(&stdout).into_owned();
    start.read(&String::from_utf8_lossy(&all));
    Some(start)
}

impl Start {
    fn read(&mut self, said: &str) {
        let mut rest = said;
        while let Some(at) = rest.find(MARK) {
            self.stderr.push_str(&rest[..at]);
            let line = &rest[at + MARK.len()..];
            let end = line.find('\n').unwrap_or(line.len());
            rest = line.get(end + 1..).unwrap_or("");
            let line = line[..end].trim_end_matches('\r');
            let (what, line) = line.split_once(' ').unwrap_or((line, ""));
            let numbers =
                |s: &str| s.split(' ').filter_map(|n| n.parse().ok()).collect::<Vec<u64>>();
            match what {
                "values" | "making" => {
                    self.making = what == "making";
                    self.stderr.clear();
                    self.values = numbers(line);
                }
                "lists" => {
                    // `( 0 1 ( 2 3 4 ) 5 )`: a list may hold lists.
                    let mut open: Vec<Vec<usize>> = Vec::new();
                    self.lists.clear();
                    for word in line.split(' ') {
                        match (word, open.last_mut()) {
                            ("(", _) => open.push(Vec::new()),
                            (")", _) => self.lists.extend(open.pop()),
                            (n, Some(list)) => list.extend(n.parse::<usize>()),
                            _ => {}
                        }
                    }
                }
                "made" => self.made = line.to_owned(),
                "runs" => {
                    let n = numbers(line);
                    self.runs = n.first().copied().unwrap_or(0);
                    self.early = n.get(1).copied().unwrap_or(0);
                }
                _ => {}
            }
        }
        self.stderr.push_str(rest);
        // The test that `dz` wrote is in no file of the program's.
        let of_dz =
            |l: &&str| l.contains(dz_check::test_values::PREFIX) || l.contains("::dz_make_");
        if self.stderr.lines().any(|l| of_dz(&l)) {
            let kept: Vec<&str> = self.stderr.lines().filter(|l| !of_dz(l)).collect();
            self.stderr = kept.join("\n") + "\n";
        }
    }
}

/// Runs the test. `command` starts its program: with what it is given after the test's name, and
/// whether it is a run to look for a smaller failure.
pub fn run(command: &dyn Fn(&[&str], bool) -> Command, seed: u64) -> Option<Ran> {
    let seed = seed.to_string();
    let mut args = vec!["--seed", seed.as_str()];
    if patient() {
        args.push("patient");
    }
    let first = start(command(&args, false), LONGEST)?;
    let ok = first.ok() && !first.endless;
    if ok {
        return Some(Ran {
            ok,
            runs: first.runs,
            early: first.early,
            values: None,
            note: None,
            stdout: first.stdout,
            stderr: first.stderr,
            crashed: None,
        });
    }
    let given = |values: &[u64], longest: Duration| {
        let list: Vec<String> = values.iter().map(u64::to_string).collect();
        start(command(&["--values", &list.join(",")], true), longest)
    };
    let mut note = None;
    let mut found = first;
    // One that did not end is run again only to be told its values, which it says first.
    let again = if found.endless { ONE_TRY } else { LONGEST };
    if let Some(alone) = given(&found.values, again) {
        if found.endless {
            note = Some(format!("still running after {} seconds", LONGEST.as_secs()));
            found.made = alone.made;
        } else if alone.ok() || alone.place() != found.place() {
            // What the runs before it left in the program's statics is part of why.
            note = Some(
                "it fails only after the runs before it, so something outlives a run: a static?"
                    .to_owned(),
            );
            found.made = alone.made;
        } else {
            found = smallest(alone, &|values| given(values, ONE_TRY));
            if found.making {
                note = Some(
                    "a constructor stopped, before the test began: where that is its rule, give the \
                     test what the constructor takes, and return where it would stop"
                        .to_owned(),
                );
            }
        }
    }
    Some(Ran {
        ok,
        runs: 0,
        early: 0,
        values: (!found.made.is_empty()).then_some(found.made),
        note,
        crashed: found.status.filter(|_| !found.endless).and_then(crate::build::crash),
        stdout: found.stdout,
        stderr: found.stderr,
    })
}

/// The smallest failure at the place of `found` that is come to from it: fewer numbers, and then each
/// smaller, the first first.
fn smallest(found: Start, given: &dyn Fn(&[u64]) -> Option<Start>) -> Start {
    let place = found.place();
    let until = (!patient()).then(|| Instant::now() + LOOKING);
    let mut tried: HashSet<Vec<u64>> = HashSet::new();
    let mut best = found;
    // Whether `values` fail there too, which are then the best.
    let mut fails = |best: &mut Start, values: &[u64]| {
        let size = |v: &[u64]| (v.len(), v.to_vec());
        let late = tried.len() >= TRIES || until.is_some_and(|t| Instant::now() > t);
        if size(values) >= size(&best.values) || late || !tried.insert(values.to_vec()) {
            return false;
        }
        let Some(run) = given(values) else { return false };
        let smaller = size(&run.values) < size(&best.values);
        if run.ok() || run.endless || !smaller || run.place() != place {
            return false;
        }
        *best = run;
        true
    };
    loop {
        let before = best.values.clone();
        // Lists without an item, the last first, and without any.
        let mut l = 0;
        while l < best.lists.len() {
            let list = best.lists[l].clone();
            let (Some(&long), Some(&end)) = (list.first(), list.last()) else { break };
            let mut all = best.values.clone();
            if list.len() > 2 && end <= all.len() {
                all.drain(list[1]..end);
                all[long] = 0;
                if !fails(&mut best, &all) {
                    for i in (1..list.len() - 1).rev() {
                        let mut less = best.values.clone();
                        if best.lists.get(l).is_none_or(|now| now.len() <= i + 1) {
                            continue;
                        }
                        let now = &best.lists[l];
                        less.drain(now[i]..now[i + 1]);
                        less[now[0]] -= 1;
                        fails(&mut best, &less);
                    }
                }
            }
            l += 1;
        }
        // Each number: first those that can be anything, which most can.
        let with = |best: &Start, i: usize, n: u64| {
            let mut v = best.values.clone();
            v[i] = n;
            v
        };
        let mut i = 0;
        while i < best.values.len() {
            let zero = with(&best, i, 0);
            fails(&mut best, &zero);
            i += 1;
        }
        let mut i = 0;
        while i < best.values.len() {
            if best.values[i] > 0 {
                // For a type with a sign every other number is below zero: first those of its own side.
                for step in [2, 1] {
                    let Some(&n) = best.values.get(i) else { break };
                    let (mut passes, mut low) = (0, n / step);
                    while low - passes > 1 {
                        let half = passes + (low - passes) / 2;
                        let v = with(&best, i, half * step + n % step);
                        match fails(&mut best, &v) {
                            true => low = half,
                            false => passes = half,
                        }
                        if best.values.len() <= i {
                            break;
                        }
                    }
                }
                for less in [2, 1] {
                    if best.values.get(i).is_some_and(|n| *n >= less) {
                        let v = with(&best, i, best.values[i] - less);
                        fails(&mut best, &v);
                    }
                }
            }
            i += 1;
        }
        // Two that have to be as far apart as they are, or equal: both less by as much.
        for i in 0..best.values.len() {
            for j in i + 1..best.values.len() {
                let (Some(&a), Some(&b)) = (best.values.get(i), best.values.get(j)) else { break };
                // By twos, so that a number below zero stays one.
                let (mut by, mut over) = (0, a.min(b) / 2 + 1);
                while over - by > 1 {
                    // All of it first, which is nearly always right or nothing is.
                    let half =
                        if over == a.min(b) / 2 + 1 { over - 1 } else { by + (over - by) / 2 };
                    let mut v = best.values.clone();
                    if v.len() <= j {
                        break;
                    }
                    v[i] = a - half * 2;
                    v[j] = b - half * 2;
                    match fails(&mut best, &v) {
                        true => by = half,
                        false => over = half,
                    }
                }
                if let (Some(1..), Some(1..)) = (best.values.get(i), best.values.get(j)) {
                    let mut v = best.values.clone();
                    v[i] -= 1;
                    v[j] -= 1;
                    fails(&mut best, &v);
                }
            }
        }
        if best.values == before {
            return best;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The program that the test below starts, which is this one: it says its values, panics if it is
    /// asked to, and then is slow to end.
    #[test]
    fn slow_to_end() {
        let Ok(says) = std::env::var("DZ_SLOW_TO_END") else { return };
        eprintln!("{MARK}values 7\n{says}");
        std::thread::sleep(Duration::from_secs(3));
        std::process::exit(101);
    }

    /// A run that has panicked has ended, as far as the test is concerned, however long the machine
    /// takes over the rest of it; one that says nothing is stopped.
    #[test]
    fn one_that_panicked_is_never_said_to_be_still_running() {
        let run = |says: &str| {
            let mut this = Command::new(std::env::current_exe().unwrap());
            this.args(["--exact", "test_values::tests::slow_to_end", "--nocapture"]);
            this.env("DZ_SLOW_TO_END", says);
            start(this, Duration::from_millis(500)).unwrap()
        };
        let panicked = run("panic: assertion failed");
        assert!(!panicked.endless && !panicked.ok(), "{}", panicked.stderr);
        assert_eq!((panicked.values, panicked.stderr.contains("panic: ")), (vec![7], true));
        assert!(run("nothing of note").endless);
    }
}
