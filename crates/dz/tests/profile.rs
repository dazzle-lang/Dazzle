//! `--profile` (T-0510): every function but a small one timed, and a report written at exit,
//! a panic's included, which `dz` reads back as text. Off, the C has no profiler in it.

use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;

fn project(name: &str, main: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-profile-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"prof\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    // `work` is long enough to be timed; `tiny` is what the C compiler inlines, so it is
    // its caller's time.
    let source = format!(
        "fn work(n: i32) -> i32 {{\n    let a = n + 1 + 2 + 3 + 4 + 5 + 6 + 7 + 8 + 9 + 10 + 11 + 12\n    \
         let b = a * 2 + a * 3 + a * 4 + a * 5 + a * 6 + a * 7\n    \
         if b > 1000000 {{\n        return 0\n    }}\n    return a + b + tiny(n)\n}}\n\n\
         fn tiny(n: i32) -> i32 {{\n    return n + 1\n}}\n\n{main}"
    );
    std::fs::write(dir.join("src/main.dz"), source).unwrap();
    dir
}

fn dz(dir: &Path, args: &[&str]) -> std::process::Output {
    let out = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(args)
        .current_dir(dir)
        .env_remove("DZ_PROFILE_OUT")
        .output()
        .unwrap();
    out
}

fn report(dir: &Path) -> Value {
    // The only one there, named after the project.
    let path = std::fs::read_dir(dir.join("build/profile"))
        .unwrap()
        .map(|e| e.unwrap().path())
        .find(|p| p.extension().is_some_and(|e| e == "json"))
        .expect("a profile");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("no profile at {}: {e}", path.display()));
    serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}):\n{text}"))
}

fn function<'a>(r: &'a Value, name: &str) -> Option<&'a Value> {
    r["functions"].as_array().unwrap().iter().find(|f| f["name"] == name)
}

