//! What a manifest lets its module name (spec §3.2), across real modules and the whole
//! pipeline: `open`, `[names]`, public dependencies reached by path and by `via`, a file's
//! `{ … }` import, and the mistakes around them. The resolver and the checker must agree on
//! what a bare name means, so a conflict is one error and a name that resolves is also
//! well-typed.
//!
//! Two workspaces, because an error in resolution stops the checker for the whole program:
//! `opened` must check clean all the way through, and `opened_errors` makes each mistake
//! once against the same libraries.

use std::path::{Path, PathBuf};

use dz_diag::{codes, Severity};

fn workspace(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tests/workspace").join(name)
}

/// Error codes reported in one of the workspace's files, by its file name.
fn errors_in(a: &dz_driver::Analysis, file_name: &str) -> Vec<&'static str> {
    let mut out: Vec<&'static str> = a
        .diags
        .iter()
        .filter(|d| d.severity == Severity::Error)
        .filter(|d| {
            d.primary_span().is_some_and(|(f, _)| {
                a.map.get(f).path().file_name().is_some_and(|n| n == file_name)
            })
        })
        .filter_map(|d| d.code)
        .collect();
    out.sort();
    out
}

#[test]
fn a_manifest_names_what_every_file_uses_and_it_type_checks() {
    let a = dz_driver::analyse(&workspace("opened"));
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    assert!(!a.diags.has_errors(), "{rendered}");
    // Checking ran, so the names resolution chose were also typed.
    assert!(a.hir.is_some() && a.mono.is_some(), "{rendered}");
    assert!(!a.diags.iter().any(|d| d.code == Some(codes::UNUSED_IMPORT)), "{rendered}");
    // `wrapper` has a function awaiting review, which this module never calls: that is the
    // binding's author's list, not its dependents' (D-0173).
    assert!(!a.diags.iter().any(|d| d.code == Some(codes::AWAITING_REVIEW)), "{rendered}");
}

#[test]
fn each_mistake_is_one_error_where_it_is_made() {
    let a = dz_driver::analyse(&workspace("opened_errors"));
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let mut want = vec![codes::UNRESOLVED_NAME, codes::UNKNOWN_MODULE, codes::AMBIGUOUS_NAME];
    want.sort();
    assert_eq!(errors_in(&a, "conflict.dz"), want, "{rendered}");
    assert_eq!(errors_in(&a, "leaky.dz"), vec![codes::PRIVATE_DEPENDENCY_IN_PUBLIC], "{rendered}");
    // An export list's mistakes are its manifest's, and a name not exported is the use's
    // (D-0174).
    let mut manifest = vec![codes::UNRESOLVED_NAME, codes::DUPLICATE_DEFINITION];
    manifest.sort();
    assert_eq!(errors_in(&a, "dazzle.toml"), manifest, "{rendered}");
    assert_eq!(errors_in(&a, "exports.dz"), vec![codes::UNRESOLVED_NAME], "{rendered}");
    // A call to a function awaiting review, from the module that depends on it (D-0173).
    assert_eq!(errors_in(&a, "drafted.dz"), vec![codes::UNREVIEWED], "{rendered}");
    // Nothing anywhere else: no cascade into the libraries or the manifests.
    let total = a.diags.iter().filter(|d| d.severity == Severity::Error).count();
    assert_eq!(total, 8, "{rendered}");
}

#[test]
fn the_help_writes_the_fix() {
    let a = dz_driver::analyse(&workspace("opened_errors"));
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    // The ambiguity names every way to write it, by key, and the manifest's way to choose.
    assert!(rendered.contains("`std::Vec3` or `geo::Vec3` or `phys::Vec3`"), "{rendered}");
    assert!(rendered.contains("`[names]` `Vec3 = \"std\"`"), "{rendered}");
    // A private name is explained, not suggested back as its own spelling.
    assert!(!rendered.contains("did you mean `secret`"), "{rendered}");
    assert!(rendered.contains("module `geo` has a `secret`"), "{rendered}");
    // A private dependency's type says how to export it, and which key to make public.
    assert!(rendered.contains("`export = [\"Handle\", \"Kind\"]` on `hidden`"), "{rendered}");
    assert!(rendered.contains("mark `hidden` `pub = true`"), "{rendered}");
    assert!(rendered.contains("`geo` exports no `Colour`"), "{rendered}");
}

