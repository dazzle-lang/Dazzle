//! A table or key `dazzle.toml` does not have, or one written twice, is an error (spec §3.1,
//! T-0848): one case for each table, since each lists its keys apart.

use dz_diag::Diagnostics;
use dz_span::SourceMap;

/// What loading a project with the manifest `text` says, each with its help.
fn said(name: &str, text: &str) -> Vec<String> {
    let dir = std::env::temp_dir().join(format!("dz_keys_{name}_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {}\n").unwrap();
    std::fs::write(dir.join("dazzle.toml"), text).unwrap();
    let mut diags = Diagnostics::default();
    dz_project::load(&dir, &mut SourceMap::new(), &mut diags);
    let _ = std::fs::remove_dir_all(&dir);
    diags
        .iter()
        .map(|d| {
            assert_eq!(d.code, Some("DZ0004"), "{}", d.message);
            format!("{} | {}", d.message, d.notes.join(" | "))
        })
        .collect()
}

const MODULE: &str = "[module]\nname = \"keys\"\nsources = [\"src/**/*.dz\"]\n";
const DEPS: &str = "[dependencies]\nstd = { open = true }\n";

#[test]
fn every_key_a_manifest_has_is_taken() {
    let text = format!(
        "{MODULE}version = \"1.0\"\ndazzle = \"0.1\"\nexclude = [\"src/old/**\"]\n{DEPS}[names]\n[flags]\nFAST = true\n\
         [build]\ncc = \"clang\"\ncxx = \"clang++\"\ncpp_standard = \"c++17\"\noutput = \"static-lib\"\n\
         init = \"K_Init\"\nshutdown = \"K_End\"\noptimize = \"debug\"\ntype_info = \"used\"\n\
         track_memory = false\ncheck_trusted = false\ncheck_overflow = true\nregions = true\ntarget = \"web\"\n\
         files = [\"src\"]\n[build.target.web]\nasyncify = true\ncc = \"emcc\"\n\
         [build.target.windows]\nconsole = false\n[build.target.linux]\ncxx = \"g++\"\n\
         [cpp]\ndefines = [\"A\"]\n[fmt]\nmax_width = 100\n"
    );
    assert_eq!(said("all", &text), Vec::<String>::new());
}

#[test]
fn a_misspelled_key_or_table_is_an_error_that_names_the_one_meant() {
    let cases = [
        ("version", format!("{MODULE}versoin = \"1.0\"\n{DEPS}"), "`versoin` in `[module]`"),
        (
            "optimize",
            format!("{MODULE}{DEPS}[build]\noptimise = \"release\"\n"),
            "`optimise` in `[build]`",
        ),
        (
            "asyncify",
            format!("{MODULE}{DEPS}[build.target.web]\nasincify = true\n"),
            "`asincify` in `[build.target.web]`",
        ),
        ("[flags]", format!("{MODULE}{DEPS}[flag]\nFAST = true\n"), "table `[flag]`"),
        ("[fmt]", format!("{MODULE}{DEPS}[ftm]\nmax_width = 90\n"), "table `[ftm]`"),
        ("defines", format!("{MODULE}{DEPS}[cpp]\ndefine = [\"A\"]\n"), "`define` in `[cpp]`"),
    ];
    for (i, (meant, text, wrong)) in cases.iter().enumerate() {
        let said = said(&format!("misspelled{i}"), text);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(wrong), "{said:?}");
        assert!(said[0].contains(&format!("did you mean `{meant}`?")), "{said:?}");
    }
    // With its dependencies in it, everything they hold is missed too; the first says why.
    let said = said("dependancies", &format!("{MODULE}[dependancies]\nstd = {{ open = true }}\n"));
    assert!(said[0].contains("did you mean `[dependencies]`?"), "{said:?}");
}

/// `language` is a word of a short list, `rename` a table of names Dazzle can write, and `tags` one
/// of tables (spec §15.1). Whether the header has them is asked once it is read.
#[test]
fn a_recipes_language_and_names_are_checked() {
    let recipe = |lines: &str| format!("{MODULE}{DEPS}[cpp.libs.k]\nsources = []\n{lines}\n");
    let ok = recipe(
        "tags = { \"Ev.type\" = {\n  key = [\"DOWN\", 3],\n  \"u.b\" = -1,\n} }\n\
         language = \"objective-c\"\nrename = { match = \"match_\", \"Style.in\" = \"in_\" }\n\
         [cpp.libs.k.target.macos]\nlanguage = \"objective-c\"",
    );
    assert_eq!(said("recipe_ok", &ok), Vec::<String>::new());
    let cases = [
        ("language = \"-fplugin=x\"", "objective-c"),
        ("rename = [\"match\"]", "a table of the header's names"),
        ("rename = { match = \"impl\" }", "a name Dazzle can write"),
        ("rename = { match = \"a::b\" }", "a name Dazzle can write"),
        ("rename = { match = \"\" }", "a name Dazzle can write"),
        ("rename = { match = true }", "a name Dazzle can write"),
        ("tags = [\"Ev.type\"]", "a table of tags"),
        ("tags = { \"Ev.type\" = 1 }", "a table of members"),
        ("tags = { \"Ev.type\" = { key = true } }", "a constant of the header's"),
        ("tags = { \"Ev.type\" = { key = [] } }", "at least one value"),
    ];
    for (i, (lines, what)) in cases.iter().enumerate() {
        let said = said(&format!("recipe{i}"), &recipe(lines));
        assert_eq!(said.len(), 1, "{lines}: {said:?}");
        assert!(said[0].contains(what), "{lines}: {said:?}");
    }
}

