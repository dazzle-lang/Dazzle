//! `dz dev`: runs a program and swaps its code while it runs (T-1580).
//!
//! The process stays. It builds the program as `hot.rs` says, starts it, and waits to be asked
//! for the new code: by `dz dev reload` from another terminal, which is how an agent asks and which
//! gives back what the build said, or, with `--watch`, by a source file or one of `[build] files` saved. What is typed in its
//! own window is the program's, all of it: a word kept for `dz dev` is one the program never gets.
//! Each time it builds, and tells the program, which takes the new code between two ticks, or,
//! where its types have changed, ends and is started again.
//!
//! The builds are made by one process (T-1596), [`Compiler`], so that each begins with what the last
//! one read and checked, and in one that is not this, so that nothing a build does can end this.
//! It is asked on its standard input and says on its standard error what a build says, with a
//! line after it, [`SAID`]. One that ends is started again for the next build.
//!
//! Everything it says to the program and is asked is a file in `build/dev`: `next` names the
//! library to run, `answer` is what became of it, and `ask/<n>` is a question from another
//! process, whose answer goes to `ask/<n>.answer`.

use std::io::{BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStderr, ExitCode, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant, SystemTime};

/// How a build says that Cranelift left the program to C, whose code cannot go in one of Cranelift's.
pub const THROUGH_C_NOTE: &str = "note: built through C";

/// What a program ends with to be started again (`runtime/hot.c`).
const AGAIN: i32 = 86;
/// How long a program may take to come round to its next tick before `dz dev` says it waits.
const PATIENCE: Duration = Duration::from_secs(5);

/// How long its `start` may take: a game loads what it needs there, and one that fails has to be
/// told of by the reload that asked for it.
const START_PATIENCE: Duration = Duration::from_secs(30);

pub fn command(args: &[String]) -> ExitCode {
    let asks = ["reload", "restart", "stop", "status"];
    match args.first().map(String::as_str) {
        Some("--build") => {
            dz_driver::analyse_once();
            build_code(&args[1..], None)
        }
        Some("--builds") => build_when_asked(&args[1..]),
        Some(what) if asks.contains(&what) => ask(what, args.get(1).map_or(".", String::as_str)),
        _ => serve(args),
    }
}

fn folder(entry: &str) -> PathBuf {
    crate::project_root(entry).join("build").join("dev")
}

/// The line that says a build is over, but for `yes` or `no` after it: whether it has made the code.
/// No text of a program's is on a line that begins so.
const SAID: &str = "\u{1}dz dev built ";

/// A build for each line of standard input, until there are no more (T-1596).
fn build_when_asked(args: &[String]) -> ExitCode {
    dz_driver::analyse_again();
    for line in std::io::stdin().lines() {
        if line.is_err() {
            break;
        }
        let said = std::cell::Cell::new(false);
        let ready = || {
            if !said.replace(true) {
                eprintln!("{SAID}yes");
            }
        };
        if build_code(args, Some(&ready)) == ExitCode::SUCCESS {
            ready();
        } else if !said.get() {
            eprintln!("{SAID}no");
        }
    }
    ExitCode::SUCCESS
}

/// One build of what `dz dev` runs: what is wrong on standard error, and nothing else to say.
fn build_code(args: &[String], ready: Option<&dyn Fn()>) -> ExitCode {
    let mut given = vec!["build".to_owned()];
    given.extend(args.iter().cloned());
    let mut b = match crate::build_args(&given) {
        Ok(b) => b,
        Err(code) => return code,
    };
    b.options.hot = true;
    // What it says it built, on standard output, nobody reads.
    let args = crate::cbuild::CArgs {
        entry: &b.path,
        options: &b.options,
        compilers: b.compilers(),
        run: false,
        line_directives: b.line_directives,
        timings: b.timings,
        emit_only: false,
        program_args: &[],
        ready,
        warned: false,
    };
    crate::build_by(b.backend, args)
}

/// The process that makes `dz dev`'s builds.
struct Compiler {
    process: Child,
    says: BufReader<ChildStderr>,
    /// The `dz` it is, by size and time: another put in its place makes the next build.
    of: Option<(u64, SystemTime)>,
}