/// A dependency's `pub macro` is written with the dependency's name, though it is opened, and a
/// macro that is not found says so (spec §12.5, T-1243).
#[test]
fn a_macro_of_an_opened_dependency_is_named_with_it() {
    let root = std::env::temp_dir().join("dz_driver_macro_of_dep");
    let _ = std::fs::remove_dir_all(&root);
    let write = |at: &str, text: &str| {
        let file = root.join(at);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, text).unwrap();
    };
    write(
        "dazzle.toml",
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nlib = { path = \"lib\", open = true }\n",
    );
    write(
        "lib/dazzle.toml",
        "[module]\nname = \"lib\"\nsources = [\"src/**/*.dz\"]\n\n[build]\noutput = \"static-lib\"\n",
    );
    write(
        "lib/src/lib.dz",
        "pub macro twice -> expr {\n    pattern { ( $x: expr ) }\n    expand { $x * 2 }\n}\n\n\
         pub macro make -> decl {\n    pattern { ( $n: ident ) }\n    expand { pub struct $n {} }\n}\n\n\
         macro inner -> expr {\n    pattern { ( $x: expr ) }\n    expand { $x }\n}\n",
    );
    write(
        "src/main.dz",
        "#make(A)\n\non start() {\n    let a = twice!(4)\n    let b = inner!(4)\n    let c = lib::twice!(4)\n}\n",
    );
    let a = dz_driver::analyse(&root);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(errors_in(&a, "main.dz"), vec![codes::UNKNOWN_MACRO; 3], "{rendered}");
    assert!(rendered.contains("write `lib::twice!`"), "{rendered}");
    assert!(rendered.contains("write `#lib::make`"), "{rendered}");
    // One that is not `pub` is not offered: it could not be written either.
    assert!(!rendered.contains("lib::inner"), "{rendered}");
}

/// A dependency nothing names is a warning on its manifest line (spec §3.2) — and one that
/// is used only through `[names]`, a `via`, a file's import, an opened name or a `.` call is
/// used; a public one is part of the interface and never reported.
#[test]
fn a_dependency_nothing_uses_is_reported_on_its_manifest_line() {
    let root = std::env::temp_dir().join("dz_driver_unused_dep");
    let _ = std::fs::remove_dir_all(&root);
    let lib = |name: &str, body: &str, deps: &str| {
        let dir = root.join("libs").join(name);
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("dazzle.toml"),
            format!(
                "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n{deps}\n[build]\noutput = \"static-lib\"\n"
            ),
        )
        .unwrap();
        std::fs::write(dir.join("src").join(format!("{name}.dz")), body).unwrap();
    };
    lib("inner", "pub fn deep() -> i32 {\n    return 1\n}\n", "");
    lib(
        "outer",
        "pub fn shallow() -> i32 {\n    return 2\n}\n",
        "inner = { path = \"../inner\", pub = true }\n",
    );
    lib("picked", "pub struct Pick {\n    pub a: i32\n}\n", "");
    lib("bare", "pub fn opened_fn() -> i32 {\n    return 3\n}\n", "");
    lib("imported", "pub fn chosen() -> i32 {\n    return 4\n}\n", "");
    lib("spare", "pub fn nobody() -> i32 {\n    return 5\n}\n", "");
    lib("shared", "pub fn interface() -> i32 {\n    return 6\n}\n", "");
    // Used only by `.`: a trait method on a value whose type is not the library's (T-0026).
    lib(
        "pretty",
        "pub trait Show {\n    fn show(&self) -> i32\n}\n\n\
         impl Show for i32 {\n    fn show(&self) -> i32 {\n        return 7\n    }\n}\n",
        "",
    );
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std      = { open = true }\n\
         outer    = { path = \"libs/outer\" }\n\
         deeper   = { via = \"outer::inner\" }\n\
         picked   = { path = \"libs/picked\" }\n\
         bare     = { path = \"libs/bare\", open = true }\n\
         imported = { path = \"libs/imported\" }\n\
         spare    = { path = \"libs/spare\" }\n\
         pretty   = { path = \"libs/pretty\" }\n\
         shared   = { path = \"libs/shared\", pub = true }\n\n\
         [names]\nPick = \"picked\"\n\n[build]\noutput = \"static-lib\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/app.dz"),
        "import imported::{ chosen }\n\n\
         fn all() -> i32 {\n    let n: i32 = 2\n    return deeper::deep() + opened_fn() + chosen() + Pick{ a: 1 }.a + n.show()\n}\n",
    )
    .unwrap();
    let a = dz_driver::analyse(&root);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&root);
    assert!(!a.diags.has_errors(), "{rendered}");
    let unused: Vec<String> = a
        .diags
        .iter()
        .filter(|d| d.code == Some(codes::UNUSED_DEPENDENCY))
        .map(|d| d.message.clone())
        .collect();
    assert_eq!(unused, vec!["dependency `spare` is never used".to_owned()], "{rendered}");
}

