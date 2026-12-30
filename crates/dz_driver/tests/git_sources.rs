//! Sources fetched with git (spec §3.2, §15.1; T-0077): a Dazzle module and a C++ recipe,
//! each from a repository named by URL and pinned by `version` or `rev`, the commit
//! recorded in `dazzle.lock`, and each commit checked out once into the project's `build/deps/`.
//!
//! The repositories are made here, in a temporary folder, and named by path, which git
//! fetches like any URL: the test needs no network. It needs `git`, and the header case
//! libclang; without either it says so and passes, as the other tests of the machine do.

use std::path::{Path, PathBuf};
use std::process::Command;

use dz_diag::{codes, Severity};

fn git(dir: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("git runs");
    assert!(out.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_owned()
}

fn have_git() -> bool {
    Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success())
}

/// A folder of its own for one test, with the per-user cache inside it so nothing outside is
/// touched.
struct Sandbox {
    dir: PathBuf,
}

impl Sandbox {
    fn new(tag: &str) -> Sandbox {
        let dir = std::env::temp_dir().join(format!("dz_git_{tag}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        Sandbox { dir }
    }

    /// A repository at `name` holding `files`, committed and tagged `tag`: its commit.
    fn repo(&self, name: &str, files: &[(&str, &str)], tag: &str) -> String {
        let repo = self.dir.join(name);
        std::fs::create_dir_all(&repo).unwrap();
        git(&repo, &["init", "-q"]);
        for (path, text) in files {
            let p = repo.join(path);
            std::fs::create_dir_all(p.parent().unwrap()).unwrap();
            std::fs::write(p, text).unwrap();
        }
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", "release"]);
        git(&repo, &["tag", "-a", tag, "-m", tag]);
        git(&repo, &["rev-parse", "HEAD"])
    }

    fn url(&self, name: &str) -> String {
        self.dir.join(name).to_string_lossy().replace('\\', "/")
    }

    fn app(&self, deps: &str, extra: &str, source: &str) -> PathBuf {
        let app = self.dir.join("app");
        std::fs::create_dir_all(app.join("src")).unwrap();
        std::fs::write(
            app.join("dazzle.toml"),
            format!(
                "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
                 std = {{ open = true }}\n{deps}\n{extra}\n[build]\noutput = \"executable\"\n"
            ),
        )
        .unwrap();
        std::fs::write(app.join("src/main.dz"), source).unwrap();
        app
    }

    fn analyse(&self, app: &Path, mode: dz_driver::Mode) -> dz_driver::Analysis {
        // The cache is the sandbox's: `DZ_CACHE_DIR` is read when the loader starts.
        std::env::set_var("DZ_CACHE_DIR", self.dir.join("cache"));
        dz_driver::analyse_with(app, &|_| None, mode)
    }
}

impl Drop for Sandbox {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn errors(a: &dz_driver::Analysis) -> Vec<&'static str> {
    a.diags.iter().filter(|d| d.severity == Severity::Error).filter_map(|d| d.code).collect()
}

const LIB_MANIFEST: &str = "[module]\nname = \"greet\"\nsources = [\"src/**/*.dz\"]\n\n\
                            [dependencies]\nstd = { open = true }\n\n[build]\noutput = \"static-lib\"\n";

// One test, since `DZ_CACHE_DIR` is the process's: tests in one binary run on threads at
// once, and two sandboxes setting it would race.
#[test]
fn git_sources() {
    if !have_git() {
        eprintln!("skipping: git is not available");
        return;
    }
    a_dazzle_module_is_fetched_by_version_and_pinned();
    a_rev_is_a_commit_and_a_branch_is_refused();
    the_editor_never_fetches();
    a_recipe_is_fetched_and_its_root_is_the_checkout();
    a_missing_version_is_one_error_at_the_url();
    a_checkout_is_read_only_and_not_the_projects_source();
    a_dz_run_from_a_git_hook_leaves_that_repository_alone();
    a_lockfile_that_pins_nothing_is_an_error_and_is_kept();
    each_manifest_of_a_folder_has_its_own_lockfile();
    a_fetched_module_names_nothing_outside_its_checkout();
    a_fetched_module_reads_nothing_outside_its_checkout();
    a_fetched_module_gives_the_compiler_no_flags();
}

/// A flag can run a program or write a file, so a package fetched with git has none (T-0957):
/// `language` says what one was needed for. A project's own recipes, and its `path`
/// dependencies', are its to write.
fn a_fetched_module_gives_the_compiler_no_flags() {
    let s = Sandbox::new("flags");
    let refused = "`greet` was fetched with git, and may not give the C compiler `";
    let native = "\n[cpp.libs.tiny]\nsources = [\"tiny.c\"]\n";
    let plugin = "flags = [\"-fplugin=x.so\"]\n";
    let cases = [
        (plugin.to_owned(), Some("-fplugin=x.so")),
        ("flags = [\"-x\", \"objective-c\"]\n".to_owned(), None),
        ("flags = [\"-x\", \"objective-c\", \"-o\", \"x\"]\n".to_owned(), Some("-x")),
        ("language = \"objective-c\"\n".to_owned(), None),
        ("flags = []\n".to_owned(), None),
        // A section for another system is checked on this one.
        (format!("[cpp.libs.tiny.target.web]\n{plugin}"), Some("-fplugin=x.so")),
        (format!("[cpp.libs.tiny.target.linux]\n{plugin}"), Some("-fplugin=x.so")),
    ];
    for (i, (lines, flag)) in cases.iter().enumerate() {
        let tag = format!("v{}.0.0", i + 1);
        let manifest = format!("{LIB_MANIFEST}{native}{lines}");
        let files = [
            ("dazzle.toml", manifest.as_str()),
            ("src/lib.dz", "pub fn hello() {}\n"),
            ("tiny.c", "int tiny;\n"),
        ];
        s.repo("greet", &files, &tag);
        let dep =
            format!("greet = {{ git = \"{}\", version = \"{}.0.0\" }}", s.url("greet"), i + 1);
        let app = s.app(&dep, "", "on start() {\n    greet::hello()\n}\n");
        let a = s.analyse(&app, dz_driver::Mode::Build);
        let rendered = dz_diag::render_to_string(&a.map, &a.diags);
        match flag {
            Some(flag) => {
                assert_eq!(errors(&a), ["DZ0004"], "{lines}: {rendered}");
                assert!(rendered.contains(&format!("{refused}{flag}`")), "{lines}: {rendered}");
            }
            None => assert!(!a.diags.has_errors(), "{lines}: {rendered}"),
        }
    }
    // The same text in the project's manifest, and in one it names by `path`.
    std::fs::create_dir_all(s.dir.join("app/near/src")).unwrap();
    let near = s.dir.join("app/near");
    std::fs::write(near.join("dazzle.toml"), format!("{LIB_MANIFEST}{native}{plugin}")).unwrap();
    std::fs::write(near.join("src/lib.dz"), "pub fn hello() {}\n").unwrap();
    for dir in [&near, &s.dir.join("app")] {
        std::fs::write(dir.join("tiny.c"), "int tiny;\n").unwrap();
    }
    let mine = format!("[cpp.libs.mine]\nsources = [\"tiny.c\"]\n{plugin}");
    let app = s.app("greet = { path = \"near\" }", &mine, "on start() {\n    greet::hello()\n}\n");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");
}

/// Its commit is all it is: what a path climbs out to is this machine's, not the package's
/// (T-0869). Its own folders, and a `..` that stays among them, are its to name.
fn a_fetched_module_names_nothing_outside_its_checkout() {
    let s = Sandbox::new("outside");
    let manifest = |name: &str, sources: &str, deps: &str| {
        format!("[module]\nname = \"{name}\"\nsources = [{sources}]\n\n[dependencies]\n{deps}\n")
    };
    let greet = "pub fn hello() {}\n";
    let sub = "pub fn low() {}\n";
    let text = |outside: bool| {
        let (sources, deps) = if outside {
            ("\"src/*.dz\", \"../../../src/*.dz\"", "sub = { path = \"../sub\" }")
        } else {
            ("\"src/../src/*.dz\"", "sub = { path = \"sub\" }")
        };
        manifest("greet", sources, deps)
    };
    let sub_manifest = manifest("sub", "\"../low/*.dz\"", "");
    for (tag, outside) in [("v1.0.0", false), ("v2.0.0", true)] {
        let files: &[(&str, &str)] = &[
            ("dazzle.toml", &text(outside)),
            ("src/lib.dz", greet),
            ("sub/dazzle.toml", &sub_manifest),
            ("low/low.dz", sub),
        ];
        s.repo("greet", files, tag);
        let dep =
            format!("greet = {{ git = \"{}\", version = \"{}\" }}", s.url("greet"), &tag[1..]);
        let app = s.app(&dep, "", "on start() {\n    greet::hello()\n}\n");
        let a = s.analyse(&app, dz_driver::Mode::Build);
        let rendered = dz_diag::render_to_string(&a.map, &a.diags);
        let said = rendered.matches("leads out of the checkout").count();
        assert_eq!(said, if outside { 2 } else { 0 }, "{rendered}");
        assert_eq!(errors(&a).is_empty(), !outside, "{rendered}");
    }
}

/// Nor does it read anything there, by whichever way it names it (T-0958): `#load`, a recipe
/// whose own `git` it is under, a header `import` climbs out to, a symbolic link the repository
/// holds. A project's own modules, its `path` dependencies and its own recipe over a fetched
/// library may.
fn a_fetched_module_reads_nothing_outside_its_checkout() {
    let s = Sandbox::new("reads");
    s.repo(
        "tiny",
        &[("include/tiny.h", "#pragma once\nstatic inline int one(void) { return 1; }\n")],
        "v1.0.0",
    );
    let app_source = "on start() {\n    println!(\"{}\", greet::hello())\n}\n";
    let mine = "// the project's own\nstatic inline int mine(void) { return 2; }\n";
    let load =
        |from: &str| format!("pub fn hello() -> const &str {{\n    return #load(\"{from}\")\n}}\n");
    let recipe = |lines: &str| format!("\n[cpp.libs.tiny]\n{lines}\nkeeps = []\n");
    let git = |root: &str| {
        format!("git = \"{}\"\nversion = \"1.0.0\"\nroot = \"{root}\"\n", s.url("tiny"))
    };
    // What the module says, and what it is told it leads out by.
    let own_header = "include_dirs = [\"native\"]\nimport = [\"own.h\"]";
    let cases: Vec<(String, String, Option<&str>)> = vec![
        (load("text.txt"), String::new(), None),
        (load("../src/text.txt"), String::new(), None),
        (
            load("../../../../src/main.dz"),
            String::new(),
            Some("outside the repository this module"),
        ),
        (
            load("text.txt"),
            recipe(&(git("include") + "include_dirs = [\".\"]\nimport = [\"tiny.h\"]")),
            None,
        ),
        (
            load("text.txt"),
            recipe(&(git("../../../src") + "include_dirs = [\".\"]\nimport = [\"mine.h\"]")),
            Some("`../../../src` leads out of the checkout"),
        ),
        (
            load("text.txt"),
            recipe(
                &(git(".") + "include_dirs = [\"include\"]\nimport = [\"../../../../src/mine.h\"]"),
            ),
            Some("`../../../../src/mine.h` leads out of the checkout"),
        ),
        (load("text.txt"), recipe(own_header), None),
        (
            load("text.txt"),
            recipe("include_dirs = [\"native\"]\nimport = [\"../native/own.h\"]"),
            None,
        ),
        (
            load("text.txt"),
            recipe("include_dirs = [\"native\"]\nimport = [\"../../../../src/mine.h\"]"),
            Some("`../../../../src/mine.h` leads out of the checkout"),
        ),
    ];
    let mut version = 0;
    let mut check = |files: &[(&str, &str)], link: Option<(&str, &str)>, wrong: Option<&str>| {
        version += 1;
        let tag = format!("v{version}.0.0");
        let repo = s.dir.join("greet");
        if let Some((at, to)) = link {
            // As a tree object says it, which no system refuses to write.
            std::fs::write(repo.join("link"), to).unwrap();
            let id = self::git(&repo, &["hash-object", "-w", "link"]);
            std::fs::remove_file(repo.join("link")).unwrap();
            let entry = format!("120000,{id},{at}");
            self::git(&repo, &["update-index", "--add", "--cacheinfo", &entry]);
            self::git(&repo, &["commit", "-q", "-m", "a link"]);
            self::git(&repo, &["tag", "-a", &tag, "-m", &tag]);
        } else {
            s.repo("greet", files, &tag);
        }
        let dep =
            format!("greet = {{ git = \"{}\", version = \"{}\" }}", s.url("greet"), &tag[1..]);
        let app = s.app(&dep, "", app_source);
        std::fs::write(app.join("src/mine.h"), mine).unwrap();
        let a = s.analyse(&app, dz_driver::Mode::Build);
        if a.diags.iter().any(|d| d.code == Some(codes::CPP_UNAVAILABLE)) {
            return;
        }
        let rendered = dz_diag::render_to_string(&a.map, &a.diags);
        match wrong {
            None => assert!(!a.diags.has_errors(), "{rendered}"),
            Some(said) => assert!(rendered.contains(said), "{said}: {rendered}"),
        }
    };
    let own = "#pragma once\nstatic inline int own(void) { return 3; }\n";
    for (source, recipe, wrong) in &cases {
        // The binding is `pub` so that its header is read whether or not it is used.
        let dep = if recipe.is_empty() { "" } else { "tiny = { cpp = \"tiny\", pub = true }\n" };
        let manifest = LIB_MANIFEST.replace("\n\n[build]", &format!("\n{dep}\n[build]")) + recipe;
        let files = [
            ("dazzle.toml", manifest.as_str()),
            ("src/lib.dz", source),
            ("src/text.txt", "hi"),
            ("native/own.h", own),
        ];
        check(&files, None, *wrong);
    }
    // Where git makes links; where it does not, the link is a file of the repository's.
    let links = s.dir.join("links");
    std::fs::create_dir_all(&links).unwrap();
    self::git(&links, &["init", "-q"]);
    let made = Command::new("git").arg("-C").arg(&links).args(["config", "core.symlinks"]).output();
    if made.is_ok_and(|o| String::from_utf8_lossy(&o.stdout).trim() == "false") {
        eprintln!("skipping links: git makes none here");
        return;
    }
    let manifest = LIB_MANIFEST.to_owned();
    let text = load("linked.txt");
    let files = [
        ("dazzle.toml", manifest.as_str()),
        ("src/lib.dz", text.as_str()),
        ("src/text.txt", "hi"),
        ("src/linked.txt", "not yet a link"),
    ];
    check(&files, None, None);
    check(&[], Some(("src/linked.txt", "text.txt")), None);
    check(
        &[],
        Some(("src/linked.txt", "../../../../src/main.dz")),
        Some("outside the repository this module"),
    );
    check(&[], Some(("src/linked.txt", "text.txt")), None);
    check(&[], Some(("src/more.dz", "../../../../src/main.dz")), Some("leads out of the checkout"));
}

/// Two programs of one folder shared `dazzle.lock`, and checking one dropped what the other had
/// pinned (T-1001). A manifest with no lockfile of its own starts from what `dazzle.lock` pins.
fn each_manifest_of_a_folder_has_its_own_lockfile() {
    let s = Sandbox::new("locks");
    let greet = "pub fn hello() {}\n";
    let first = s.repo("greet", &[("dazzle.toml", LIB_MANIFEST), ("src/lib.dz", greet)], "v1.0.0");
    let url = s.url("greet");
    let source = "on start() {\n    greet::hello()\n}\n";
    let app = s.app(&format!("greet = {{ git = \"{url}\", version = \"1.0.0\" }}"), "", source);
    std::fs::rename(app.join("dazzle.toml"), app.join("one.toml")).unwrap();
    let two = "[module]\nname = \"two\"\nsources = [\"two/**/*.dz\"]\n";
    std::fs::write(app.join("two.toml"), two).unwrap();
    std::fs::create_dir_all(app.join("two")).unwrap();
    std::fs::write(app.join("two/main.dz"), "on start() {}\n").unwrap();
    let written = |a: &dz_driver::Analysis| {
        assert!(errors(a).is_empty(), "{}", dz_diag::render_to_string(&a.map, &a.diags));
        a.ws.as_ref().unwrap().lockfile_written.clone()
    };

    let one_lock = app.join("one.lock");
    assert_eq!(
        written(&s.analyse(&app.join("one.toml"), dz_driver::Mode::Build)),
        Some(one_lock.clone())
    );
    let pinned = std::fs::read_to_string(&one_lock).unwrap();
    assert!(pinned.contains(&first), "{pinned}");
    assert_eq!(written(&s.analyse(&app.join("two.toml"), dz_driver::Mode::Build)), None);
    assert_eq!(std::fs::read_to_string(&one_lock).unwrap(), pinned);
    assert!(!app.join("two.lock").exists() && !app.join("dazzle.lock").exists());

    // The pin of a folder that had the one file is kept, though its tag has moved since.
    std::fs::rename(&one_lock, app.join("dazzle.lock")).unwrap();
    let repo = s.dir.join("greet");
    std::fs::write(repo.join("src/lib.dz"), "pub fn hello() {}\npub fn bye() {}\n").unwrap();
    git(&repo, &["commit", "-qam", "again"]);
    git(&repo, &["tag", "-f", "-a", "v1.0.0", "-m", "again"]);
    assert_eq!(written(&s.analyse(&app.join("two.toml"), dz_driver::Mode::Build)), None);
    let a = s.analyse(&app.join("one.toml"), dz_driver::Mode::Build);
    assert_eq!(written(&a), Some(one_lock.clone()));
    assert_eq!(std::fs::read_to_string(&one_lock).unwrap(), pinned);
    assert_eq!(std::fs::read_to_string(app.join("dazzle.lock")).unwrap(), pinned);
}

/// Such an entry was resolved again, and the file written over, with nothing said (T-0854).
fn a_lockfile_that_pins_nothing_is_an_error_and_is_kept() {
    let s = Sandbox::new("lock");
    let greet = "pub fn hello() {}\n";
    let commit = s.repo("greet", &[("dazzle.toml", LIB_MANIFEST), ("src/lib.dz", greet)], "v1.0.0");
    let url = s.url("greet");
    let source = "on start() {\n    greet::hello()\n}\n";
    let app = s.app(&format!("greet = {{ git = \"{url}\", version = \"1.0.0\" }}"), "", source);
    let lock = app.join("dazzle.lock");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    assert!(errors(&a).is_empty());
    assert_eq!(a.ws.as_ref().unwrap().lockfile_written.as_deref(), Some(&*lock));
    assert!(a.map.iter().any(|f| f.path().ends_with("dazzle.lock")), "a build does not know it");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    assert!(errors(&a).is_empty() && a.ws.as_ref().unwrap().lockfile_written.is_none());

    let good = std::fs::read_to_string(&lock).unwrap();
    let short = good.replace(&commit, &commit[..12]);
    let conflict = format!("<<<<<<< ours\n{good}=======\n");
    let no_url = good.replace("url = ", "address = ");
    for bad in [short, conflict, no_url, "git = 1\n".to_owned()] {
        std::fs::write(&lock, &bad).unwrap();
        let a = s.analyse(&app, dz_driver::Mode::Build);
        let rendered = dz_diag::render_to_string(&a.map, &a.diags);
        assert!(!errors(&a).is_empty(), "{bad}");
        assert!(rendered.contains("dazzle.lock"), "{rendered}");
        assert_eq!(std::fs::read_to_string(&lock).unwrap(), bad);
    }

    // A `rev` says which commit itself, so an entry of another is wrong whatever it is.
    s.app(&format!("greet = {{ git = \"{url}\", rev = \"{commit}\" }}"), "", source);
    let other = "0123456789abcdef0123456789abcdef01234567";
    std::fs::write(
        &lock,
        format!("git = [{{ url = \"{url}\", rev = \"{commit}\", commit = \"{other}\" }}]\n"),
    )
    .unwrap();
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert_eq!(errors(&a), vec![codes::MANIFEST_BAD_VALUE], "{rendered}");
    assert!(rendered.contains("not the commit its `rev` names"), "{rendered}");
}

/// Git tells a hook which repository it is run for through the environment, and the fetch
/// took that one for its own: the dependency was checked out over it (T-0821).
fn a_dz_run_from_a_git_hook_leaves_that_repository_alone() {
    let s = Sandbox::new("hook");
    let greet = "pub fn hello() {}\n";
    s.repo("greet", &[("dazzle.toml", LIB_MANIFEST), ("src/lib.dz", greet)], "v1.0.0");
    let head = s.repo("theirs", &[("notes.txt", "notes")], "v1.0.0");
    let theirs = s.dir.join("theirs");
    let deps = format!("greet = {{ git = \"{}\", version = \"1.0.0\" }}", s.url("greet"));
    let app = s.app(&deps, "", "on start() {\n    greet::hello()\n}\n");
    // This test is the only one of its program, so nobody else reads these.
    let vars = [
        ("GIT_DIR", theirs.join(".git")),
        ("GIT_WORK_TREE", theirs.clone()),
        ("GIT_INDEX_FILE", theirs.join(".git/index")),
    ];
    vars.iter().for_each(|(k, v)| std::env::set_var(k, v));
    let a = s.analyse(&app, dz_driver::Mode::Build);
    vars.iter().for_each(|(k, _)| std::env::remove_var(k));
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(errors(&a).is_empty(), "{rendered}");
    assert_eq!(git(&theirs, &["rev-parse", "HEAD"]), head);
    assert_eq!(git(&theirs, &["status", "--porcelain"]), "");
    assert_eq!(std::fs::read_to_string(theirs.join("notes.txt")).unwrap(), "notes");
}

/// A checkout is in the project, so its files are locked, and a pattern of the project's that
/// goes everywhere does not take them for its own (T-0782).
fn a_checkout_is_read_only_and_not_the_projects_source() {
    let s = Sandbox::new("wide");
    let commit = s.repo(
        "greet",
        &[
            ("dazzle.toml", LIB_MANIFEST),
            ("src/lib.dz", "pub fn hello() -> i32 {\n    return 5\n}\n"),
        ],
        "v1.0.0",
    );
    let deps = format!("greet = {{ git = \"{}\", version = \"1.0.0\" }}", s.url("greet"));
    let app = s.app(&deps, "", "on start() {\n    println!(\"{}\", greet::hello())\n}\n");
    let manifest = app.join("dazzle.toml");
    let wide = std::fs::read_to_string(&manifest).unwrap().replace("src/**/*.dz", "**/*.dz");
    std::fs::write(&manifest, wide).unwrap();
    // Twice: the first load reads the project's sources before it fetches.
    for _ in 0..2 {
        let a = s.analyse(&app, dz_driver::Mode::Build);
        let rendered = dz_diag::render_to_string(&a.map, &a.diags);
        assert!(!a.diags.has_errors(), "{rendered}");
        let ws = a.ws.as_ref().unwrap();
        assert_eq!(ws.module(ws.root).sources.len(), 1);
    }
    let checkout = dz_project::fetch::checkout_dir(&app, &s.url("greet"), &commit);
    assert!(dz_project::fetch::is_pinned_checkout(&checkout.join("src")));
    let source = checkout.join("src/lib.dz");
    assert!(std::fs::metadata(source).unwrap().permissions().readonly());
}

fn a_dazzle_module_is_fetched_by_version_and_pinned() {
    let s = Sandbox::new("module");
    let commit = s.repo(
        "greet",
        &[
            ("dazzle.toml", LIB_MANIFEST),
            ("src/lib.dz", "pub fn hello() -> i32 {\n    return 42\n}\n"),
        ],
        "v1.2.0",
    );
    let deps = format!("greet = {{ git = \"{}\", version = \"1.2.0\" }}", s.url("greet"));
    let app = s.app(&deps, "", "on start() {\n    println!(\"{}\", greet::hello())\n}\n");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");
    assert!(a.hir.is_some(), "{rendered}");

    // The lockfile pins the commit the tag named, resolved through the annotated tag.
    let lock = std::fs::read_to_string(app.join("dazzle.lock")).expect("a lockfile");
    assert!(lock.contains(&commit), "{lock}");
    assert!(lock.contains("version = \"1.2.0\""), "{lock}");

    // A new commit tagged again upstream changes nothing: the lockfile holds the old one.
    let repo = s.dir.join("greet");
    std::fs::write(repo.join("src/lib.dz"), "pub fn hello() -> i32 {\n    return 7\n}\n").unwrap();
    git(&repo, &["commit", "-q", "-am", "moved"]);
    git(&repo, &["tag", "-f", "-a", "v1.2.0", "-m", "moved"]);
    let again = s.analyse(&app, dz_driver::Mode::Build);
    assert!(!again.diags.has_errors());
    assert_eq!(std::fs::read_to_string(app.join("dazzle.lock")).unwrap(), lock);
}

fn a_rev_is_a_commit_and_a_branch_is_refused() {
    let s = Sandbox::new("rev");
    let commit = s.repo(
        "greet",
        &[
            ("dazzle.toml", LIB_MANIFEST),
            ("src/lib.dz", "pub fn hello() -> i32 {\n    return 1\n}\n"),
        ],
        "v0.1.0",
    );
    let source = "on start() {\n    println!(\"{}\", greet::hello())\n}\n";
    let deps = format!("greet = {{ git = \"{}\", rev = \"{commit}\" }}", s.url("greet"));
    let app = s.app(&deps, "", source);
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");

    let deps = format!("greet = {{ git = \"{}\", rev = \"master\" }}", s.url("greet"));
    let app = s.app(&deps, "", source);
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert_eq!(errors(&a), vec![codes::MANIFEST_BAD_VALUE], "{rendered}");
    assert!(rendered.contains("is not a commit"), "{rendered}");

    let deps = format!("greet = {{ git = \"{}\" }}", s.url("greet"));
    let app = s.app(&deps, "", source);
    let a = s.analyse(&app, dz_driver::Mode::Build);
    assert_eq!(errors(&a), vec![codes::MANIFEST_MISSING_FIELD]);
}

fn the_editor_never_fetches() {
    let s = Sandbox::new("editor");
    s.repo(
        "greet",
        &[
            ("dazzle.toml", LIB_MANIFEST),
            ("src/lib.dz", "pub fn hello() -> i32 {\n    return 3\n}\n"),
        ],
        "v2.0.0",
    );
    let deps = format!("greet = {{ git = \"{}\", version = \"2.0.0\" }}", s.url("greet"));
    let app = s.app(&deps, "", "on start() {\n    println!(\"{}\", greet::hello())\n}\n");
    let a = s.analyse(&app, dz_driver::Mode::Editor);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(errors(&a).contains(&codes::GIT_NOT_FETCHED), "{rendered}");
    assert!(!app.join("dazzle.lock").exists(), "the editor wrote the lockfile");
    assert!(!app.join("build").exists(), "the editor fetched");

    // Once a build has fetched it, the editor reads the checkout.
    let built = s.analyse(&app, dz_driver::Mode::Build);
    assert!(!built.diags.has_errors(), "{}", dz_diag::render_to_string(&built.map, &built.diags));
    let a = s.analyse(&app, dz_driver::Mode::Editor);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");
}

fn a_recipe_is_fetched_and_its_root_is_the_checkout() {
    let s = Sandbox::new("recipe");
    s.repo(
        "tiny",
        &[(
            "include/tiny.h",
            "#pragma once\nstatic inline int tiny_add(int a, int b) { return a + b; }\n",
        )],
        "v0.3.0",
    );
    let deps = "tiny = { cpp = \"tiny\" }";
    let recipe = format!(
        "[cpp.libs.tiny]\ngit = \"{}\"\nversion = \"0.3.0\"\nroot = \"include\"\n\
         include_dirs = [\".\"]\nimport = [\"tiny.h\"]\nkeeps = []\n",
        s.url("tiny")
    );
    let app = s.app(deps, &recipe, "on start() {\n    println!(\"{}\", tiny::tiny_add(1, 2))\n}\n");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    if a.diags.iter().any(|d| d.code == Some(codes::CPP_UNAVAILABLE)) {
        eprintln!("skipping the recipe: libclang is not available");
        return;
    }
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");
    let ws = a.ws.as_ref().unwrap();
    let lib = ws.modules().flat_map(|m| &m.cpp.libs).find(|l| l.name == "tiny").unwrap();
    let deps = std::fs::canonicalize(app.join("build/deps")).unwrap();
    let include =
        lib.include_dirs.iter().map(|d| std::fs::canonicalize(d).unwrap()).next().unwrap();
    assert!(include.starts_with(&deps), "{include:?} is not in the project");
}

fn a_missing_version_is_one_error_at_the_url() {
    let s = Sandbox::new("missing");
    s.repo(
        "greet",
        &[("dazzle.toml", LIB_MANIFEST), ("src/lib.dz", "pub fn hello() {}\n")],
        "v1.0.0",
    );
    let deps = format!("greet = {{ git = \"{}\", version = \"9.9.9\" }}", s.url("greet"));
    let app = s.app(&deps, "", "on start() {\n    greet::hello()\n}\n");
    let a = s.analyse(&app, dz_driver::Mode::Build);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert_eq!(errors(&a), vec![codes::GIT_FETCH_FAILED], "{rendered}");
    assert!(rendered.contains("no tag v9.9.9 or 9.9.9"), "{rendered}");
    assert!(!app.join("dazzle.lock").exists());
}