/// The `dz` there is now.
fn this_dz() -> Option<(u64, SystemTime)> {
    let meta = std::fs::metadata(std::env::current_exe().ok()?).ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

impl Compiler {
    /// One that builds what `args` say.
    fn start(args: &[String]) -> std::io::Result<Compiler> {
        let of = this_dz();
        let mut c = std::process::Command::new(std::env::current_exe()?);
        c.args(["dev", "--builds"]).args(args);
        let mut process =
            c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped()).spawn()?;
        let says = BufReader::new(process.stderr.take().expect("it is piped"));
        Ok(Compiler { process, says, of })
    }

    /// Builds what is there now: whether it did, and what was said. `None` if it has ended before it
    /// was asked.
    fn build(&mut self) -> Option<(bool, String)> {
        let asks = self.process.stdin.as_mut()?;
        asks.write_all(b"build\n").and_then(|()| asks.flush()).ok()?;
        let (mut said, mut line) = (Vec::new(), Vec::new());
        loop {
            line.clear();
            if !matches!(self.says.read_until(b'\n', &mut line), Ok(1..)) {
                break;
            }
            // What a build prints may end in no newline.
            let at = line.windows(SAID.len()).position(|w| w == SAID.as_bytes());
            said.extend_from_slice(&line[..at.unwrap_or(line.len())]);
            if let Some(at) = at {
                let good = line[at + SAID.len()..].starts_with(b"yes");
                return Some((good, String::from_utf8_lossy(&said).trim_end().to_owned()));
            }
        }
        // It has crashed, and what it said of that is all there is to say.
        let status = self.process.wait().ok()?;
        let said = String::from_utf8_lossy(&said).trim_end().to_owned();
        let how = format!("error: the build ended with {status}");
        Some((false, if said.is_empty() { how } else { format!("{said}\n{how}") }))
    }
}