/// A dependency named only in a branch this build leaves out is used by the build that has it
/// (spec §12.10, T-1104): no warning. One named in a comment there is still unused.
#[test]
fn a_dependency_of_another_builds_branch_is_used() {
    let root = std::env::temp_dir().join("dz_driver_dropped_dependency");
    let _ = std::fs::remove_dir_all(&root);
    for name in ["page", "other", "spare"] {
        let at = root.join(name);
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n");
        std::fs::write(at.join("dazzle.toml"), manifest).unwrap();
        std::fs::write(at.join("src/lib.dz"), "pub fn draw() {}\n").unwrap();
    }
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[flags]\nPAGE = false\nREST = true\n\n\
         [dependencies]\nstd = { open = true }\npage = { path = \"page\" }\nother = { path = \"other\" }\n\
         spare = { path = \"spare\" }\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.dz"),
        "#if PAGE {\n    fn paint() {\n        page::draw()\n        // spare::draw()\n    }\n}\n\n\
         on start() {\n    #if REST {\n        println!(\"rest\")\n    } #else {\n        other::draw()\n    }\n}\n",
    )
    .unwrap();
    let a = dz_driver::analyse(&root);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&root);
    let said: Vec<&str> = a.diags.iter().map(|d| d.message.as_str()).collect();
    assert_eq!(said, ["dependency `spare` is never used"], "{rendered}");
}

/// A type named through its module answers the queries every type does (spec §5.5, T-1100).
#[test]
fn a_type_of_another_module_answers_its_queries() {
    let root = std::env::temp_dir().join("dz_driver_module_type_query");
    let _ = std::fs::remove_dir_all(&root);
    for (at, name, deps, main) in [
        (root.join("lib"), "lib", "", "pub struct Event {\n    pub a: i32\n}\n\npub enum Kind {\n    A\n}\n"),
        (
            root.clone(),
            "app",
            "lib = { path = \"lib\" }\n",
            "on start() {\n    let n: usize = lib::Event::size + lib::Kind::align\n    \
             let plain: bool = lib::Event::is_copyable\n    println!(\"{} {} {}\", n, plain, lib::Event::name)\n}\n",
        ),
    ] {
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = format!(
            "[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\nstd = {{ open = true }}\n{deps}"
        );
        std::fs::write(at.join("dazzle.toml"), manifest).unwrap();
        std::fs::write(at.join("src/main.dz"), main).unwrap();
    }
    let a = dz_driver::analyse(&root);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&root);
    assert!(!a.diags.has_errors(), "{rendered}");
}

