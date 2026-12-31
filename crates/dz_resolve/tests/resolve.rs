//! End-to-end tests over real workspaces in `tests/workspace/` (spec §3, §4).
//!
//! These run the whole M2 pipeline — manifest, glob, lex, parse, resolve — so they cover
//! the milestone criterion directly: a two-module workspace that resolves names, and the
//! same shapes of code rejected when they reach across a visibility boundary.

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use dz_diag::Diagnostics;
use dz_project::ModuleId;
use dz_span::SourceMap;

struct Checked {
    rendered: String,
    codes: Vec<&'static str>,
    error_count: usize,
    module_count: usize,
    file_count: usize,
    /// The files of the workspace's own modules, not the standard library's.
    own_file_count: usize,
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/workspace").join(name)
}

/// Snapshots must not depend on where the repository is checked out, or on which operating
/// system ran them. Diagnostics name files by absolute path, so normalise separators first
/// (the rendered text is native, with backslashes on Windows) and then drop everything
/// above the fixture root; and a diagnostic that reports an OS error quotes the OS's own
/// wording, which is redacted by [`redact_os_error`].
fn redact(rendered: &str) -> String {
    const MARKER: &str = "tests/workspace/";
    rendered
        .replace('\\', "/")
        .lines()
        .map(|l| match l.find(MARKER) {
            Some(i) => format!(
                "{}{}",
                &l[..l[..i].rfind(' ').map_or(0, |s| s + 1)],
                &l[i + MARKER.len()..]
            ),
            None => l.to_owned(),
        })
        .map(|l| redact_os_error(&l))
        .collect::<Vec<_>>()
        .join("\n")
}

/// Replace the operating system's own message for a failed file operation.
///
/// The same missing file is "The system cannot find the path specified. (os error 3)" on
/// Windows and "No such file or directory (os error 2)" on Linux and macOS. Keeping it in
/// the *diagnostic* is right — "permission denied" and "not found" are different problems
/// and a user needs to know which — but a snapshot that pins it is pinning the operating
/// system rather than the compiler, and fails everywhere it was not recorded.
fn redact_os_error(line: &str) -> String {
    let Some(at) = line.find("(os error ") else { return line.to_owned() };
    match line[..at].rfind(": ") {
        Some(start) => format!("{}: <os error>", &line[..start]),
        None => line.to_owned(),
    }
}

/// Run manifest loading, parsing and resolution over one workspace.
fn check(entry: &Path) -> Checked {
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();

    let Some(ws) = dz_project::load(entry, &mut map, &mut diags) else {
        diags.sort_by_position();
        let codes = diags.iter().filter_map(|d| d.code).collect();
        let error_count = diags.error_count();
        return Checked {
            rendered: dz_diag::render_to_string(&map, &diags),
            codes,
            error_count,
            module_count: 0,
            file_count: 0,
            own_file_count: 0,
        };
    };

    let mut files: HashMap<ModuleId, Vec<dz_resolve::ParsedFile>> = HashMap::new();
    let mut file_count = 0;
    let mut own_file_count = 0;
    for module in ws.modules() {
        let mut parsed = Vec::new();
        for (n, path) in module.sources.iter().enumerate() {
            // `std`'s files are in the map already, and by those is it known which are of `json`.
            let id = module.embedded_files.get(n).copied().unwrap_or_else(|| {
                let bytes = module.read_source(path).expect("fixture source");
                map.add_bytes(path, &bytes).expect("fixture source is UTF-8")
            });
            let text = map.get(id).text().to_owned();
            let lexed = dz_lex::lex(id, &text);
            let p = dz_parse::parse(id, &text, &lexed.tokens);
            diags.extend(lexed.diagnostics);
            diags.extend(p.diagnostics);
            parsed.push(dz_resolve::ParsedFile { file: id, ast: p.ast.into() });
            file_count += 1;
            if module.id != ws.prelude {
                own_file_count += 1;
            }
        }
        files.insert(module.id, parsed);
    }

    if !diags.has_errors() {
        // `std` declares some of itself under `#if`, `String` by pointer width (T-0489): keep the
        // branches a default build keeps, as the driver does.
        let flags = dz_driver::cfg::resolve_flags(&ws, &Default::default(), &mut diags);
        for (id, parsed) in files.iter_mut() {
            dz_driver::cfg::strip(&ws, &flags, *id, parsed, &mut diags);
        }
        // Declarations in a body lifted to module level, as the driver does (D-0172).
        let _ = dz_macro::hoist(&mut files, &mut diags);
        dz_resolve::join_methods(&mut files, &mut diags);
        diags.extend(dz_resolve::resolve(&ws, &files).diagnostics);
    }
    diags.sort_by_position();

    let rendered = redact(&dz_diag::render_to_string(&map, &diags));

    Checked {
        codes: diags.iter().filter_map(|d| d.code).collect(),
        error_count: diags.error_count(),
        module_count: ws.len(),
        file_count,
        own_file_count,
        rendered,
    }
}