impl Drop for Compiler {
    /// It ends once there is nothing more to read, and what it still writes is only for a next build.
    fn drop(&mut self) {
        drop(self.process.stdin.take());
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

/// Asks the `dz dev` running in `entry`'s project, and says what it answers.
fn ask(what: &str, entry: &str) -> ExitCode {
    let dir = folder(entry);
    if !running(&dir) {
        eprintln!(
            "error: no `dz dev` is running in {}\n  = help: start one there with `dz dev`, and \
             leave it running",
            crate::project_root(entry).display()
        );
        return ExitCode::FAILURE;
    }
    let asks = dir.join("ask");
    let name = format!("{}-{:x}", std::process::id(), now().as_nanos());
    let answer = asks.join(format!("{name}.answer"));
    if let Err(e) = put(&asks.join(&name), what) {
        eprintln!("error: cannot write in {}: {e}", asks.display());
        return ExitCode::FAILURE;
    }
    loop {
        if let Ok(text) = std::fs::read_to_string(&answer) {
            let _ = std::fs::remove_file(&answer);
            let (first, rest) = text.split_once('\n').unwrap_or((&text, ""));
            if first == "ok" {
                println!("{}", rest.trim_end());
                return ExitCode::SUCCESS;
            }
            eprintln!("{}", rest.trim_end());
            return ExitCode::FAILURE;
        }
        if !running(&dir) {
            eprintln!("error: `dz dev` ended before it answered");
            return ExitCode::FAILURE;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn now() -> Duration {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default()
}

/// Writes `text` where a reader finds all of it or nothing.
fn put(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let temp = path.with_extension(format!("new-{}", std::process::id()));
    std::fs::write(&temp, text)?;
    // A reader may have the one before open for a moment, which Windows then keeps.
    let mut tries = 0;
    loop {
        match std::fs::rename(&temp, path) {
            Err(_) if tries < 200 => {
                tries += 1;
                std::thread::sleep(Duration::from_millis(2));
            }
            done => return done,
        }
    }
}

/// Whether a `dz dev` has `dir`: it writes the time there twice a second.
fn running(dir: &Path) -> bool {
    let at = std::fs::metadata(dir.join("on")).and_then(|m| m.modified());
    at.is_ok_and(|t| t.elapsed().map_or(true, |d| d < Duration::from_secs(3)))
}

/// Code the program has been given and has not answered about.
struct Given {
    /// The library, as `next` names it, and what it was copied from.
    name: String,
    code: Option<SystemTime>,
    /// When it was asked for: the build is in what a swap takes.
    since: Instant,
    /// Whether the program begins with it, and so runs its `start`.
    starts: bool,
}

enum Event {
    /// Another process's question, and where its answer goes.
    Ask(String, PathBuf),
    Saved(PathBuf),
}

struct Session {
    root: PathBuf,
    dir: PathBuf,
    /// What a build is given: the project and the flags.
    build: Vec<String>,
    compiler: Option<Compiler>,
    program_args: Vec<String>,
    child: Option<Child>,
    /// How many libraries have been given out, each under a name of its own.
    given: usize,
    /// The library and the base as the program last took them.
    code: Option<SystemTime>,
    base: Option<SystemTime>,
    waits: Option<Given>,
}

fn serve(args: &[String]) -> ExitCode {
    let watch = args.iter().any(|a| a == "--watch");
    let mut given = vec!["run".to_owned()];
    given.extend(args.iter().filter(|a| *a != "--watch").cloned());
    let b = match crate::build_args(&given) {
        Ok(b) => b,
        Err(code) => return code,
    };
    if let Some((what, help)) = not_run(&b) {
        eprintln!("error: `dz dev` does not run {what}\n  = help: {help}");
        return ExitCode::FAILURE;
    }
    let dir = folder(&b.path);
    if running(&dir) {
        eprintln!(
            "error: a `dz dev` is running here already\n  = help: `dz dev reload` asks it to take \
             your changes, and `dz dev stop` ends it"
        );
        return ExitCode::FAILURE;
    }
    let _ = std::fs::remove_dir_all(dir.join("ask"));
    let _ = std::fs::remove_dir_all(dir.join("run"));
    if let Err(e) = put(&dir.join("on"), "") {
        eprintln!("error: cannot write in {}: {e}", dir.display());
        return ExitCode::FAILURE;
    }
    let root = crate::project_root(&b.path);
    let root = root.canonicalize().map(plain).unwrap_or(root);
    let mut flags: Vec<String> = given[1..].iter().take_while(|a| *a != "--").cloned().collect();
    if !flags.contains(&b.path) {
        flags.insert(0, b.path.clone());
    }
    let mut s = Session {
        dir: dir.canonicalize().map(plain).unwrap_or(dir),
        root: root.clone(),
        build: flags,
        compiler: None,
        program_args: b.program_args.clone(),
        child: None,
        given: 0,
        code: None,
        base: None,
        waits: None,
    };
    let (send, events) = mpsc::channel();
    listen(&s.dir, send.clone());
    if watch {
        watch_files(root, PathBuf::from(&b.path), send);
    }
    let how = if watch { "each save" } else { "`dz dev reload` in another terminal" };
    eprintln!("{how} puts your changes in the program as it runs; `dz dev stop` ends it");
    let (_, said) = s.reload();
    eprintln!("{said}");
    let code = s.run(&events);
    let _ = std::fs::remove_file(s.dir.join("on"));
    code
}

/// What `b` asks for, where it is no program whose code can be swapped, and what does it.
fn not_run(b: &crate::BuildArgs) -> Option<(&'static str, &'static str)> {
    let entry = Path::new(&b.path);
    if dz_project::build_target(entry, b.options.target) == dz_project::Target::Web {
        return Some((
            "a web page",
            "`dz run --target web` does; without `--target` it is run here",
        ));
    }
    if dz_project::build_output(entry) != dz_project::OutputKind::Executable {
        return Some((
            "a library",
            "`dz build` makes it, for a program in another language to use",
        ));
    }
    let profiled = ("a program that is profiled", "`dz run --profile` does");
    b.options.profile.then_some(profiled)
}

/// `\\?\C:\x` as `C:\x`: what a C compiler and a program's own messages take.
fn plain(p: PathBuf) -> PathBuf {
    match p.to_str().and_then(|s| s.strip_prefix(r"\\?\")) {
        Some(s) if !s.starts_with("UNC") => PathBuf::from(s),
        _ => p,
    }
}

/// Says twice a second that this one is here, to who would ask and to the program, which ends
/// where it no longer does; and gives what others ask.
fn listen(dir: &Path, send: mpsc::Sender<Event>) {
    let (on, asks) = (dir.join("on"), dir.join("ask"));
    std::thread::spawn(move || {
        let mut said: Option<Instant> = None;
        let mut times = 0u64;
        loop {
            if said.is_none_or(|s| s.elapsed() > Duration::from_millis(500)) {
                said = Some(Instant::now());
                times += 1;
                let _ = std::fs::write(&on, format!("{} {times}", std::process::id()));
            }
            for entry in std::fs::read_dir(&asks).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.extension().is_some() {
                    continue;
                }
                let Ok(what) = std::fs::read_to_string(&path) else { continue };
                let answer = path.with_extension("answer");
                if std::fs::remove_file(&path).is_ok()
                    && send.send(Event::Ask(what, answer)).is_err()
                {
                    return;
                }
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    });
}

/// Tells of a source file or a manifest written under `root`, or of any file that goes with the
/// program of the project at `entry` (`[build] files`), once writing has stopped for a moment: an
/// editor saves several at once, and a formatter writes one twice.
fn watch_files(root: PathBuf, entry: PathBuf, send: mpsc::Sender<Event>) {
    /// The last written of the files in `dir`, and how many there are: of the sources, or of `all`.
    fn newest(dir: &Path, all: bool, best: &mut Option<(SystemTime, PathBuf)>, count: &mut usize) {
        for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let path = entry.path();
            let name = entry.file_name();
            let Ok(kind) = entry.file_type() else { continue };
            if kind.is_dir() {
                if name != "build" && !name.to_string_lossy().starts_with('.') {
                    newest(&path, all, best, count);
                }
                continue;
            }
            let source =
                all || path.extension().is_some_and(|e| e == "dz") || name == "dazzle.toml";
            let Some(time) =
                entry.metadata().ok().filter(|_| source).and_then(|m| m.modified().ok())
            else {
                continue;
            };
            *count += 1;
            if best.as_ref().is_none_or(|(t, _)| time > *t) {
                *best = Some((time, path));
            }
        }
    }
    let look = move || {
        let (mut best, mut count) = (None, 0);
        newest(&root, false, &mut best, &mut count);
        for named in dz_project::build_files(&entry) {
            let path = root.join(named);
            match std::fs::metadata(&path) {
                Ok(m) if m.is_dir() => newest(&path, true, &mut best, &mut count),
                Ok(m) => {
                    count += 1;
                    if let Ok(time) = m.modified() {
                        if best.as_ref().is_none_or(|(t, _)| time > *t) {
                            best = Some((time, path));
                        }
                    }
                }
                Err(_) => {}
            }
        }
        (best, count)
    };
    std::thread::spawn(move || {
        let mut seen = look();
        loop {
            std::thread::sleep(Duration::from_millis(150));
            let mut found = look();
            if found == seen {
                continue;
            }
            loop {
                std::thread::sleep(Duration::from_millis(100));
                let again = look();
                if again == found {
                    break;
                }
                found = again;
            }
            seen = found;
            let path = seen.0.as_ref().map(|(_, p)| p.clone()).unwrap_or_default();
            if send.send(Event::Saved(path)).is_err() {
                return;
            }
        }
    });
}

impl Session {
    fn run(&mut self, events: &mpsc::Receiver<Event>) -> ExitCode {
        loop {
            match events.recv_timeout(Duration::from_millis(50)) {
                Ok(Event::Saved(path)) => {
                    let name = path.file_name().unwrap_or_default().to_string_lossy();
                    let (_, said) = self.reload();
                    eprintln!("{name}: {said}");
                }
                Ok(Event::Ask(what, answer)) => {
                    let stops = what == "stop";
                    let (good, said) = match what.as_str() {
                        "reload" => self.reload(),
                        "restart" => self.restart(),
                        "status" => (true, self.status()),
                        "stop" => (true, "stopped".to_owned()),
                        _ => (false, format!("`dz dev` does not know `{what}`")),
                    };
                    if !stops {
                        if what != "status" {
                            eprintln!("{said}");
                        }
                        let _ =
                            put(&answer, &format!("{}\n{said}\n", if good { "ok" } else { "no" }));
                        continue;
                    }
                    let code = self.stop();
                    let _ = put(&answer, &format!("ok\n{said}\n"));
                    return code;
                }
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                // Nothing asks any more: the program is all there is to wait for.
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            let news = match self.waits {
                Some(_) => self.answer().map(|(_, said)| said),
                None => self.ended(),
            };
            if let Some(how) = news {
                eprintln!("{how}");
            }
        }
    }

    fn status(&mut self) -> String {
        let runs = self.child.as_mut().is_some_and(|c| matches!(c.try_wait(), Ok(None)));
        format!("the program is {}", if runs { "running" } else { "not running" })
    }

    /// How the program ended, if it has since it was last asked.
    fn ended(&mut self) -> Option<String> {
        let status = self.child.as_mut()?.try_wait().ok()??;
        self.waits = None;
        self.child = None;
        let next = "`dz dev reload` in another terminal starts it again";
        Some(match (status.code(), crate::build::crash(status)) {
            (Some(0), _) => format!("the program has ended; {next}"),
            (_, Some(what)) => format!("the program crashed: {what}; {next}"),
            (Some(n), None) => format!("the program ended with {n}; {next}"),
            // Off Windows a panic ends it by a signal, as someone who stops it does.
            (None, None) => format!("the program ended with {status}; {next}"),
        })
    }

    /// Builds what is there now: the error, if it does not build.
    fn build(&mut self) -> Result<String, String> {
        // One that something else ended has not been asked, so another is.
        for _ in 0..2 {
            let mut compiler = match self.compiler.take().filter(|c| c.of == this_dz()) {
                Some(c) => c,
                None => {
                    Compiler::start(&self.build).map_err(|e| format!("error: cannot build: {e}"))?
                }
            };
            if let Some((good, said)) = compiler.build() {
                // One that has crashed cannot be asked again, which the next build finds.
                self.compiler = Some(compiler);
                return if good { Ok(said) } else { Err(said) };
            }
        }
        Err("error: the build cannot be asked for".to_owned())
    }

    /// Builds, and puts the new code in the running program, or starts it if it is not running.
    fn reload(&mut self) -> (bool, String) {
        let started = Instant::now();
        let warned = match self.build() {
            Ok(warned) => warned,
            Err(said) => {
                let runs = match self.child {
                    Some(_) => "the program runs on as it was",
                    None => "the program was not started",
                };
                return (false, format!("{said}\n{runs}"));
            }
        };
        let warned = if warned.is_empty() { warned } else { format!("{warned}\n") };
        let files = self.files();
        let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let (code, base) = (time(&files.code), time(&files.base));
        // It may have ended while the build ran.
        let _ = self.ended();
        if self.child.is_none() {
            let (good, said) = self.start(&files);
            return (good, format!("{warned}{said}"));
        }
        if code == self.code && base == self.base {
            // Of the code, that is: a file the program reads may have, which a `reload` reads
            // again (T-1605).
            self.given += 1;
            let name = format!("reload-{}", self.given);
            if let Err(e) = put(&self.dir.join("next"), &name) {
                return (false, format!("error: cannot write in {}: {e}", self.dir.display()));
            }
            self.waits = Some(Given { name, code, since: started, starts: false });
            let (good, said) = self.wait_answer();
            return (good, format!("{warned}{said}"));
        }
        if base != self.base {
            self.end_child("again");
            let (good, said) = self.start(&files);
            let why = match warned.contains(THROUGH_C_NOTE) {
                true => "it is built through C from here on",
                false => "a C library or `dz` itself has changed",
            };
            return (good, format!("{warned}{said} again: {why}"));
        }
        let name = match self.give(&files.code) {
            Ok(name) => name,
            Err(said) => return (false, said),
        };
        self.waits = Some(Given { name, code, since: started, starts: false });
        let (good, said) = self.wait_answer();
        (good, format!("{warned}{said}"))
    }

    /// What the program says of the code it was given, or that it has not yet.
    fn wait_answer(&mut self) -> (bool, String) {
        let given = Instant::now();
        loop {
            // The answer may have started it again.
            let starts = self.waits.as_ref().is_some_and(|w| w.starts);
            if let Some(answer) = self.answer() {
                return answer;
            }
            if given.elapsed() > if starts { START_PATIENCE } else { PATIENCE } {
                let took = given.elapsed().as_secs();
                let said = if starts {
                    format!("built, and the program is still in its `start` after {took} s")
                } else {
                    format!(
                        "built; the program takes it when what it is in ends, which has taken \
                         {took} s so far"
                    )
                };
                return (true, said);
            }
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// What became of the code the program was given: nothing yet, or whether that is good news and
    /// what to say of it.
    fn answer(&mut self) -> Option<(bool, String)> {
        // Asked before the answer is read: a program that says `again` ends right after, and one
        // seen to have ended once nothing was read would be taken for one that said nothing
        // (T-1602).
        let gone = self.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
        let waits = self.waits.as_ref()?;
        let text = std::fs::read_to_string(self.dir.join("answer")).unwrap_or_default();
        let mut lines = text.lines();
        let (word, of) = (lines.next().unwrap_or(""), lines.next().unwrap_or(""));
        // One about a library before it may come after it was given.
        if of == waits.name {
            let why = lines.collect::<Vec<_>>().join(" ");
            let (code, took) = (waits.code, waits.since.elapsed().as_secs_f64());
            self.waits = None;
            return Some(match word {
                "started" => (true, "the program has started".to_owned()),
                "swapped" => {
                    self.code = code;
                    let kept = if why.is_empty() { String::new() } else { format!(": {why}") };
                    (true, format!("swapped in {took:.2} s{kept}"))
                }
                "reloaded" => {
                    (true, "the code has not changed; every `reload` has run again".to_owned())
                }
                "nothing" => (true, "nothing has changed".to_owned()),
                "again" => {
                    self.wait_child();
                    let (good, said) = self.start(&self.files());
                    (good, format!("{said} again: {why}"))
                }
                _ => (false, format!("the new code was not taken: {why}")),
            });
        }
        if gone {
            Some((false, self.ended()?))
        } else {
            None
        }
    }

    fn files(&self) -> crate::hot::Files {
        crate::hot::files_in(&self.dir.join("c").join("bin"))
    }

    /// The program from its beginning, with the code as it is.
    fn restart(&mut self) -> (bool, String) {
        if let Err(said) = self.build() {
            return (false, said);
        }
        self.end_child("again");
        let files = self.files();
        self.start(&files)
    }

    /// Names a copy of `code` as the library to run: Windows does not let the next build write
    /// over one that is loaded, and no system loads a second one from the same path.
    fn give(&mut self, code: &Path) -> Result<String, String> {
        let run = self.dir.join("run");
        self.given += 1;
        let ext = code.extension().unwrap_or_default().to_string_lossy().into_owned();
        let to = run.join(format!("code-{}.{ext}", self.given));
        let copied = std::fs::create_dir_all(&run).and_then(|()| std::fs::copy(code, &to));
        copied
            .and_then(|_| put(&self.dir.join("next"), &to.to_string_lossy()))
            .map(|()| to.to_string_lossy().into_owned())
            .map_err(|e| format!("error: cannot write {}: {e}", to.display()))
    }

    fn start(&mut self, files: &crate::hot::Files) -> (bool, String) {
        let time = |p: &Path| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let name = match self.give(&files.code) {
            Ok(name) => name,
            Err(said) => return (false, said),
        };
        (self.code, self.base) = (time(&files.code), time(&files.base));
        self.waits = Some(Given { name, code: self.code, since: Instant::now(), starts: true });
        let mut c = std::process::Command::new(&files.host);
        // In the project's folder, where the files it names are.
        c.args(&self.program_args).current_dir(&self.root).env("DZ_DEV", &self.dir);
        match c.spawn() {
            Ok(child) => {
                self.child = Some(child);
                self.wait_answer()
            }
            Err(e) => (false, format!("error: cannot run {}: {e}", files.host.display())),
        }
    }

    /// Asks the program to end, as `word` says, and sees that it does.
    fn end_child(&mut self, word: &str) {
        if self.child.is_none() {
            return;
        }
        self.waits = None;
        let _ = put(&self.dir.join("next"), word);
        self.wait_child();
    }

    fn wait_child(&mut self) {
        let Some(mut child) = self.child.take() else { return };
        let asked = Instant::now();
        while matches!(child.try_wait(), Ok(None)) {
            if asked.elapsed() > PATIENCE {
                eprintln!("the program did not end when it was asked to, so it was stopped");
                let _ = child.kill();
                let _ = child.wait();
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        if let Ok(status) = child.wait() {
            if status.code() != Some(AGAIN) && !status.success() {
                eprintln!("the program ended with {status}");
            }
        }
    }

    fn stop(&mut self) -> ExitCode {
        self.end_child("stop");
        ExitCode::SUCCESS
    }
}
