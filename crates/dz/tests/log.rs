//! The log (T-0513, spec §12.9): what each level says and leaves out of the C, the program's own
//! function in standard error's place, and a panic told to it. What the lines hold is
//! `tests/run/logging`'s.

use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::Duration;

fn project(name: &str, main: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz-log-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"talk\"\nsources = [\"src/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    dir
}

struct Ran {
    ok: bool,
    stdout: String,
    stderr: String,
}

fn dz(dir: &Path, args: &[&str]) -> Ran {
    dz_with(dir, args, &[])
}

fn dz_with(dir: &Path, args: &[&str], env: &[(&str, &str)]) -> Ran {
    let out = Command::new(env!("CARGO_BIN_EXE_dz"))
        .args(args)
        .current_dir(dir)
        .env_remove("DZ_PROFILE_OUT")
        .envs(env.iter().copied())
        .output()
        .unwrap();
    let text = |b: &[u8]| String::from_utf8_lossy(b).replace("\r\n", "\n");
    let ran =
        Ran { ok: out.status.success(), stdout: text(&out.stdout), stderr: text(&out.stderr) };
    let warned = ran.stderr.contains(": warning:") || ran.stderr.contains(": warning C");
    assert!(!warned, "the C compiler warned\n{}", ran.stderr);
    ran
}

/// [`dz_with`] of a program that must end by itself. One that hangs never ends, so the limit is far
/// past what the machine may keep one waiting: a limit of 30 s, and the soonest of three runs under
/// it, was the antivirus's to pass or fail (T-1562).
fn ends(name: &str, dir: &Path, args: &[&str], env: &[(&'static str, &'static str)]) -> Ran {
    let (tell, told) = std::sync::mpsc::channel();
    let (dir, env) = (dir.to_owned(), env.to_vec());
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let running = std::thread::spawn(move || {
        let args: Vec<&str> = args.iter().map(String::as_str).collect();
        let _ = tell.send(dz_with(&dir, &args, &env));
    });
    match told.recv_timeout(Duration::from_secs(300)) {
        Ok(ran) => ran,
        Err(std::sync::mpsc::RecvTimeoutError::Timeout) => panic!("{name}: it hung"),
        // It panicked, and said why.
        Err(_) => std::panic::resume_unwind(running.join().unwrap_err()),
    }
}

const LEVELS: &str =
    "fn costly(n: i32) -> i32 {\n    println!(\"asked for {}\", n)\n    return n\n}\n\n\
     on start() {\n    let only_logged = costly(1)\n    log_debug!(\"debug {}\", only_logged)\n    \
     log_debug!(\"debug {}\", costly(2))\n    log_info!(\"info {}\", costly(3))\n    \
     log_warn!(\"warn\")\n    log_error!(\"error {}\", 5)\n}\n";