// --- the milestone criterion ---------------------------------------------

#[test]
fn a_three_module_workspace_resolves_cleanly() {
    let r = check(&fixture("good"));
    assert_eq!(r.error_count, 0, "expected a clean workspace:\n{}", r.rendered);
    // Five, not three: the prelude is a real module in every workspace (spec §18.23), and so
    // is the C library it imports for its heap (spec §14.2).
    assert_eq!(r.module_count, 5, "game plus two libraries plus the prelude and its libc");
    // Five of the workspace's own, and the standard library's, one declaration to a file.
    assert_eq!(r.file_count, 5 + dz_project::STD_SOURCES.len());
}

#[test]
fn a_module_is_one_namespace_across_its_files() {
    // engine/internal.dz names `Layer`, `Renderer` and `make_renderer` from render.dz
    // without importing anything (spec §3.1). If that broke, `good` would not be clean.
    let r = check(&fixture("good"));
    assert!(r.codes.is_empty(), "{}", r.rendered);
}

#[test]
fn private_access_across_modules_is_rejected() {
    let r = check(&fixture("private"));
    for expected in [
        dz_diag::codes::PRIVATE_ITEM,
        dz_diag::codes::UNKNOWN_MODULE,
        dz_diag::codes::DUPLICATE_DEFINITION,
        dz_diag::codes::UNRESOLVED_NAME,
        dz_diag::codes::NO_SUCH_MEMBER,
        dz_diag::codes::SHADOWED_BINDING,
        dz_diag::codes::UNUSED_IMPORT,
    ] {
        assert!(r.codes.contains(&expected), "expected {expected} in:\n{}", r.rendered);
    }
    // Two private-access violations: a non-`pub` function, and a `pub(module)` field
    // reached from outside its module.
    let private = r.codes.iter().filter(|c| **c == dz_diag::codes::PRIVATE_ITEM).count();
    assert_eq!(private, 2, "{}", r.rendered);
}

/// Two paths to two modules named `util`, which were merged into the first (spec §3.2, T-0791).
#[test]
fn two_modules_of_one_name_are_rejected() {
    let r = check(&fixture("two_of_a_name/app"));
    assert_eq!(r.codes, [dz_diag::codes::MODULE_NAME_TAKEN], "{}", r.rendered);
    for manifest in ["util_one/dazzle.toml", "util_two/dazzle.toml"] {
        assert!(r.rendered.replace('\\', "/").contains(manifest), "{}", r.rendered);
    }
}

#[test]
fn circular_module_dependencies_are_rejected() {
    let r = check(&fixture("cycle/a"));
    assert!(
        r.codes.contains(&dz_diag::codes::MODULE_CYCLE),
        "expected a cycle error:\n{}",
        r.rendered
    );
}

#[test]
fn manifest_problems_are_reported_with_spans() {
    let r = check(&fixture("badmanifest"));
    for expected in [
        dz_diag::codes::MANIFEST_BAD_VALUE,
        dz_diag::codes::MANIFEST_MISSING_FIELD,
        dz_diag::codes::MANIFEST_MISSING,
        dz_diag::codes::MANIFEST_NO_SOURCES,
    ] {
        assert!(r.codes.contains(&expected), "expected {expected}:\n{}", r.rendered);
    }
    // Every manifest diagnostic must point somewhere, not just name the file.
    assert!(r.rendered.contains("dazzle.toml:"), "{}", r.rendered);
}

// --- snapshots ------------------------------------------------------------

/// The diagnostics each fixture workspace gets, and how many files of its own it has. Not
/// the standard library's: that count changes with every file `std` gains, which is not
/// what this pins, and it failed CI from T-0175 to T-0177 for that alone.
/// `a_three_module_workspace_resolves_cleanly` checks that every `std` file is loaded.
#[test]
fn diagnostics_snapshot() {
    for name in ["good", "private", "cycle/a", "badmanifest"] {
        let r = check(&fixture(name));
        let body = if r.rendered.is_empty() { "(none)\n".to_owned() } else { r.rendered };
        insta::assert_snapshot!(
            format!("workspace_{}", name.replace('/', "_")),
            format!("modules: {}, own files: {}\n\n{}", r.module_count, r.own_file_count, body)
        );
    }
}

