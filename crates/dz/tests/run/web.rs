//! Programs built for the web.

use super::*;

/// What runs on the host alone, each with why. Listed, not skipped silently: a program that
/// starts working on the web, or that is gone, fails the test until it is taken off.
const HOST_ONLY: &[(&str, &str)] = &[
    ("region_stack", "it tests the region stack, which the web has not yet (T-0479)"),
    // A web build has threads when its Dazzle code can start one (T-0503); one started by
    // the program's own C library is not seen, and that library's `pthread_create` fails.
    ("atomics", "its C library starts the threads, which a web build does not see (T-0503)"),
    ("mutex", "its C library starts the threads, which a web build does not see (T-0503)"),
    // `exit_on_a_thread_yielding` is the one that runs there.
    (
        "exit_on_a_thread",
        "`main` never yields, so the page never hears that a thread called `exit`",
    ),
    ("exit_on_many_threads", "64 threads are 64 workers of a page"),
    ("thread_statics", "its C library starts the threads, which a web build does not see (T-0503)"),
];

/// Every program in `tests/run/` built for the web and run by Node, against `expected.web.txt`
/// where its output is the target's (a `usize`'s size, its last value), else the
/// `expected.txt` the host is held to (T-0502). Ignored without Emscripten; CI's `web` job
/// runs it with `--ignored`. A web build is slow, `emcc` linking each, so `DZ_WEB_JOBS`
/// builds that many at once, four by default.
#[test]
#[ignore]
fn every_program_runs_on_the_web() {
    let found = projects();
    for (name, _) in HOST_ONLY {
        assert!(found.iter().any(|(n, _)| n == name), "HOST_ONLY names {name}, which is gone");
    }
    let runs: Vec<(String, PathBuf)> =
        found.into_iter().filter(|(n, _)| !HOST_ONLY.iter().any(|(h, _)| h == n)).collect();
    let jobs = std::env::var("DZ_WEB_JOBS").ok().and_then(|j| j.parse().ok()).unwrap_or(4);
    let next = std::sync::atomic::AtomicUsize::new(0);
    let failures = std::sync::Mutex::new(Vec::new());
    std::thread::scope(|s| {
        for _ in 0..jobs {
            s.spawn(|| loop {
                let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                let Some((name, dir)) = runs.get(i) else { break };
                if let Err(e) = web_run(name, dir) {
                    failures.lock().unwrap().push(e);
                }
            });
        }
    });
    let failures = failures.into_inner().unwrap();
    assert!(
        failures.is_empty(),
        "{} of {} failed on the web:\n\n{}",
        failures.len(),
        runs.len(),
        failures.join("\n\n")
    );
    for (name, why) in HOST_ONLY {
        eprintln!("not run on the web: {name}, {why}");
    }
}