#[test]
fn what_has_no_near_name_is_told_what_there_is() {
    let cases = [
        (
            format!("{MODULE}licence = \"MIT\"\n{DEPS}"),
            "`name`, `version`, `dazzle`, `sources`, `exclude`",
        ),
        (format!("{MODULE}{DEPS}[profile]\nx = 1\n"), "`[module]`, `[dependencies]`"),
        (format!("{MODULE}{DEPS}[build.target.amiga]\ncc = \"vbcc\"\n"), "targets are"),
        (format!("{MODULE}{DEPS}[flags.FAST]\ndefault = true\n"), "`FAST = { … }`"),
        (format!("name = \"above\"\n{MODULE}{DEPS}"), "is in a table"),
    ];
    for (i, (text, help)) in cases.iter().enumerate() {
        let said = said(&format!("unknown{i}"), text);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].contains(help), "{said:?}");
    }
}

#[test]
fn what_is_written_twice_is_an_error() {
    let cases = [
        (format!("{MODULE}{DEPS}[build]\ncc = \"clang\"\ncc = \"gcc\"\n"), "`cc`"),
        (format!("{MODULE}name = \"other\"\n{DEPS}"), "`name`"),
        (format!("{MODULE}{DEPS}std = {{ open = true }}\n"), "`std`"),
        (format!("{MODULE}[dependencies]\nstd = {{ open = true, open = false }}\n"), "`open`"),
        (format!("{MODULE}{DEPS}[flags]\nFAST = true\nFAST = false\n"), "`FAST`"),
        (format!("{MODULE}{DEPS}[build]\ncc = \"clang\"\n[build]\nregions = true\n"), "`[build]`"),
    ];
    for (i, (text, what)) in cases.iter().enumerate() {
        let said = said(&format!("twice{i}"), text);
        assert_eq!(said.len(), 1, "{said:?}");
        assert!(said[0].starts_with(&format!("{what} is written twice")), "{said:?}");
    }
}

/// A file named two ways is one file, and its declarations are declared once (T-0975); two of one
/// name in two folders are two.
#[test]
fn one_file_named_two_ways_is_loaded_once() {
    let dir = std::env::temp_dir().join(format!("dz_keys_twice_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/sub")).unwrap();
    for f in ["src/a.dz", "src/sub/a.dz", "src/b.dz"] {
        std::fs::write(dir.join(f), "").unwrap();
    }
    let sources = "\"src/a.dz\", \"src/../src/a.dz\", \"./src/*.dz\", \"src/sub/../**/*.dz\"";
    let text = format!("[module]\nname = \"twice\"\nsources = [{sources}]\n{DEPS}");
    std::fs::write(dir.join("dazzle.toml"), text).unwrap();
    let mut diags = Diagnostics::default();
    let ws = dz_project::load(&dir, &mut SourceMap::new(), &mut diags).unwrap();
    let mut names: Vec<String> = ws
        .module(ws.root)
        .sources
        .iter()
        .map(|p| std::fs::canonicalize(p).unwrap().to_string_lossy().replace('\\', "/"))
        .collect();
    names.sort();
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(names.len(), 3, "{names:?}");
    assert!(names[2].ends_with("src/sub/a.dz"), "{names:?}");
}

/// A recipe's folders for one target may hold what only that target's build makes, so they are
/// looked for when that target is built, and only then (spec §15.1, T-1095). What else a table
/// for another target says is checked on every one: its keys, and the sources it names.
#[test]
fn a_folder_of_another_target_is_looked_for_when_that_target_is_built() {
    let dir = std::env::temp_dir().join(format!("dz_keys_elsewhere_{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.dz"), "on start() {}\n").unwrap();
    let said = |tables: &str, target: dz_project::Target| {
        std::fs::write(dir.join("dazzle.toml"), format!("{MODULE}{DEPS}{tables}")).unwrap();
        let mut diags = Diagnostics::default();
        let map = &mut SourceMap::new();
        dz_project::load_for(&dir, map, &mut diags, None, Some(target), true, &mut |_, _| {});
        diags.iter().map(|d| d.message.clone()).collect::<Vec<_>>()
    };
    let (host, web) = (dz_project::Target::Host, dz_project::Target::Web);
    let missing = |d: &str| format!("directory `{d}` does not exist");
    for table in ["cpp", "cpp.libs.k"] {
        let folders = |of: &str| {
            format!("[{table}{of}]\ninclude_dirs = [\"page\"]\nlib_dirs = [\"page/lib\"]\n")
        };
        let page = folders(".target.web");
        assert_eq!(said(&page, host), Vec::<String>::new(), "{table}");
        assert_eq!(said(&page, web), [missing("page"), missing("page/lib")], "{table}");
        let base = folders("");
        assert_eq!(said(&base, host), [missing("page"), missing("page/lib")], "{table}");
        let wrong = said(&format!("[{table}.target.web]\ninclude_dir = [\"page\"]\n"), host);
        assert!(wrong.len() == 1 && wrong[0].contains("unknown key"), "{wrong:?}");
    }
    let sources = said("[cpp.libs.k.target.web]\nsources = [\"page.c\"]\n", host);
    assert_eq!(sources, ["source `page.c` does not exist"]);
    let _ = std::fs::remove_dir_all(&dir);
}
