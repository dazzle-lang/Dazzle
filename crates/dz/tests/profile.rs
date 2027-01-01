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
        .find(|p| {
            let name = p.file_name().unwrap().to_string_lossy().into_owned();
            name.ends_with(".json") && !name.ends_with(".trace.json")
        })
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
        "on start() {\n    let mut t = 0\n    for i in 0..3 {\n        t = t + work(i)\n    }\n    \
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
    let main = function(&r, "prof::on start").unwrap_or_else(|| panic!("no `main`: {r}"));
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
        "on start() {\n    let xs = [1, 2, 3]\n    let mut t = work(1)\n    \
         for i in 0..5 {\n        t = t + xs[i]\n    }\n    println!(\"{}\", t)\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("panic:"));
    let r = report(&dir);
    assert_eq!(function(&r, "prof::work").map(|f| f["calls"].clone()), Some(1.into()), "{r}");
    // `main` was on the stack when it panicked, and is counted as ended there.
    assert_eq!(function(&r, "prof::on start").map(|f| f["calls"].clone()), Some(1.into()), "{r}");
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
         on start() {\n    cycle()\n    let mut t = local()\n    {\n        let held = big() or return\n        \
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
         on start() {\n    let h = Holder{ first: chain(8) }\n    \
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
         on start() {\n    let (out, from) = channel<i32>()\n    \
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
    assert_eq!(contended["function"], "prof::on start", "{r}");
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
    assert!(text.contains("a Mutex           prof::on start  src/main.dz:"), "{text}");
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
    let dir = project("flag", "on start() {\n    println!(\"hi\")\n}\n");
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
    #profile("physics") {
        for _ in 0..3 {
            #profile("collide") {
                Time::sleep(Duration::from_millis(2))
            }
        }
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

on start() {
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
    let dir = project("off", "on start() {\n    println!(\"{}\", work(1))\n}\n");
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

/// The trace beside a report (T-0514), and each of its events that are not names.
fn trace(dir: &Path) -> (Value, Vec<Value>) {
    let path = dir.join("build/profile/prof.trace.json");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("no trace at {}: {e}", path.display()));
    let v: Value =
        serde_json::from_str(&text).unwrap_or_else(|e| panic!("not JSON ({e}):\n{text}"));
    let events: Vec<Value> =
        v["traceEvents"].as_array().unwrap().iter().filter(|e| e["ph"] != "M").cloned().collect();
    // On one thread, what begins in something ends in it: a viewer nests them by their times
    // alone. The last digit is rounded.
    let mut open: std::collections::HashMap<u64, Vec<f64>> = std::collections::HashMap::new();
    for e in events.iter().filter(|e| e["ph"] == "X") {
        let (from, long) = (e["ts"].as_f64().unwrap(), e["dur"].as_f64().unwrap());
        let open = open.entry(e["tid"].as_u64().unwrap()).or_default();
        open.retain(|end| *end > from + 0.002);
        assert!(open.last().is_none_or(|end| from + long <= end + 0.002), "{e} is half in another");
        open.push(from + long);
    }
    (v, events)
}

/// The names of the trace's threads.
fn track_names(trace: &Value) -> Vec<(u64, String)> {
    let all = trace["traceEvents"].as_array().unwrap().iter();
    all.filter(|e| e["name"] == "thread_name")
        .map(|e| (e["tid"].as_u64().unwrap(), e["args"]["name"].as_str().unwrap().to_owned()))
        .collect()
}

/// `--profile` writes a trace beside the report (T-0514): zones, calls of 100 microseconds or
/// more and the log's lines, each on its thread, in the form Perfetto and Chrome open.
#[test]
fn a_profiled_run_writes_a_trace() {
    let dir = project(
        "trace",
        "fn slow(n: i32) -> i32 {\n    Time::sleep(Duration::from_millis(2))\n    \
         return work(n) + work(n + 1) + work(n + 2) + work(n + 3) + work(n + 4) + work(n + 5) + work(n + 6) \
         + work(n + 7) + work(n + 8) + work(n + 9) + work(n + 10)\n}\n\n\
         fn on_a_thread(n: i32) {\n    #profile(\"job\") {\n        \
         log_warn!(\"job {}\", slow(n))\n    }\n}\n\n\
         on start() {\n    #profile(\"frame\") {\n        \
         #profile(\"in \\\"quotes\\\"\") {\n            slow(1)\n            \
         log_info!(\"two\\nlines, a \\\"quote\\\", a \\\\ and a \\t tab\")\n        }\n    }\n    \
         let mut t = spawn(on_a_thread, 5)\n    t.join()\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(stderr.contains("prof.trace.json, for https://ui.perfetto.dev"), "{stderr}");
    assert!(!stderr.contains("let go"), "{stderr}");
    assert_eq!(report(&dir)["trace_left_out"], 0);
    let (all, events) = trace(&dir);
    assert_eq!(all["otherData"]["earlier_events_left_out"], 0);
    let names = track_names(&all);
    assert_eq!(names.len(), 2, "{names:?}");
    assert_eq!(names[0], (1, "main".to_owned()));
    assert!(names[1].1.starts_with("thread 2, from ") && names[1].1.contains("main.dz:"));
    let of = |cat: &str, name: &str| -> Vec<&Value> {
        events.iter().filter(|e| e["cat"] == cat && e["name"] == name).collect()
    };
    let slow = of("call", "prof::slow");
    assert_eq!(slow.iter().map(|e| e["tid"].as_u64().unwrap()).collect::<Vec<_>>(), [1, 2]);
    assert!(slow.iter().all(|e| e["dur"].as_f64().unwrap() >= 1000.0), "{slow:?}");
    assert!(slow[0]["args"]["at"].as_str().unwrap().contains("main.dz:"), "{slow:?}");
    assert_eq!(of("call", "prof::on start").len(), 1);
    assert!(of("call", "prof::work").len() < 22, "every call is on it, and not the slow ones");
    let (frame, inner) = (of("zone", "frame")[0], of("zone", "in \"quotes\"")[0]);
    assert!(frame["ts"].as_f64() <= inner["ts"].as_f64(), "{frame} {inner}");
    assert_eq!(of("zone", "job")[0]["tid"], 2);
    let line = of("log", "info: two")[0];
    assert_eq!(line["args"]["text"], "two\nlines, a \"quote\", a \\ and a \t tab");
    let within = |outer: &Value, at: &Value| {
        let (from, at) = (outer["ts"].as_f64().unwrap(), at["ts"].as_f64().unwrap());
        from <= at && at <= from + outer["dur"].as_f64().unwrap()
    };
    assert!(within(frame, line), "{frame} {line}");
    let warned = events.iter().find(|e| e["args"]["level"] == "warn").unwrap();
    assert!(within(of("zone", "job")[0], warned) && warned["tid"] == 2, "{warned}");

    // `dz profile` says what the file is.
    let out = dz(&dir, &["profile", "build/profile/prof.trace.json"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("this is a run's trace"), "{stderr}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `#profile` blocks left by every way out of a block (D-0198): each is a zone, ended, and the
/// program prints what it does without the profiler.
#[test]
fn every_way_out_of_a_profile_block_ends_its_zone() {
    let dir = project("blocks", &profile_blocks());
    let expected = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/profile_blocks");
    let expected = std::fs::read_to_string(expected.join("expected.txt")).unwrap();
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success() && !stderr.contains("warning"), "{stderr}");
    let lines = |s: &str| s.lines().map(str::to_owned).collect::<Vec<_>>();
    assert_eq!(lines(&String::from_utf8_lossy(&out.stdout)), lines(&expected));
    let report = report(&dir);
    let mut zones: Vec<(String, u64)> = (report["zones"].as_array().unwrap().iter())
        .map(|z| (z["name"].as_str().unwrap().to_owned(), z["count"].as_u64().unwrap()))
        .collect();
    zones.sort();
    let wanted = [
        ("always", 2),
        ("cell", 17),
        ("closure", 2),
        ("deferred", 1),
        ("find", 2),
        ("frame", 1),
        ("from a macro", 1),
        ("job", 1),
        ("quarter", 3),
        ("quiet", 1),
        ("quiet inside", 1),
        ("read", 2),
        ("row", 3),
    ];
    assert_eq!(zones, wanted.map(|(n, c)| (n.to_owned(), c)));
    let _ = std::fs::remove_dir_all(&dir);
}

/// Without `--profile` a `#profile` block is the plain block: the same C, and the same places for
/// what it allocates (spec §16.7).
#[test]
fn a_profile_block_is_a_plain_block_with_the_profiler_off() {
    let source = profile_blocks();
    // Each `#profile(…) {` as `{`, on the same line.
    let mut plain = String::new();
    let mut rest = source.as_str();
    while let Some(at) = rest.find("#profile(").filter(|_| !rest.is_empty()) {
        let open = at + rest[at..].find(" {").unwrap() + 1;
        plain.push_str(&rest[..at]);
        rest = &rest[open..];
    }
    plain.push_str(rest);
    assert_ne!(plain, source);
    let dir = project("plain", &source);
    let mut built = Vec::new();
    for text in [source, plain] {
        std::fs::write(dir.join("src/main.dz"), text).unwrap();
        let out = dz(&dir, &["c"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut files: Vec<_> = std::fs::read_dir(dir.join("build/c"))
            .unwrap()
            .map(|e| e.unwrap().path())
            .filter(|p| p.is_file())
            .collect();
        files.sort();
        let c: Vec<_> =
            files.iter().map(|p| (p.clone(), std::fs::read_to_string(p).unwrap())).collect();
        assert!(c.len() > 3, "{files:?}");
        let out = dz(&dir, &["placements"]);
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        built.push((c, String::from_utf8_lossy(&out.stdout).into_owned()));
    }
    for ((path, a), (_, b)) in built[0].0.iter().zip(&built[1].0) {
        let differs = a.lines().zip(b.lines()).find(|(x, y)| x != y);
        assert!(a == b, "{}: {differs:?}", path.display());
    }
    assert_eq!(built[0].0.len(), built[1].0.len());
    assert_eq!(built[0].1, built[1].1);
    let _ = std::fs::remove_dir_all(&dir);
}

/// The program of `tests/run/profile_blocks`.
fn profile_blocks() -> String {
    let at =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/profile_blocks/src/main.dz");
    std::fs::read_to_string(at).unwrap().replace("\r\n", "\n")
}

/// A program that runs for hours keeps the end of it, in a file of a bounded size, and one that
/// panics has its trace too.
#[test]
fn a_trace_is_bounded_and_written_at_a_panic() {
    let dir = project(
        "trace-end",
        "on start() {\n    for i in 0..200000 {\n        #profile(\"tick\") {\n            \
         if i < 10000 {\n                log_info!(\"tick {}\", i)\n            }\n        }\n    }\n    \
         if work(1) != 0 {\n        panic!(\"over {}\", work(1))\n    }\n}\n",
    );
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success(), "{stderr}");
    // 200,000 zones and 10,001 lines, the panic's among them.
    let left_out = 200000 - (1 << 17) + 10001 - 8192;
    assert_eq!(report(&dir)["trace_left_out"], left_out);
    assert!(stderr.contains(&format!("{left_out} earlier calls, zones and lines")), "{stderr}");
    let (_, events) = trace(&dir);
    assert_eq!(events.iter().filter(|e| e["cat"] == "zone").count(), 1 << 17);
    assert_eq!(events.iter().filter(|e| e["cat"] == "log").count(), 8192);
    assert!(events.iter().any(|e| e["cat"] == "call" && e["name"] == "prof::on start"));
    let last = events.iter().rfind(|e| e["cat"] == "log").unwrap();
    assert!(last["name"].as_str().unwrap().starts_with("panic: over "), "{last}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz profile diff` compares two runs of one program, an edit between them (T-0514). How it
/// ranks and matches rows is `profile_diff.rs`'s.
#[test]
fn two_profiles_are_compared() {
    let source = |times: i32| {
        format!("on start() {{\n    let mut t = 0\n    for i in 0..{times} {{\n        t = work(i)\n    }}\n    println!(\"{{}}\", t)\n}}\n")
    };
    let dir = project("diff", &source(10));
    assert!(dz(&dir, &["run", "--profile"]).status.success());
    std::fs::copy(dir.join("build/profile/prof.json"), dir.join("before.json")).unwrap();
    let text = std::fs::read_to_string(dir.join("src/main.dz")).unwrap();
    let edited = format!("// Moved.\n{}", text.replace("0..10 ", "0..25 "));
    std::fs::write(dir.join("src/main.dz"), edited).unwrap();
    assert!(dz(&dir, &["run", "--profile"]).status.success());
    let out = dz(&dir, &["profile", "diff", "before.json", "build/profile/prof.json"]);
    let text = String::from_utf8_lossy(&out.stdout).replace("\r\n", "\n");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(text.starts_with("from before.json to build/profile/prof.json"), "{text}");
    let often = text.split("by how often they are called:\n").nth(1).unwrap();
    let first = often.lines().nth(1).unwrap();
    let row: Vec<&str> = first.split_whitespace().collect();
    assert_eq!(row[..5], ["+15", "+150.0%", "10", "25", "prof::work"], "{text}");
    assert!(row[5].ends_with("main.dz:2"), "{text}");
    for args in
        [&["profile", "diff", "before.json"][..], &["profile", "diff", "before.json", "none.json"]]
    {
        let out = dz(&dir, args);
        assert!(!out.status.success() && !out.stderr.is_empty(), "{args:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// Threads that wait for a shared region's lock are soon given a lane each (T-1632), and what one
/// of them frees another uses: with one lock they waited 167,000 times, and with blocks that wore
/// down as they were used again the region was 17 MiB.
#[test]
fn a_contended_shared_region_has_lanes() {
    let from = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/run/shared_lanes");
    let dir = project("lanes", "");
    std::fs::copy(from.join("src/main.dz"), dir.join("src/main.dz")).unwrap();
    let out = dz(&dir, &["run", "--profile"]);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "{stderr}");
    assert!(String::from_utf8_lossy(&out.stdout).trim().ends_with("true"), "{stderr}");
    let r = report(&dir);
    let waits = r["waits"].as_array().unwrap().iter().filter(|w| w["for"] == "region");
    let waited: u64 = waits.map(|w| w["waited"].as_u64().unwrap()).sum();
    assert!(waited < 20_000, "{waited} waits: {r}");
    let held = r["memory"]["most_held"].as_u64().unwrap();
    assert!(held < 4 << 20, "{held} bytes: {r}");
}