/// One program built for the web and run by Node: `Err` says how it differed.
fn web_run(name: &str, dir: &Path) -> Result<(), String> {
    let expected_file =
        if dir.join("expected.web.txt").exists() { "expected.web.txt" } else { "expected.txt" };
    let expected = normalise(&std::fs::read_to_string(dir.join(expected_file)).unwrap());
    let copy = copy_fixture(name, &format!("dz_web_{name}"));
    let build = Command::new(dz())
        .args(["build", "--target", "web", copy.to_str().unwrap()])
        .env_remove("DZ_REGIONS")
        .output()
        .expect("failed to run dz");
    let said = format!(
        "{}{}",
        String::from_utf8_lossy(&build.stdout),
        String::from_utf8_lossy(&build.stderr)
    );
    if !build.status.success() {
        return Err(format!("{name}: the web build failed\n{said}"));
    }
    // Generated C is warning-clean on `emcc` as on every compiler (invariant 7).
    if said.contains(": warning:") {
        return Err(format!("{name}: emcc warned\n{said}"));
    }
    let page = said
        .lines()
        .find_map(|l| l.strip_prefix("built ").filter(|p| p.ends_with(".html")))
        .ok_or_else(|| format!("{name}: the build named no page\n{said}"))?;
    // The program is the one `.js` beside its page, named as `dz` was given it, absolute
    // here; Node runs in the program's folder, where it reads and writes its files.
    let folder = std::env::current_dir().unwrap().join(Path::new(page.trim()).parent().unwrap());
    let script = std::fs::read_dir(&folder)
        .ok()
        .and_then(|d| {
            d.flatten().map(|e| e.path()).find(|p| p.extension().is_some_and(|e| e == "js"))
        })
        .ok_or_else(|| {
            format!(
                "{name}: no program beside the page
{said}"
            )
        })?;
    let mut node = Command::new("node");
    node.arg(&script).current_dir(&copy);
    // A hang is what this is for (T-0930), and the longest program takes 37 s with nothing beside
    // it, so the limit leaves room for a slow machine that runs four at once (T-1402).
    let out = output_within(&mut node, std::time::Duration::from_secs(300))
        .ok_or_else(|| format!("{name}: still running on the web after five minutes"))?;
    let stdout = normalise(&String::from_utf8_lossy(&out.stdout));
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    // Emscripten's word for a call of the run-time's that a page does not have (T-1096).
    if stderr.contains("unsupported syscall") {
        return Err(format!("{name}: a call the web does not have\n{stderr}"));
    }
    let result = match expected.strip_prefix("panic!\n") {
        Some(body) => {
            let missing: Vec<&str> = body
                .lines()
                .filter(|l| !stderr.contains(l.trim()) && !stdout.contains(l.trim()))
                .collect();
            if out.status.success() {
                Err(format!("{name}: expected a panic on the web\n{stderr}"))
            } else if !missing.is_empty() {
                Err(format!(
                    "{name}: on the web, no {missing:?}\nstdout:\n{stdout}\nstderr:\n{stderr}"
                ))
            } else {
                Ok(())
            }
        }
        None if !out.status.success() => {
            Err(format!("{name}: failed on the web\n{stdout}\n{stderr}"))
        }
        None if stdout != expected => Err(format!(
            "{name}: stdout differs on the web from {expected_file}\n{}",
            first_difference(&expected, &stdout)
        )),
        None => Ok(()),
    };
    let _ = std::fs::remove_dir_all(&copy);
    result
}

/// What `command` printed, or `None` once `limit` is over, with it stopped: one program that never
/// ends held the whole job for six hours, and nothing said which it was (T-0930).
fn output_within(
    command: &mut Command,
    limit: std::time::Duration,
) -> Option<std::process::Output> {
    use std::io::Read;
    fn drain(mut from: impl Read + Send + 'static) -> std::thread::JoinHandle<Vec<u8>> {
        std::thread::spawn(move || {
            let mut all = Vec::new();
            let _ = from.read_to_end(&mut all);
            all
        })
    }
    let piped = std::process::Stdio::piped;
    let mut child =
        command.stdout(piped()).stderr(piped()).spawn().expect("failed to run a program");
    let out = drain(child.stdout.take().unwrap());
    let err = drain(child.stderr.take().unwrap());
    let end = std::time::Instant::now() + limit;
    let status = loop {
        if let Some(status) = child.try_wait().unwrap() {
            break Some(status);
        }
        if std::time::Instant::now() > end {
            let _ = child.kill();
            let _ = child.wait();
            break None;
        }
        std::thread::sleep(std::time::Duration::from_millis(20));
    };
    let (stdout, stderr) = (out.join().unwrap(), err.join().unwrap());
    status.map(|status| std::process::Output { status, stdout, stderr })
}

/// The first line where `got` is not `want`, both shown.
fn first_difference(want: &str, got: &str) -> String {
    let (w, g): (Vec<&str>, Vec<&str>) = (want.lines().collect(), got.lines().collect());
    let at = (0..w.len().max(g.len())).find(|&i| w.get(i) != g.get(i)).unwrap_or(0);
    format!(
        "line {}:\n  want {:?}\n  got  {:?}",
        at + 1,
        w.get(at).unwrap_or(&""),
        g.get(at).unwrap_or(&"")
    )
}

/// A small project in a scratch folder: its manifest's `[build.target.web]` table, and a
/// program that prints and returns.
fn web_project(name: &str, web_table: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(name);
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n\n[build.target.web]\n{web_table}\n"),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {\n    let mut xs = List<i32>()\n    for i in 0..100 {\n        xs.push(i)\n    }\n    println!(\"{}\", xs.len())\n}\n").unwrap();
    dir
}