/// `--log` picks the least that is said, `info` with none, and what is below it is not
/// evaluated.
#[test]
fn each_level_says_itself_and_what_is_above_it() {
    let dir = project("levels", LEVELS);
    let (debug, info, warn, error) = (
        "debug: debug 1 (src/main.dz:8:5)\ndebug: debug 2 (src/main.dz:9:5)\n",
        "info: info 3 (src/main.dz:10:5)\n",
        "warn: warn (src/main.dz:11:5)\n",
        "error: error 5 (src/main.dz:12:5)\n",
    );
    for (args, said, asked) in [
        (&["run"][..], [info, warn, error].concat(), "asked for 1\nasked for 3\n"),
        (&["run", "--log", "info"], [info, warn, error].concat(), "asked for 1\nasked for 3\n"),
        (
            &["run", "--log", "debug"],
            [debug, info, warn, error].concat(),
            "asked for 1\nasked for 2\nasked for 3\n",
        ),
        (&["run", "--log=warn"], [warn, error].concat(), "asked for 1\n"),
        (&["run", "--log", "error", "--release"], error.to_owned(), "asked for 1\n"),
        (&["run", "--flag", "std::LOG_ERROR"], error.to_owned(), "asked for 1\n"),
        (
            &["run", "--flag", "std::LOG_ERROR", "--log", "warn"],
            [warn, error].concat(),
            "asked for 1\n",
        ),
    ] {
        let ran = dz(&dir, args);
        assert!(ran.ok, "{args:?}: {}", ran.stderr);
        assert_eq!(ran.stderr, said, "{args:?}");
        assert_eq!(ran.stdout, asked, "{args:?}");
    }
    for (args, why) in [
        (&["run", "--log", "loud"][..], "`loud` is no level of the log"),
        (&["test", "--log"], "`--log` needs a level"),
    ] {
        let ran = dz(&dir, args);
        assert!(!ran.ok && ran.stderr.contains(why), "{args:?}: {}", ran.stderr);
        assert!(ran.stderr.contains("`debug`, `info`, `warn` or `error`"), "{}", ran.stderr);
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// The program's own C, without the runtime's.
fn c_of(dir: &Path) -> String {
    let mut all = String::new();
    for e in std::fs::read_dir(dir.join("build/c")).unwrap().flatten() {
        let p = e.path();
        let name = p.file_name().unwrap().to_string_lossy().into_owned();
        if name.starts_with("talk") && name.ends_with(".c") {
            all.push_str(&std::fs::read_to_string(&p).unwrap());
        }
    }
    assert!(!all.is_empty(), "no C of the program's");
    all
}

/// A call below the level leaves nothing in the C: not its text, its arguments, what they would
/// have allocated, nor a region for it.
#[test]
fn a_call_below_the_level_is_not_in_the_c() {
    let with = |log: &str| {
        format!(
            "fn describe(n: i32) -> String {{\n    let mut s = String()\n    for i in 0..n {{\n        \
             s.push_str(\"marker\")\n        s.push((65 + i) as char)\n    }}\n    return s\n}}\n\n\
             fn step(n: i32) -> i32 {{\n    {log}\n    return n + 1\n}}\n\n\
             on start() {{\n    println!(\"{{}} {{}}\", step(1), describe(1))\n}}\n"
        )
        .replace("(65 + i) as char", "'a'")
    };
    let step = |c: &str| {
        let from = c.find("int32_t talk__step(int32_t n) {").expect("no `step` in the C");
        c[from..from + c[from..].find("\n}").unwrap()].to_owned()
    };
    let none = project("none", &with("// nothing"));
    let off =
        project("off", &with("log_debug!(\"SAID {} {}\", format!(\"MADE {}\", n), describe(n))"));
    for dir in [&none, &off] {
        let ran = dz(dir, &["c", "--no-line-directives"]);
        assert!(ran.ok, "{}", ran.stderr);
    }
    let c = c_of(&off);
    assert!(!c.contains("SAID") && !c.contains("MADE") && !c.contains("log_"), "{}", step(&c));
    assert_eq!(step(&c), step(&c_of(&none)));
    let ran = dz(&off, &["c", "--no-line-directives", "--log", "debug"]);
    assert!(ran.ok, "{}", ran.stderr);
    assert!(c_of(&off).contains("SAID"), "`--log debug` leaves it out too");
    let _ = std::fs::remove_dir_all(&none);
    let _ = std::fs::remove_dir_all(&off);
}

/// What a call below the level would do to the program's values is refused in every build.
#[test]
fn every_level_is_checked_the_same() {
    let dir = project(
        "checked",
        "fn told(s: String) -> usize {\n    return s.byte_len()\n}\n\non start() {\n    \
         let s = String(\"text\")\n    log_debug!(\"{}\", told(s))\n    println!(\"{}\", s)\n}\n",
    );
    let [debug, error] = ["debug", "error"].map(|l| dz(&dir, &["check", "--log", l]));
    assert!(!debug.ok && debug.stderr.contains("DZ04"), "{}", debug.stderr);
    assert_eq!(debug.stderr, error.stderr);
    let _ = std::fs::remove_dir_all(&dir);
}

/// Two threads' lines never mix on standard error, long ones either.
#[test]
fn lines_of_several_threads_are_whole() {
    let dir = project(
        "threads",
        "fn work(id: i32) {\n    for _ in 0..500 {\n        log_info!(\"{}{:1500}\", id, id)\n        \
         log_warn!(\"short {}\", id)\n    }\n}\n\non start() {\n    \
         let mut threads = List<Thread>()\n    for id in 1..5 {\n        \
         threads.push(spawn(work, id))\n    }\n    for &mut t in threads {\n        t.join()\n    }\n}\n",
    );
    let ran = dz(&dir, &["run"]);
    assert!(ran.ok, "{}", ran.stderr);
    let mut lines = 0;
    for l in ran.stderr.lines() {
        let whole = (1..5).any(|id| {
            l == format!("warn: short {id} (src/main.dz:4:9)")
                || l == format!("info: {id}{id:>1500} (src/main.dz:3:9)")
        });
        assert!(whole, "a broken line: {l:?}");
        lines += 1;
    }
    assert_eq!(lines, 4000);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A panic is the log's last line, above `error`, with its stack in a debug build, and is on
/// standard error whatever the program's function does with it. A line logged in that function
/// goes to standard error rather than back to it.
#[test]
fn a_panic_is_told_to_the_programs_function() {
    let dir = project(
        "panic",
        "fn keep(level: LogLevel, text: &str, at: SourceLocation) {\n    \
         log_warn!(\"from inside\")\n    \
         println!(\"[{} at {}: {}]\", level, at.line, text)\n    Log::stderr(level, text, at)\n}\n\n\
         fn broken(xs: &[]i32, i: usize) -> i32 {\n    return xs[i]\n}\n\n\
         on start() {\n    Log::set_sink(keep)\n    log_info!(\"started\")\n    \
         let xs = [1, 2, 3]\n    println!(\"{}\", broken(xs, 7))\n}\n",
    );
    let ran = dz(&dir, &["run"]);
    assert!(!ran.ok);
    let inside = "warn: from inside (src/main.dz:2:5)\n";
    let stack = "stack, innermost first:\n  talk::broken at src/main.dz:8\n  \
                 talk::on start at src/main.dz:15";
    let said = "index 7 is out of bounds for length 3";
    assert_eq!(
        ran.stdout,
        format!("[info at 13: started]\n[panic at 8: {said}\n{stack}]\n"),
        "{}",
        ran.stderr
    );
    // Once, though the function writes it to standard error itself.
    let expected = format!(
        "{inside}info: started (src/main.dz:13:5)\npanic: {said}\n  at src/main.dz:8:12\n{stack}\n{inside}"
    );
    assert!(ran.stderr.starts_with(&expected), "{}", ran.stderr);
    assert_eq!(ran.stderr.matches(said).count(), 1, "{}", ran.stderr);

    // An optimised build keeps no stack; the panic is told all the same.
    let ran = dz(&dir, &["run", "--release"]);
    assert!(!ran.ok);
    assert!(ran.stdout.ends_with(&format!("[panic at 8: {said}]\n")), "{}", ran.stdout);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A program's function that cannot finish does not keep a panic from ending the program: it
/// waits for a lock the panicking code holds, or panics itself.
#[test]
fn a_panic_ends_the_program_whatever_its_function_does() {
    let main = |sink: &str| {
        format!(
            "static LINES: Mutex<List<String>> = Mutex<List<String>>(List<String>())\n\n\
             fn keep(level: LogLevel, text: &str, at: SourceLocation) {{\n    let _ = at\n    {sink}\n}}\n\n\
             fn draw() {{\n    let mut lines = LINES.lock()\n    \
             lines.get_mut().push(String(\"drawn\"))\n    panic!(\"while drawing {{}}\", 3)\n}}\n\n\
             on start() {{\n    Log::set_sink(keep)\n    log_info!(\"started\")\n    draw()\n}}\n"
        )
    };
    for (name, sink, also) in [
        (
            "held",
            "LINES.lock().get_mut().push(format!(\"{} {}\", level, text))",
            "its function waits for a lock",
        ),
        (
            "again",
            "if level == LogLevel::Panic {\n        panic!(\"in the log too: {}\", text)\n    }",
            "panic: in the log too: while drawing 3",
        ),
    ] {
        let dir = project(name, &main(sink));
        let ran = ends(name, &dir, &["run"], &[]);
        assert!(!ran.ok, "{name}");
        assert!(ran.stderr.starts_with("panic: while drawing 3\n"), "{name}: {}", ran.stderr);
        assert!(ran.stderr.contains(also), "{name}: {}", ran.stderr);
        // The profile is still written.
        let ran = dz(&dir, &["run", "--profile"]);
        assert!(ran.stderr.contains("profile written to"), "{name}: {}", ran.stderr);
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// `--track-memory`'s own panic is told too, though it holds the tracker's lock and the
/// function allocates; and what a long line takes is given back.
#[test]
fn the_log_under_track_memory() {
    let dir = project(
        "tracked",
        "fn keep(level: LogLevel, text: &str, at: SourceLocation) {\n    let _ = at\n    \
         let copy = format!(\"{} {} {}\", level, text.byte_len, text)\n    \
         println!(\"{}\", copy.byte_len())\n}\n\n\
         on start() {\n    log_info!(\"{:2000}\", 1)\n    Log::set_sink(keep)\n    \
         log_info!(\"{:2000}\", 1)\n}\n",
    );
    let ran = dz(&dir, &["run", "--track-memory"]);
    assert!(ran.ok, "{}", ran.stderr);
    assert!(!ran.stderr.contains("leak"), "{}", ran.stderr);
    assert_eq!(ran.stdout, "2010\n");

    // The capacity a `List` says it has is changed under it, so it frees too much.
    let dir2 = project(
        "wrong_free",
        "fn keep(level: LogLevel, text: &str, at: SourceLocation) {\n    let _ = at\n    \
         let copy = format!(\"{} {} and more text than is kept in place\", level, text)\n    \
         println!(\"{}\", copy)\n}\n\n\
         on start() {\n    Log::set_sink(keep)\n    let mut a = List<i64>()\n    a.push(1)\n    \
         let p: ^mut List<i64> = unsafe { &mut a }\n    \
         unsafe { (p as ^mut usize)[2] += 1 }\n    println!(\"{}\", a.len())\n}\n",
    );
    let ran = ends("wrong_free", &dir2, &["run", "--track-memory"], &[("DZ_REGIONS", "0")]);
    assert!(!ran.ok && ran.stderr.contains("panic: free of 24 bytes"), "{}", ran.stderr);
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::remove_dir_all(&dir2);
}

/// With the profiler on the lines are kept, for the program to read (spec §16.7); without it
/// there are none.
#[test]
fn a_profiled_program_reads_its_log() {
    let dir = project(
        "kept",
        "fn work() {\n    log_warn!(\"on another {}\", \"thread\")\n}\n\n\
         on start() {\n    for i in 0..9000 {\n        log_info!(\"line {}\", i)\n    }\n    \
         let mut t = spawn(work)\n    t.join()\n    let all = Profile::log(100000)\n    \
         println!(\"{}\", all.len())\n    let mut sorted = true\n    \
         for i in 1..all.len() {\n        sorted = sorted && all[i - 1].time <= all[i].time\n    }\n    \
         println!(\"{}\", sorted)\n    for &l in Profile::log(2) {\n        \
         println!(\"{} {} {} {}:{}\", l.thread, l.level, l.text, l.file, l.line)\n    }\n}\n",
    );
    let ran = dz(&dir, &["run", "--profile"]);
    assert!(ran.ok, "{}", ran.stderr);
    assert_eq!(
        ran.stdout,
        "8192\ntrue\n1 info line 8999 src/main.dz:7\n2 warn on another thread src/main.dz:2\n"
    );
    let ran = dz(&dir, &["run"]);
    assert!(ran.ok, "{}", ran.stderr);
    assert_eq!(ran.stdout, "0\ntrue\n");
    let _ = std::fs::remove_dir_all(&dir);
}

/// `dz test --log`: a failing test's log is with what it said.
#[test]
fn tests_take_a_level_too() {
    let dir = project(
        "tests",
        "#[test]\nfn fails() {\n    log_debug!(\"looking at {}\", 4)\n    panic!(\"broken\")\n}\n\n\
         on start() {}\n",
    );
    let ran = dz(&dir, &["test", "--log", "debug"]);
    assert!(ran.stdout.contains("debug: looking at 4 (src/main.dz:3:5)"), "{}", ran.stdout);
    let ran = dz(&dir, &["test"]);
    assert!(!ran.stdout.contains("looking") && ran.stdout.contains("broken"), "{}", ran.stdout);
    let _ = std::fs::remove_dir_all(&dir);
}