#[test]
fn a_profiled_run_times_its_functions_and_writes_a_report() {
    let dir = project(
        "run",
        "fn main() {\n    let mut t = 0\n    for i in 0..3 {\n        t = t + work(i)\n    }\n    \
         println!(\"{}\", t)\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let r = report(&dir);
    assert_eq!(r["dz_profile"], 1, "{r}");
    assert_eq!(r["threads"], 1, "{r}");
    for key in ["wall_ns", "peak_memory_kib", "timed_calls"] {
        assert!(r[key].as_u64().is_some_and(|n| n > 0), "{key}: {r}");
    }
    let work = function(&r, "prof::work").unwrap_or_else(|| panic!("no `work`: {r}"));
    assert_eq!((work["calls"].as_u64(), work["line"].as_u64()), (Some(3), Some(1)), "{r}");
    assert!(work["file"].as_str().unwrap().ends_with("main.dz"), "{r}");
    let main = function(&r, "prof::main").unwrap_or_else(|| panic!("no `main`: {r}"));
    assert_eq!(main["calls"], 1, "{r}");
    // What `main` took includes `work`'s calls.
    assert!(main["total_ns"].as_u64() >= work["total_ns"].as_u64(), "{r}");
    assert!(function(&r, "prof::tiny").is_none(), "a small function is its caller's time: {r}");
    // The text beside it, and its top on standard error.
    let text = std::fs::read_to_string(dir.join("build/profile/prof.txt")).unwrap();
    assert!(text.starts_with("profile of prof: "), "{text}");
    assert!(text.contains("by own time:") && text.contains("prof::work"), "{text}");
    assert!(stderr.contains("profile written to"), "{stderr}");
    // `dz profile` reads it again.
    let again = dz(&dir, &["profile", "build/profile/prof.json"]);
    assert!(again.status.success());
    assert_eq!(String::from_utf8_lossy(&again.stdout), text);
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn a_run_that_panics_still_writes_its_report() {
    let dir = project(
        "panic",
        "fn main() {\n    let xs = [1, 2, 3]\n    let mut t = work(1)\n    \
         for i in 0..5 {\n        t = t + xs[i]\n    }\n    println!(\"{}\", t)\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("panic:"));
    let r = report(&dir);
    assert_eq!(function(&r, "prof::work").map(|f| f["calls"].clone()), Some(1.into()), "{r}");
    // `main` was on the stack when it panicked, and is counted as ended there.
    assert_eq!(function(&r, "prof::main").map(|f| f["calls"].clone()), Some(1.into()), "{r}");
    let _ = std::fs::remove_dir_all(&dir);
}

fn line_with<'a>(r: &'a Value, dir: &Path, text: &str) -> &'a Value {
    let source = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    let n = source.lines().position(|l| l.contains(text)).unwrap() as u64 + 1;
    let lines = r["memory"]["lines"].as_array().unwrap();
    let found = lines.iter().find(|l| l["line"] == n);
    found.unwrap_or_else(|| panic!("nothing allocated at line {n}, `{text}`: {r}"))
}

/// Memory is charged to the program's line, not `std`'s, whoever frees it and on whichever
/// thread (T-0511): what an `Rc` cycle keeps is leaked at the line that made it, and what the
/// program held at its most is there though it was freed long before the end.
#[test]
fn memory_is_charged_to_the_line_that_asked_for_it() {
    let dir = project(
        "memory",
        "struct Node {\n    pub next: Rc<Node> = null\n    pub room: List<u8> = List<u8>()\n}\n\n\
         fn cycle() {\n    let mut a = Rc<Node>(Node{}) // the cycle\n    let b = a.clone()\n    if let &mut n = a {\n        n.next = b\n    }\n}\n\n\
         fn big() -> Rc<Node> {\n    let mut n = Node{}\n    for _ in 0..100000 {\n        \
         n.room.push(1) // grows\n    }\n    return Rc<Node>(n) // kept\n}\n\n\
         fn local() -> usize {\n    let mut xs = List<i32>()\n    for i in 0..5000 {\n        \
         xs.push(i) // in a region\n    }\n    return xs.len()\n}\n\n\
         fn main() {\n    cycle()\n    let mut t = local()\n    {\n        let held = big() or return\n        \
         t += held.room.len()\n    }\n    println!(\"{}\", t)\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let r = report(&dir);
    let m = &r["memory"];
    assert_eq!(m["ended_early"], false, "{r}");
    assert!(m["most_held"].as_u64().unwrap() >= 100_000, "{r}");
    let n = |l: &Value, key: &str| l[key].as_u64().unwrap();
    let cycle = line_with(&r, &dir, "// the cycle");
    assert!(n(cycle, "heap_allocations") == 1 && n(cycle, "held_at_end") != 0, "{r}");
    let leaks = m["lines"].as_array().unwrap().iter().filter(|l| n(l, "held_at_end") != 0);
    assert_eq!(leaks.count(), 1, "{r}");
    let local = line_with(&r, &dir, "// in a region");
    assert!(n(local, "region_bytes") >= 20_000 && n(local, "heap_bytes") == 0, "{r}");
    // Whichever of the two the compiler chose for it, what `big` built is what was held.
    let grows = line_with(&r, &dir, "// grows");
    assert!(n(grows, "heap_bytes") + n(grows, "region_bytes") >= 100_000, "{r}");
    let sum =
        |key: &str| m[key].as_array().unwrap().iter().map(|l| n(l, "held_at_peak")).sum::<u64>();
    let at_peak = sum("lines") + sum("regions");
    assert!(at_peak >= 100_000 && at_peak <= m["most_held"].as_u64().unwrap(), "{r}");
    assert!(stderr.contains("leaked: the profile says which lines"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// The number of the line of `main.dz` that holds `text`.
fn line_of(dir: &Path, text: &str) -> u64 {
    let source = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    source.lines().position(|l| l.contains(text)).unwrap() as u64 + 1
}

/// A type's drops are counted and timed, its own time apart from that of the types inside it,
/// and once where it is inside itself (T-0515).
#[test]
fn drops_are_timed_by_type() {
    let dir = project(
        "drops",
        "struct Part {\n    pub name: String\n}\n\n\
         struct Slow {\n    pub parts: List<Part> = List<Part>()\n    pub next: Box<Slow> = null\n}\n\n\
         impl Drop for Slow {\n    fn drop(&mut self) {\n        \
         Time::sleep(Duration::from_millis(5))\n    }\n}\n\n\
         struct Holder {\n    pub first: Slow\n}\n\n\
         fn chain(n: i32) -> Slow {\n    let mut s = Slow{}\n    for i in 0..10 {\n        \
         s.parts.push(Part{ name: format!(\"part {} of a slow one, in a long name\", i) })\n    }\n    \
         if n > 1 {\n        s.next = Box<Slow>(chain(n - 1))\n    }\n    return s\n}\n\n\
         fn main() {\n    let h = Holder{ first: chain(8) }\n    \
         println!(\"{}\", h.first.parts.len())\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let r = report(&dir);
    let of = |ty: &str| -> (u64, u64, u64) {
        let all = r["drops"].as_array().unwrap();
        let d = all.iter().find(|d| d["type"] == ty).unwrap_or_else(|| panic!("no {ty}: {r}"));
        let n = |key: &str| d[key].as_u64().unwrap();
        (n("drops"), n("self_ns"), n("total_ns"))
    };
    let (slow, slow_own, slow_total) = of("prof::Slow");
    assert!(slow == 8 && slow_own >= 8 * 4_000_000, "{r}");
    // Each is inside the one before: added up as each took, they are 4.5 times the time.
    assert!(slow_total >= slow_own && slow_total < 2 * slow_own, "{r}");
    let (holders, holder_own, holder_total) = of("prof::Holder");
    assert!(holders == 1 && holder_own < holder_total && holder_total >= slow_total, "{r}");
    assert_eq!(of("prof::Part").0, 80, "{r}");
    assert_eq!(of("std::List<prof::Part>").0, 8, "{r}");
    let text = std::fs::read_to_string(dir.join("build/profile/prof.txt")).unwrap();
    let first = text.lines().skip_while(|l| !l.starts_with("drops, by type")).nth(2).unwrap();
    assert!(first.ends_with("  8  prof::Slow"), "{text}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A wait is told of the line of the program that waited, by what it waited for, and so are
/// the threads a line started (T-0515). A lock nobody holds is counted, and never timed.
#[test]
fn waits_and_threads_are_told_by_line() {
    let dir = project(
        "waits",
        "static TOTAL: Mutex<i64> = Mutex<i64>(0)\n\n\
         static SLOW: Once<i32> = Once<i32>(build)\n\n\
         fn build() -> i32 {\n    return 5\n}\n\n\
         fn hold(out: Sender<i32>) {\n    Time::sleep(Duration::from_millis(100))\n    \
         let mut t = TOTAL.lock()\n    out.send(1)\n    Time::sleep(Duration::from_millis(400))\n    \
         let n = t.get_mut()\n    n += SLOW.get() as i64 // built\n}\n\n\
         fn add(n: i64) {\n    let mut t = TOTAL.lock() // locked in add\n    \
         let to = t.get_mut()\n    to += n\n}\n\n\
         fn main() {\n    let (out, from) = channel<i32>()\n    \
         let mut holding = spawn(hold, out) // started\n    \
         let _ = from.recv() // received\n    \
         { let _held = TOTAL.lock() } // contended\n    holding.join()\n    \
         for _ in 0..1000 {\n        add(1)\n    }\n    \
         parallel { // both\n        add(1)\n        add(2)\n    }\n    \
         println!(\"{}\", TOTAL.lock().get())\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "1008", "{stderr}");
    let r = report(&dir);
    let wait = |what: &str, at: &str| -> &Value {
        let line = line_of(&dir, at);
        let all = r["waits"].as_array().unwrap();
        let found = all.iter().find(|w| w["for"] == what && w["line"] == line);
        found.unwrap_or_else(|| panic!("no {what} at line {line}, `{at}`: {r}"))
    };
    let n = |v: &Value, key: &str| v[key].as_u64().unwrap();
    let contended = wait("mutex", "// contended");
    assert_eq!((n(contended, "times"), n(contended, "waited")), (1, 1), "{r}");
    assert!(n(contended, "wait_ns") >= 100_000_000, "{r}");
    assert_eq!(contended["function"], "prof::main", "{r}");
    // Thread 1 is `main`'s.
    assert_eq!(contended["by_thread"][0]["thread"], 1, "{r}");
    assert!(n(wait("mutex", "// locked in add"), "times") == 1002, "{r}");
    let received = wait("receive", "// received");
    assert!(n(received, "waited") >= 1 && n(received, "wait_ns") >= 50_000_000, "{r}");
    assert_eq!(n(wait("once", "// built"), "waited"), 0, "{r}");
    assert_eq!(n(wait("parallel", "// both"), "times"), 1, "{r}");
    let starts = r["thread_starts"].as_array().unwrap();
    let spawned = starts.iter().find(|t| t["by"] == "spawn").unwrap();
    assert_eq!((n(spawned, "threads"), n(spawned, "joined")), (1, 1), "{r}");
    assert_eq!(n(spawned, "line"), line_of(&dir, "// started"), "{r}");
    assert!(n(spawned, "start_ns") > 0 && n(spawned, "run_ns") >= 400_000_000, "{r}");
    // The join waited for the thread's work, and a little for its end.
    assert!(n(spawned, "join_end_ns") <= n(spawned, "join_ns"), "{r}");
    assert_eq!(spawned["each"][0]["thread"], 2, "{r}");
    let text = std::fs::read_to_string(dir.join("build/profile/prof.txt")).unwrap();
    assert!(text.contains("a Mutex           prof::main  src/main.dz:"), "{text}");
    assert!(!text.contains("<std>/sync/mutex"), "a wait is told of `std`'s line\n{text}");
    assert!(stderr.contains("\nlocks: "), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a program that calls `exit` half-way was using is not a leak, whichever thread calls
/// it.
#[test]
fn what_is_held_at_an_early_exit_is_not_leaked() {
    let dir = corpus_copy("exit_on_a_thread");
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    let r = report(&dir);
    assert_eq!(r["memory"]["ended_early"], true, "{r}");
    assert!(!stderr.contains("leaked"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `std`'s `PROFILE` as a flag of its own would have it call a profiler that is not there,
/// which the C linker said.
#[test]
fn the_profile_flag_is_not_turned_on_by_hand() {
    let dir = project("flag", "fn main() {\n    println!(\"hi\")\n}\n");
    let out = dz(&dir, &["run", "--flag", "std::PROFILE"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    assert!(stderr.contains("DZ0309") && stderr.contains("`--profile` alone"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// What a running program reads (T-0512): the totals, its zones on every thread, and the
/// tables since a reading. Without `--profile` the same program reads zeros and empty tables.
#[test]
fn a_running_program_reads_its_own_profile() {
    let dir = project("api", API);
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    let line = |text: &str| line_of(&dir, text);
    let expected = format!(
        "on true\nbytes true\nmost true\ntime true\nzones 1 3\nzone physics true true\n\
         zone collide true true\nline prof::sums {}\nsums 1 true {}\nfound 1\ndrops 5 true\nquiet 0\n\
         threads 3 9\ndone true\n",
        line("// grows"),
        line("fn sums(")
    );
    assert_eq!(said, expected, "{stderr}");
    let r = report(&dir);
    let zones = r["zones"].as_array().unwrap();
    let physics = zones.iter().find(|z| z["name"] == "physics").unwrap();
    assert_eq!(physics["count"], 4, "{r}");
    let text = std::fs::read_to_string(dir.join("build/profile/prof.txt")).unwrap();
    assert!(text.contains("the program's zones:"), "{text}");

    let out = dz(&dir, &["run"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    let said = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert_eq!(
        said,
        "on false\nbytes false\nmost false\ntime false\nzones 0 0\nfound 0\nquiet 0\n\
         threads 0 0\ndone true\n",
        "{stderr}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

const API: &str = r#"fn sums(n: i32) -> i64 {
    let mut xs = List<i64>()
    for i in 0..n {
        xs.push(i as i64) // grows
    }
    let mut t: i64 = 0
    let mut odd: i64 = 0
    for &x in xs {
        t += x
        if x % 2 == 1 {
            odd += x * 3
        } else {
            odd -= x / 2
        }
    }
    for &mut x in xs {
        x = (x * 7 + 3) % 1000
        t += x - x / 3
    }
    return t + odd % 5
}

struct Unit {
    pub name: String
}

impl Drop for Unit {
    fn drop(&mut self) {
        name.clear()
    }
}

fn drop_some() {
    for i in 0..5 {
        let _u = Unit{ name: format!("unit {}", i) }
    }
}

fn physics() {
    let _outer = Profile::zone("physics")
    for _ in 0..3 {
        let _inner = Profile::zone("collide")
        Time::sleep(Duration::from_millis(2))
    }
}

fn row(t: &ProfileTables, name: &str) -> i64 {
    for &z in t.zones {
        if z.name == name {
            return z.count
        }
    }
    return 0
}

fn main() {
    let start = Profile::now()
    let tables = Profile::tables()
    let done = sums(100000)
    physics()
    drop_some()
    let spent = Profile::now() - start
    let since = Profile::tables().since(&tables)
    let on = spent.region_allocations != 0
    println!("on {}", on)
    println!("bytes {}", spent.region_bytes + spent.heap_bytes >= 800000)
    println!("most {}", spent.most_held >= 400000)
    println!("time {}", spent.time >= Duration::from_millis(6))
    println!("zones {} {}", row(&since, "physics"), row(&since, "collide"))
    for &z in since.zones {
        println!("zone {} {} {}", z.name, z.total_time >= Duration::from_millis(6), z.longest_time <= z.total_time)
    }
    if let &first = since.lines.get(0) {
        println!("line {} {}", first.function, first.line)
    }
    let mut found = 0
    for &f in since.functions {
        if f.name == "prof::sums" {
            found += 1
            println!("sums {} {} {}", f.calls, f.own_time <= f.total_time, f.line)
        }
    }
    println!("found {}", found)
    for &d in since.drops {
        if d.name == "prof::Unit" {
            println!("drops {} {}", d.count, d.own_time <= d.total_time)
        }
    }

    // Nothing happens between two readings of the tables but their own reading.
    let again = Profile::tables()
    println!("quiet {}", again.since(&again).functions.len())

    // On other threads, whose zones are the same rows.
    let before = Profile::tables()
    let mut threads = List<Thread>()
    for _ in 0..3 {
        threads.push(spawn(physics))
    }
    for &mut th in threads {
        th.join()
    }
    let after = Profile::tables().since(&before)
    println!("threads {} {}", row(&after, "physics"), row(&after, "collide"))
    println!("done {}", done != 0)
}
"#;

#[test]
fn without_profile_the_c_has_no_profiler() {
    let dir = project("off", "fn main() {\n    println!(\"{}\", work(1))\n}\n");
    let out = dz(&dir, &["c"]);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    for entry in std::fs::read_dir(dir.join("build/c")).unwrap() {
        let path = entry.unwrap().path();
        // The runtime's own has the profiler, behind `#if DZ_PROFILE`.
        if path.extension().is_some_and(|e| e == "c") && !path.ends_with("dz_rt.c") {
            let c = std::fs::read_to_string(&path).unwrap();
            assert!(!c.contains("dz_prof_"), "{} times a function", path.display());
        }
    }
    let h = std::fs::read_to_string(dir.join("build/c/dz_rt.h")).unwrap();
    assert!(!h.contains("#define DZ_PROFILE"), "the header turns the profiler on");
    assert!(!dir.join("build/profile").exists());
    let _ = std::fs::remove_dir_all(&dir);
}

/// A copy of `tests/run/<name>`, without its `build`.
fn corpus_copy(name: &str) -> PathBuf {
    fn copy_dir(from: &Path, to: &Path) {
        std::fs::create_dir_all(to).unwrap();
        for e in std::fs::read_dir(from).unwrap().flatten() {
            let p = e.path();
            if p.file_name().is_some_and(|n| n == "build") {
                continue;
            }
            if p.is_dir() {
                copy_dir(&p, &to.join(e.file_name()));
            } else {
                std::fs::copy(&p, to.join(e.file_name())).unwrap();
            }
        }
    }
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run").join(name);
    let to = std::env::temp_dir().join(format!("dz-profile-corpus-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&to);
    copy_dir(&from, &to);
    to
}

/// Programs that leave a function every way there is, `!->` failures, closures, generics and
/// threads, built profiled and optimised by the build's C compiler (`DZ_CC`, which is `cl`
/// on CI's msvc row), print what they print unprofiled, with no warning (invariant 7). Every
/// program in `tests/run` was checked so with clang and gcc when the profiler was built.
#[test]
fn profiled_programs_print_what_they_print_and_compile_warning_clean() {
    // `parallel_rc` frees on one thread what another allocated; `parse_numbers` sets a locale
    // that writes 1,5; `exit_beside_a_thread` ends with a thread running.
    for name in [
        "fallible_returns",
        "failure",
        "closures",
        "generics",
        "parallel_for",
        "statics",
        "parallel_rc",
        "parse_numbers",
        "exit_beside_a_thread",
        "threads",
        "mutex",
        "drop_ledger",
    ] {
        let dir = corpus_copy(name);
        let expected = std::fs::read_to_string(dir.join("expected.txt")).unwrap();
        let out = Command::new(env!("CARGO_BIN_EXE_dz"))
            .args(["run", "--profile", "--release"])
            .arg(&dir)
            .env_remove("DZ_PROFILE_OUT")
            .env_remove("DZ_REGIONS")
            .output()
            .unwrap();
        let stderr = String::from_utf8_lossy(&out.stderr);
        assert!(out.status.success(), "{name}: {stderr}");
        let warned = stderr.contains(": warning:") || stderr.contains(": warning C");
        assert!(!warned, "{name}: the C compiler warned\n{stderr}");
        let norm = |s: &str| s.replace("\r\n", "\n").trim_end().to_owned();
        assert_eq!(norm(&String::from_utf8_lossy(&out.stdout)), norm(&expected), "{name}");
        assert!(stderr.contains("profile written to"), "{name}: {stderr}");
        assert!(!stderr.contains("leaked"), "{name}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