/// `asyncify` is true or false, and a mistake in it is said on any target (spec §3.1, T-0500).
#[test]
fn asyncify_is_true_or_false() {
    let dir = web_project("dz_asyncify_typed", "asyncify = \"no\"");
    let out = Command::new(dz()).args(["check", dir.to_str().unwrap()]).output().unwrap();
    let said = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success()
            && said.contains("DZ0004")
            && said.contains("build.target.web.asyncify"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A web build without Asyncify runs a program that never blocks the same, and is smaller: what
/// a game that hands the browser its own frame gets back for it (T-0500).
#[test]
#[ignore]
fn a_web_build_without_asyncify_is_smaller() {
    let size = |name: &str, table: &str| {
        let dir = web_project(name, table);
        let out = Command::new(dz())
            .args(["build", "--target", "web", dir.to_str().unwrap()])
            .output()
            .unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let web = dir.join("build/web");
        let run = Command::new("node").arg(web.join(format!("{name}.js"))).output().unwrap();
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "100", "{name}");
        let bytes = std::fs::metadata(web.join(format!("{name}.wasm"))).unwrap().len();
        let _ = std::fs::remove_dir_all(&dir);
        bytes
    };
    let (with, without) = (size("dz_asyncify_on", ""), size("dz_asyncify_off", "asyncify = false"));
    eprintln!("wasm with Asyncify {with} bytes, without {without}");
    assert!(without < with, "without Asyncify {without} bytes, with it {with}");
}

/// A region gives a large hole's pages back, which a page has no way to do: it does not ask, and
/// nothing is said on the console (`docs/memory.md` section 8, T-1096).
#[test]
#[ignore]
fn a_page_with_a_large_list_says_nothing_of_its_memory() {
    let dir = web_project("dz_web_large_list", "");
    let main = "on start() {\n    let mut xs = List<String>()\n    for _ in 0..200000 {\n        \
                xs.push(String(\"a string too long to be kept inside its handle\"))\n    }\n    \
                println!(\"{}\", xs.len())\n}\n";
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    let out = Command::new(dz())
        .args(["build", "--release", "--target", "web", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let run =
        Command::new("node").arg(dir.join("build/web/dz_web_large_list.js")).output().unwrap();
    assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "200000");
    assert_eq!(String::from_utf8_lossy(&run.stderr), "");
    let _ = std::fs::remove_dir_all(&dir);
}

/// With an empty Emscripten cache there are no system headers to read, and what is said is how to
/// make them, not where Windows or a recipe has its own (T-1104).
#[test]
#[ignore]
fn an_empty_emscripten_cache_is_told_how_to_be_filled() {
    let dir = web_project("dz_web_empty_cache", "");
    let cache = dir.join("cache");
    std::fs::create_dir_all(&cache).unwrap();
    let out = Command::new(dz())
        .args(["check", "--target", "web", dir.to_str().unwrap()])
        .env("EM_CACHE", &cache)
        .output()
        .unwrap();
    let _ = std::fs::remove_dir_all(&dir);
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(stderr.contains("DZ0702"), "{stderr}");
    let helps = stderr.matches("embuilder build sysroot").count();
    assert_eq!(helps, stderr.matches("error[").count(), "{stderr}");
}

/// An optimised web build is optimised as it is linked too (spec §16.5, T-1097): less than half of
/// what the same objects make without it, and the same output.
#[test]
#[ignore]
fn an_optimised_web_build_is_optimised_at_its_link() {
    let dir = web_project("dz_web_link_level", "");
    let page = |mode: &str, ldflags: Option<&str>| {
        let _ = std::fs::remove_dir_all(dir.join("build/web"));
        let mut c = Command::new(dz());
        c.args(["build", mode, "--target", "web", dir.to_str().unwrap()]).env_remove("DZ_LDFLAGS");
        if let Some(f) = ldflags {
            c.env("DZ_LDFLAGS", f);
        }
        let out = c.output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let file = |e: &str| dir.join(format!("build/web/dz_web_link_level.{e}"));
        let run = Command::new("node").arg(file("js")).output().unwrap();
        assert_eq!(normalise(&String::from_utf8_lossy(&run.stdout)), "100", "{mode}");
        ["js", "wasm"].map(|e| std::fs::metadata(file(e)).unwrap().len())
    };
    let plain = page("--release", Some("-O0"));
    for mode in ["--release", "--shipping"] {
        let [js, wasm] = page(mode, None);
        eprintln!("{mode}: js {js}, wasm {wasm}; linked at -O0: {plain:?}");
        assert!(js * 2 < plain[0] && wasm * 4 < plain[1] * 3, "{mode}: {js}, {wasm}, {plain:?}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

/// A web debug build's page keeps its functions' names, which a panic's stack shows, and no
/// DWARF: Asyncify rewrites the DWARF with every function, which was two thirds of an edit's
/// rebuild of a 3D game (T-0710).
#[test]
#[ignore]
fn a_web_debug_build_keeps_names_and_no_dwarf() {
    let dir = web_project("dz_web_debug_names", "");
    let out = Command::new(dz())
        .args(["build", "--target", "web", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let wasm = std::fs::read(dir.join("build/web/dz_web_debug_names.wasm")).unwrap();
    let has = |s: &[u8]| wasm.windows(s.len()).any(|w| w == s);
    assert!(has(b"\x04name"), "the page has no name section");
    assert!(has(b"main"), "main is not named");
    assert!(!has(b".debug_info"), "the page carries DWARF");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A web page reads the files it names at their paths, and what it writes is there on its next run
/// in the same browser (T-0505). Node has no IndexedDB, so `tests/web/indexeddb.js` stands in
/// for one, kept in a file; without it nothing is kept.
#[test]
#[ignore]
fn a_web_build_keeps_what_it_writes() {
    let dir = std::env::temp_dir().join("dz_web_saves");
    let _ = std::fs::remove_dir_all(&dir);
    copy_tree(&repo_root().join("tests/web/saves"), &dir);
    let out = Command::new(dz())
        .args(["build", "--target", "web", dir.to_str().unwrap()])
        .output()
        .unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let web = dir.join("build/web");
    let store = dir.join("indexeddb.json");
    let shim = repo_root().join("tests/web/indexeddb.js");
    let run = |kept: bool| {
        let mut node = Command::new("node");
        if kept {
            node.arg("--require").arg(&shim).env("DZ_TEST_IDB", &store);
        }
        let out = node.arg("saves.js").current_dir(&web).output().unwrap();
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        normalise(&String::from_utf8_lossy(&out.stdout))
    };
    let first = "hello from a preloaded file\nruns 1 gone false";
    assert_eq!(run(false), first);
    assert_eq!(run(false), first, "nothing is kept without IndexedDB");
    assert_eq!(run(true), first);
    assert_eq!(run(true), "hello from a preloaded file\nruns 2 gone false");
    let kept = std::fs::read_to_string(&store).unwrap();
    assert!(kept.contains("/saves/runs.txt") && !kept.contains("gone.txt"), "{kept}");
    let _ = std::fs::remove_dir_all(&dir);
}

/// A web program that starts threads is built with them, and its page, when not isolated across
/// origins, stops before `main` saying why; one that starts none is built without, and runs on
/// any host (T-0503, the user's call).
#[test]
#[ignore]
fn a_web_build_has_threads_only_when_it_starts_one() {
    let build = |name: &str| {
        let copy = copy_fixture(name, &format!("dz_web_threads_{name}"));
        let out = Command::new(dz())
            .args(["build", "--target", "web", copy.to_str().unwrap()])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&out.stderr).to_string();
        assert!(out.status.success(), "{said}");
        let js = std::fs::read_to_string(copy.join(format!("build/web/{name}.js"))).unwrap();
        (copy, said, js)
    };
    let (plain, said, js) = build("hello");
    assert!(
        !said.contains("isolated across origins") && !js.contains("SharedArrayBuffer support"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&plain);
    // A `parallel for` and nothing else ran on one thread, and the page never said why (T-1627).
    let (looped, said, js) = build("parallel_for");
    assert!(
        said.contains("isolated across origins") && js.contains("SharedArrayBuffer support"),
        "{said}"
    );
    let _ = std::fs::remove_dir_all(&looped);
    let (threaded, said, js) = build("threads");
    assert!(
        said.contains("isolated across origins") && js.contains("SharedArrayBuffer support"),
        "{said}"
    );
    // A page that is not isolated: Node standing in for it, with a `window` and no isolation.
    let page = format!(
        "globalThis.window = {{}}; globalThis.crossOriginIsolated = false; require({:?})",
        threaded.join("build/web/threads.js")
    );
    let out = Command::new("node").args(["-e", &page]).output().unwrap();
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(
        !out.status.success() && stderr.contains("Cross-Origin-Embedder-Policy: require-corp"),
        "{stderr}"
    );
    assert!(out.stdout.is_empty(), "main ran: {}", String::from_utf8_lossy(&out.stdout));
    let _ = std::fs::remove_dir_all(&threaded);
}
