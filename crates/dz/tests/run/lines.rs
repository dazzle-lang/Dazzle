//! Where a panic, a debugger and a `#line` point: the program's own source.

use super::*;

/// A `std` method given a position that does not exist panics naming the line that called
/// it, as `b[i]` does (spec §14.4, T-0648): each call is on line 4 of its program.
#[test]
fn a_bad_position_panics_at_the_callers_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let list = "let mut xs = List<i32>()\n    xs.push(1)";
    let cases = [
        (
            "remove_at",
            list,
            "let v = xs.remove_at(5)\n    println!(\"{}\", v)",
            "List::remove_at 5",
        ),
        (
            "swap_remove_at",
            list,
            "let v = xs.swap_remove_at(5)\n    println!(\"{}\", v)",
            "List::swap_remove_at 5",
        ),
        ("insert_at", list, "xs.insert_at(5, 2)", "List::insert_at 5"),
        ("remove_range", list, "xs.remove_range(0, 5)", "List::remove_range of 0..5"),
        ("swap", list, "xs.swap(0, 5)", "List::swap of 0 and 5"),
        ("insert_slice_at", list, "xs.insert_slice_at(5, &[2, 3])", "List::insert_slice_at 5"),
        (
            "map_key_at",
            "let mut m = HashMap<i32, i32>()\n    m.insert(1, 2)",
            "println!(\"{}\", m.key_at(999) == none)",
            "slot 999 is out of bounds",
        ),
        (
            "slot_key_at",
            "let mut m = SlotMap<i32>()\n    m.insert(1)",
            "let k = m.key_at(5)\n    println!(\"{}\", k.index())",
            "SlotMap::key_at 5",
        ),
        (
            "mat4_row",
            "let m = Mat4::identity()\n    let r = 7",
            "println!(\"{}\", m.row(r).x)",
            "row 7 of a Mat4",
        ),
    ];
    for (name, setup, call, message) in cases {
        let dir = scratch(
            &format!("dz_bad_position_{name}"),
            "[module]\nname = \"position\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
            &format!("on start() {{\n    {setup}\n    {call}\n}}\n"),
        );
        let out = Command::new(dz())
            .args(["run", dir.to_str().unwrap(), "--debug"])
            .output()
            .expect("failed to run dz");
        let stderr = normalise(&String::from_utf8_lossy(&out.stderr));
        assert!(!out.status.success(), "{name}: expected a panic\n{stderr}");
        assert!(stderr.contains(message), "{name}: {stderr}");
        assert!(stderr.contains("at src/main.dz:4:"), "{name}: {stderr}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

/// Debug information names real files (spec §16.3): the standard library, which is compiled
/// into `dz`, is written into the shared cache, and every `#line` naming it points there —
/// indented ones inside generated lambdas included — so a debugger can open what it steps
/// into. A panic's location still reads `<std>/collections/list.dz`.
#[test]
fn line_directives_name_files_a_debugger_can_open() {
    let dir = scratch(
        "dz_debug_lines",
        "[module]\nname = \"lines\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "on start() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    println!(\"{}\", xs.len())\n}\n",
    );
    // The copies are in the cache every project shares (T-0182), which this test puts in
    // its own folder.
    let cache = dir.join("cache");
    let out = Command::new(dz())
        .args(["c", dir.to_str().unwrap()])
        .env("DZ_CACHE_DIR", &cache)
        .output()
        .expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let mut named = Vec::new();
    for entry in std::fs::read_dir(dir.join("build/c")).unwrap().flatten() {
        let Ok(text) = std::fs::read_to_string(entry.path()) else { continue };
        for line in text.lines().filter(|l| l.trim_start().starts_with("#line ")) {
            assert!(!line.contains("<std>"), "{}: {line}", entry.path().display());
            if line.ends_with("/std/collections/list.dz\"") {
                named.push(line.rsplit('"').nth(1).unwrap().to_owned());
            }
        }
    }
    assert!(!named.is_empty(), "the standard library's own code carries `#line`s naming the copy");
    let copy = PathBuf::from(&named[0]);
    assert!(copy.starts_with(&cache), "{} is not in the cache", copy.display());
    assert!(named.iter().all(|n| *n == named[0]), "one copy: {named:?}");
    assert_eq!(
        std::fs::read_to_string(&copy).expect("the standard library is written out"),
        dz_project::std_source(Path::new("<std>/collections/list.dz")).unwrap()
    );
    let _ = std::fs::remove_dir_all(&dir);
}

/// A `#line` names its source by its full path, however the project was named: by a
/// relative path or by its full one. So a debugger started from another directory finds it,
/// and the directives do not change with how the project was spelled (T-0012 found it).
/// A panic's location still says the path as it was given, which is the program's output.
#[test]
fn line_directives_name_sources_by_their_full_path() {
    let dir = scratch(
        "dz_named_paths",
        "[module]\nname = \"named\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
        "on start() {\n    let mut xs = List<i32>()\n    xs.push(1)\n    println!(\"{}\", xs.len())\n}\n",
    );
    // As the current directory reports it: macOS reaches its temporary directory through a
    // link. (Not on Windows, where this adds a `\\?\` prefix no current directory has.)
    let dir = if cfg!(windows) { dir } else { std::fs::canonicalize(&dir).unwrap() };
    let cache = dir.join("cache");
    let generate = |cwd: &Path, path: &str| {
        let out = Command::new(dz())
            .current_dir(cwd)
            .args(["c", path])
            .env("DZ_CACHE_DIR", &cache)
            .output()
            .expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let text = std::fs::read_to_string(dir.join("build/c/named.c")).unwrap();
        text.lines().filter(|l| l.starts_with("#line ")).collect::<Vec<_>>().join("\n")
    };
    let relative = generate(dir.parent().unwrap(), "dz_named_paths");
    let absolute = generate(Path::new("/"), dir.to_str().unwrap());
    let full = dir.display().to_string().replace('\\', "/");
    assert!(relative.contains(&format!("\"{full}")), "{relative}");
    assert_eq!(relative, absolute);
    let _ = std::fs::remove_dir_all(&dir);
}

/// A debug build's panic prints the stack (spec §9.8, T-0577): each Dazzle function running,
/// innermost first, at the line it had reached, `std`'s too. An optimised build prints none.
/// A loop's statement writes its line each time round, so `main`'s line is the call's.
#[test]
fn a_debug_panic_prints_each_function_and_its_line() {
    if c_compiler().is_none() {
        eprintln!("skipping: no C compiler available");
        return;
    }
    let manifest = "[module]\nname = \"traced\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n";
    let source = "fn deepest(xs: &List<i32>, i: usize) -> i32 {
    let n = xs.len()
    return xs[i + n]
}

fn middle(xs: &List<i32>) -> i32 {
    let a = 1
    let b = deepest(xs, 2)
    return a + b
}

on start() {
    let mut xs = List<i32>()
    xs.push(1)
    for i in 0..2 {
        if i == 1 {
            println!(\"{}\", middle(&xs))
        }
        xs.push(2)
    }
}
";
    let dir = scratch("dz_traced", manifest, source);
    let run = |release: bool| {
        let mut args = vec!["run"];
        if release {
            args.push("--release");
        }
        args.push(dir.to_str().unwrap());
        let out = Command::new(dz()).args(&args).output().unwrap();
        assert!(!out.status.success(), "it panics");
        String::from_utf8_lossy(&out.stderr).replace('\r', "")
    };
    let debug = run(false);
    let stack =
        &debug[debug.find("stack, innermost first:\n").unwrap_or_else(|| panic!("{debug}"))..];
    let ours: Vec<&str> = stack.lines().filter(|l| l.contains("traced::")).collect();
    assert_eq!(
        ours,
        [
            "  traced::deepest at src/main.dz:3",
            "  traced::middle at src/main.dz:8",
            "  traced::on start at src/main.dz:17",
        ],
        "{debug}"
    );
    assert!(stack.contains("  std::List::index at <std>/collections/list.dz:"), "{debug}");
    let release = run(true);
    assert!(release.contains("panic: index 4 is out of bounds"), "{release}");
    assert!(!release.contains("stack"), "{release}");
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn generated_c_carries_line_directives_back_to_dazzle() {
    // spec §16.3 — this is what makes breakpoints, stack traces and any C error that
    // slips through point at `.dz` source.
    let dir = copy_fixture("hello", "dz_line_directives");
    let out =
        Command::new(dz()).args(["c", dir.to_str().unwrap()]).output().expect("failed to run dz");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));

    let c = std::fs::read_to_string(dir.join("build/c/hello.c")).expect("generated hello.c");
    assert!(c.contains("#line "), "no #line directives:\n{c}");
    assert!(c.contains("main.dz"), "#line does not name the .dz file:\n{c}");
    // A function's signature has a `#line` of its own, naming its declaration: without one
    // it took the previous function's last, `std`'s as often as not, and a C compiler's
    // word on the function as a whole pointed there (T-0458).
    let lines: Vec<&str> = c.lines().collect();
    let main =
        lines.iter().position(|l| l.contains("hello__on_0estart(void) {")).expect("main in C");
    assert!(
        lines[main - 1].starts_with("#line ") && lines[main - 1].contains("main.dz"),
        "main's signature has no #line of its own:\n{}",
        lines[main.saturating_sub(3)..=main].join("\n")
    );
    // So does every function written for a declaration outside its body, once any `#line`
    // has been written in its file: a helper lifted out of a body, an out form's wrapper,
    // a static's getters, and the glue's own functions, which go back to the glue's lines
    // (T-0410). `std.c` has all but the last; `std`'s getters are copied into the glue.
    for file in ["hello.c", "std.c", "std.inst.c", "dz_glue.c"] {
        let c = std::fs::read_to_string(dir.join("build/c").join(file)).expect(file);
        let lines: Vec<&str> = c.lines().collect();
        let mut seen = false;
        for (i, l) in lines.iter().enumerate() {
            if l.starts_with("#line ") {
                // A `#line` back to the generated file itself places what follows rightly.
                seen = !l.ends_with(&format!(" \"{file}\""));
                continue;
            }
            let head = !l.starts_with([' ', '\t', '#', '/', '}'])
                && l.ends_with('{')
                && l.contains('(')
                && !l.contains('=');
            assert!(
                !(seen && head) || lines[i - 1].starts_with("#line "),
                "{file}:{}: a function with no #line of its own:\n{}",
                i + 1,
                lines[i.saturating_sub(3)..=i].join("\n")
            );
        }
    }
    // The glue's own `#line` names the line after it in the glue itself.
    let glue = std::fs::read_to_string(dir.join("build/c/dz_glue.c")).unwrap();
    for (i, l) in glue.lines().enumerate() {
        if let Some(n) = l.strip_prefix("#line ").and_then(|r| r.strip_suffix(" \"dz_glue.c\"")) {
            assert_eq!(n.parse::<usize>().unwrap(), i + 2, "dz_glue.c:{}: {l}", i + 1);
        }
    }
}

#[test]
fn no_line_directives_leaves_out_the_directives_and_nothing_else() {
    // spec §16.3 — for reading or debugging the generated C itself. Every file, the
    // standard library's included, is the default output with its `#line`s taken out.
    // Generated twice in one folder: a source location's constant is named by its path.
    let dir = copy_fixture("collections", "dz_line_directives_or_not");
    let generate = |extra: Option<&str>| {
        let mut args = vec!["c", dir.to_str().unwrap()];
        args.extend(extra);
        let out = Command::new(dz()).args(&args).output().expect("failed to run dz");
        assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
        let mut files = std::collections::BTreeMap::new();
        for entry in std::fs::read_dir(dir.join("build/c")).unwrap() {
            let path = entry.unwrap().path();
            if path.extension().is_some_and(|e| e == "c" || e == "h") {
                files.insert(path.clone(), std::fs::read_to_string(&path).unwrap());
            }
        }
        files
    };
    let with = generate(None);
    let without = generate(Some("--no-line-directives"));
    assert_eq!(with.keys().collect::<Vec<_>>(), without.keys().collect::<Vec<_>>());
    for (path, plain) in &without {
        assert!(!plain.contains("#line "), "{} has a #line:\n{plain}", path.display());
        let directed = with[path]
            .lines()
            .filter(|l| !l.trim_start().starts_with("#line "))
            .map(|l| format!("{l}\n"))
            .collect::<String>();
        assert_eq!(*plain, directed, "{} differs by more than its #lines", path.display());
    }
    assert!(without.len() > 2, "nothing generated to compare");
    let _ = std::fs::remove_dir_all(&dir);
}