// --- targeted rules -------------------------------------------------------

/// Resolve a single-file, single-module workspace built on the fly.
fn check_snippet(source: &str) -> Vec<&'static str> {
    let dir = std::env::temp_dir().join(format!("dz_resolve_{}", fastish_hash(source)));
    let _ = std::fs::create_dir_all(dir.join("src"));
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"t\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = { open = true }\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/a.dz"), source).unwrap();
    let r = check(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    r.codes
}

fn fastish_hash(s: &str) -> u64 {
    let mut h = 0xcbf29ce484222325u64;
    for b in s.bytes() {
        h ^= b as u64;
        h = h.wrapping_mul(0x100000001b3);
    }
    h
}

/// `std` belongs to the standard library (spec §14.4): a project cannot take the name, or
/// `std::Vec2` could mean something other than the compiler's.
#[test]
fn a_module_cannot_be_named_under_std() {
    for name in ["std", "std::math", "std::mine"] {
        let dir = std::env::temp_dir().join(format!("dz_resolve_std_{}", name.replace("::", "_")));
        let _ = std::fs::create_dir_all(dir.join("src"));
        std::fs::write(
            dir.join("dazzle.toml"),
            format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n"),
        )
        .unwrap();
        std::fs::write(dir.join("src/a.dz"), "fn f() {}\n").unwrap();
        let r = check(&dir);
        let _ = std::fs::remove_dir_all(&dir);
        assert!(r.codes.contains(&dz_diag::codes::MANIFEST_BAD_VALUE), "{name}:\n{}", r.rendered);
        assert!(r.rendered.contains("reserved for the standard library"), "{}", r.rendered);
    }
}

#[test]
fn builtin_types_and_functions_resolve() {
    let codes = check_snippet(
        "fn f(a: i32, b: f32, c: &str, d: bool) -> usize {\n    \
             println!(\"{}\", a)\n    \
             return sizeof(i32)\n\
         }\n",
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn a_local_shadows_nothing_it_should_not() {
    // Same scope: rejected. Inner scope: allowed.
    assert!(check_snippet("fn f() {\n let a = 1\n let a = 2\n}\n")
        .contains(&dz_diag::codes::SHADOWED_BINDING));
    assert!(check_snippet("fn f() {\n let a = 1\n {\n let a = 2\n }\n}\n").is_empty());
}

#[test]
fn method_bodies_see_their_struct_fields_unqualified() {
    // spec §7.3 — `m_count` resolves without `self.`
    let codes = check_snippet(
        "struct S {\n    m_count: u32\n    pub fn bump(&mut self) {\n        \
         m_count += 1\n    }\n}\n",
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn an_or_clause_binds_the_error_only_when_it_is_named() {
    // spec §9.4 — there is no implicit `it`.
    let codes = check_snippet("fn f(x: i32?) {\n    let v = x or { return }\n}\n");
    assert!(codes.is_empty(), "{codes:?}");

    let named = check_snippet(
        "fn g() !-> i32 {\n    return 1\n}\n\
         fn f() {\n    let v = g() or { e ->\n        println!(\"{}\", e.message)\n        return\n    }\n}\n",
    );
    assert!(named.is_empty(), "{named:?}");

    // `it` is not in scope: the binding must be written out.
    let implicit = check_snippet(
        "fn f(x: i32?) {\n    let v = x or {\n        println!(\"{}\", it)\n        return\n    }\n}\n",
    );
    assert!(implicit.contains(&dz_diag::codes::UNRESOLVED_NAME), "{implicit:?}");
}

#[test]
fn declaration_order_within_a_module_does_not_matter() {
    let codes = check_snippet(
        "fn first() -> i32 {\n    return second()\n}\n\nfn second() -> i32 {\n    return 1\n}\n",
    );
    assert!(codes.is_empty(), "{codes:?}");
}

#[test]
fn a_let_initialiser_cannot_see_its_own_binding() {
    // `let x = x` must refer to an outer `x`, and there is none here.
    let codes = check_snippet("fn f() {\n    let x = x\n}\n");
    assert!(codes.contains(&dz_diag::codes::UNRESOLVED_NAME), "{codes:?}");
}
