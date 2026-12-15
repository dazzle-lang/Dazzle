//! `dz doc` and `dz examples` (T-0249): what is built into the binary is what the repository
//! says, every way of naming it works, and the guide an agent is sent to (T-0250) names only
//! what exists.

use std::path::Path;
use std::process::Command;

fn dz(args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).args(args).output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    if !out.status.success() {
        text.push_str(&String::from_utf8_lossy(&out.stderr));
    }
    (out.status.success(), text.replace("\r\n", "\n"))
}

fn repo(path: &str) -> String {
    let full = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..").join(path);
    std::fs::read_to_string(full).unwrap().replace("\r\n", "\n")
}

fn prints(args: &[&str]) -> String {
    let (ok, text) = dz(args);
    assert!(ok, "`dz {}` failed:\n{text}", args.join(" "));
    text
}

#[test]
fn the_documents_are_the_repositorys() {
    assert_eq!(prints(&["doc", "primer"]), repo("docs/primer.md"));
    let index = prints(&["doc"]);
    assert!(index.contains("§6 ") && index.contains("§22"), "{index}");
    let shown = prints(&["examples", "show", "ecs", "src/query.dz"]);
    assert_eq!(shown, repo("examples/ecs/src/query.dz"));
    // A source file may be named without its `src/`.
    assert_eq!(prints(&["examples", "show", "ecs", "query.dz"]), shown);
    assert!(prints(&["examples"]).lines().any(|l| l.starts_with("ecs ")));
}

#[test]
fn a_section_is_named_by_number_id_or_word() {
    let section = prints(&["doc", "§6.4"]);
    assert!(section.starts_with("## 6.4 "), "{section}");
    assert!(!section.contains("\n## 6.5 "), "it ends at the next section");
    assert_eq!(prints(&["doc", "6.4"]), section);
    let chapter = prints(&["doc", "§6"]);
    assert!(chapter.starts_with("# 6. ") && chapter.contains("\n## 6.5 "));
    let decision = prints(&["doc", "D-0032"]);
    assert!(decision.starts_with("# D-0032: "), "{decision}");
    // Older text cites D-00NN as 18.NN.
    assert_eq!(prints(&["doc", "18.32"]), decision);
    assert!(prints(&["doc", "move semantics"]).starts_with("## 6.4 "));
    let (ok, said) = dz(&["doc", "nothing-is-called-this"]);
    assert!(!ok && said.contains("dz doc search"), "{said}");
}

/// Every section a diagnostic's help or the primer may send a reader to is there.
#[test]
fn every_cited_section_opens() {
    let mut cited: Vec<String> = Vec::new();
    let codes = repo("crates/dz_diag/src/codes.rs");
    for text in [repo("docs/primer.md"), codes] {
        for after in text.split('§').skip(1) {
            let number: String =
                after.chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
            let number = number.trim_end_matches('.').to_owned();
            if !number.is_empty() && !cited.contains(&number) {
                cited.push(number);
            }
        }
    }
    assert!(cited.len() > 20);
    for number in cited {
        prints(&["doc", &format!("§{number}")]);
    }
}

#[test]
fn search_finds_the_section_that_says_it() {
    let found = prints(&["doc", "search", "kills", "clause"]);
    assert!(found.contains("dz doc §6.7"), "{found}");
    let json = prints(&["doc", "search", "kills", "clause", "--format=json"]);
    let hits: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(hits.as_array().is_some_and(|h| h.iter().any(|h| h["reference"] == "§6.7")), "{json}");
    let (ok, _) = dz(&["doc", "search", "zzzzqqqq"]);
    assert!(!ok);
    // A word nothing says leaves what the others find, said so (T-0415).
    let partly = prints(&["doc", "search", "kills", "clause", "zzzzqqqq"]);
    assert!(partly.starts_with("nothing says all 3 of those words; these say 2"), "{partly}");
    assert!(partly.contains("§6.7"), "{partly}");
}

/// Every `dz` command the guide tells an agent to run is one `dz` has, the program it gives
/// is the raylib example's, spelt as the header spells it, and its recipe is the raylib
/// binding's, which the examples build.
#[test]
fn the_guide_names_only_what_exists() {
    let guide = repo("docs/agents/write-a-program.md");
    let (_, usage) = dz(&["--help"]);
    for after in guide.split("dz ").skip(1) {
        let word: String = after.chars().take_while(|c| c.is_ascii_lowercase()).collect();
        // Prose about the tool, "`dz` builds", is not a command.
        let known = [
            "doc", "new", "run", "check", "explain", "fix", "test", "fmt", "examples", "api",
            "query", "rename", "lsp", "fetch", "build",
        ];
        if known.contains(&word.as_str()) {
            assert!(usage.contains(&format!("dz {word}")), "the guide says `dz {word}`");
        }
    }
    let program = guide.split("```dz\n").nth(1).unwrap().split("```").next().unwrap();
    // The guide imports the header, `rl::DrawText`; the example calls the binding,
    // `rl::draw_text`, whose doc comment names the function it calls.
    let binding = repo("bindings/raylib/src/raylib.dz");
    let mut header_name = std::collections::HashMap::new();
    let mut said = None;
    for line in binding.lines() {
        if let Some(rest) = line.strip_prefix("/// The library's `") {
            said = rest.split('`').next();
        } else if let Some(rest) = line.strip_prefix("pub fn ") {
            let name = rest.split('(').next().unwrap();
            if let Some(c) = said.take() {
                header_name.insert(format!("rl::{name}("), format!("rl::{c}("));
            }
        }
    }
    let mut example = repo("examples/raylib/src/main.dz");
    for (binding_name, c) in &header_name {
        example = example.replace(binding_name.as_str(), c);
    }
    assert!(example.ends_with(program), "the guide's program is not the raylib example's");
    let recipe = guide.split("```toml\n").nth(1).unwrap().split("```").next().unwrap();
    let manifest = repo("bindings/raylib/dazzle.toml");
    for line in ["sources", "include_dirs", "defines", "link_libs", "frameworks", "flags"] {
        for said in recipe.lines().filter(|l| l.starts_with(line) && !l.contains("src/**")) {
            let squeezed = |s: &str| s.split_whitespace().collect::<Vec<_>>().join(" ");
            assert!(
                manifest.lines().any(|m| squeezed(m) == squeezed(said)),
                "the guide's `{said}` is not in the raylib binding's recipe"
            );
        }
    }
}