/// A module that does not list `std` cannot name what is in it — and is told how to —
/// while the language's own constructs, which use it, still work (spec §14.4).
#[test]
fn a_module_that_does_not_list_std_cannot_name_it() {
    let dir = std::env::temp_dir().join("dz_driver_no_std");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("dazzle.toml"),
        "[module]\nname = \"bare\"\nsources = [\"src/**/*.dz\"]\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.dz"),
        "fn total(xs: &[]i32) -> i32 {\n    let mut t = 0\n    for x in xs {\n        t += x\n    }\n    return t\n}\n\n\
         on start() {\n    let xs: [3]i32 = [1, 2, 3]\n    println!(\"{}\", total(xs))\n    let v = Vec2{}\n}\n",
    )
    .unwrap();
    let a = dz_driver::analyse(&dir);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&dir);
    let errors: Vec<&str> =
        a.diags.iter().filter(|d| d.severity == Severity::Error).filter_map(|d| d.code).collect();
    assert_eq!(errors, vec![codes::UNRESOLVED_NAME], "{rendered}");
    assert!(rendered.contains("add `std = { open = true }`"), "{rendered}");
}

/// A `[names]` value is a dependency key, by the user's call (T-0027): a path, the spelling
/// code uses for a public dependency of a dependency, is refused with the two lines that give
/// it a key with `via` (spec §3.2).
#[test]
fn a_names_value_written_as_a_path_is_told_to_use_via() {
    let dir = std::env::temp_dir().join("dz_driver_names_path");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    let phys = workspace("opened").join("libs/phys");
    std::fs::write(
        dir.join("dazzle.toml"),
        format!(
            "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
             std  = {{ open = true }}\nphys = {{ path = {:?} }}\n\n[names]\nMeters = \"phys::units\"\n",
            phys.to_string_lossy().replace('\\', "/")
        ),
    )
    .unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {}\n").unwrap();
    let a = dz_driver::analyse(&dir);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&dir);
    let errors: Vec<&str> =
        a.diags.iter().filter(|d| d.severity == Severity::Error).filter_map(|d| d.code).collect();
    assert_eq!(errors, vec![codes::MANIFEST_BAD_VALUE], "{rendered}");
    assert!(rendered.contains("is a dependency key, and `phys::units` is a path"), "{rendered}");
    assert!(rendered.contains("`units = { via = \"phys::units\", open = true }`"), "{rendered}");
    assert!(rendered.contains("`Meters = \"units\"`"), "{rendered}");
}

/// A constant of another module named bare in a `case` alone uses what brought it in, an import
/// or an opened dependency (T-1282): taking either away, as the warning says to, broke the program.
#[test]
fn a_case_label_uses_what_brings_its_constant() {
    let root = std::env::temp_dir().join("dz_driver_case_label_import");
    let _ = std::fs::remove_dir_all(&root);
    for (name, body) in [("keys", "pub const UP: i32 = 1\n"), ("sizes", "pub const BIG: i32 = 2\n")]
    {
        let at = root.join(name);
        std::fs::create_dir_all(at.join("src")).unwrap();
        let manifest = format!("[module]\nname = \"{name}\"\nsources = [\"src/**/*.dz\"]\n");
        std::fs::write(at.join("dazzle.toml"), manifest).unwrap();
        std::fs::write(at.join("src/lib.dz"), body).unwrap();
    }
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(
        root.join("dazzle.toml"),
        "[module]\nname = \"app\"\nsources = [\"src/**/*.dz\"]\n\n[dependencies]\n\
         std = { open = true }\nkeys = { path = \"keys\" }\n\
         sizes = { path = \"sizes\", open = true }\n\n[build]\noutput = \"executable\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.dz"),
        "import keys::{ UP }\n\non start() {\n    switch 1 {\n        case UP { println!(\"up\") }\n\
         \x20       case BIG { println!(\"big\") }\n        default { }\n    }\n}\n",
    )
    .unwrap();
    let a = dz_driver::analyse(&root);
    let rendered = dz_diag::render_to_string(&a.map, &a.diags);
    let _ = std::fs::remove_dir_all(&root);
    assert_eq!(rendered, "");
}
