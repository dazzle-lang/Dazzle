//! `dz new`: the project it writes loads and checks with no diagnostics, and it refuses a
//! folder it cannot name or would overwrite. Checked, not built, so no C++ compiler is
//! needed.

use std::path::PathBuf;
use std::process::{Command, Output};

fn dz(args: &[&str], dir: &PathBuf) -> Output {
    Command::new(env!("CARGO_BIN_EXE_dz")).args(args).current_dir(dir).output().unwrap()
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dz_new_{name}"));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn new_project_checks_clean() {
    let dir = scratch("clean");
    let out = dz(&["new", "my-game"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let manifest = std::fs::read_to_string(dir.join("my-game/dazzle.toml")).unwrap();
    // A `-` is not allowed in a module name, so it is read as `_`.
    assert!(manifest.contains("name    = \"my_game\""), "{manifest}");
    // The version with no patch number, which every 0.5.N takes (D-0195).
    let mut this = env!("CARGO_PKG_VERSION").split('.');
    let line = format!("{}.{}", this.next().unwrap(), this.next().unwrap());
    assert!(manifest.contains(&format!("dazzle  = \"{line}\" ")), "{manifest}");
    // The compact layout, said out loud, and read back as it is said (D-0133).
    assert!(manifest.contains("[fmt]\nmax_width    = 100"), "{manifest}");
    assert!(manifest.contains("compact_arms = true"), "{manifest}");
    let out = dz(&["check", "my-game"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(out.stderr.is_empty(), "{}", String::from_utf8_lossy(&out.stderr));
    // The first file a newcomer opens is held to `dz fmt`, as the examples are.
    let out = dz(&["fmt", "--check", "my-game/src/main.dz"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stdout));
}

/// `dz fmt` with no file formats the project in the current folder, as `dz check` checks
/// it (T-0287), and says so where there is none.
#[test]
fn fmt_with_no_file_takes_the_project() {
    let dir = scratch("fmt").join("tidy");
    std::fs::create_dir_all(&dir).unwrap();
    assert!(dz(&["new", "."], &dir).status.success());
    let main = dir.join("src/main.dz");
    std::fs::write(&main, "on start(){\nprintln!(\"hi\")\n}\n").unwrap();

    let out = dz(&["fmt", "--check"], &dir);
    assert!(!out.status.success(), "an unformatted project passed `dz fmt --check`");
    assert!(String::from_utf8_lossy(&out.stdout).contains("main.dz"));
    let out = dz(&["fmt"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(&main).unwrap(), "on start() {\n    println!(\"hi\")\n}\n");
    assert!(dz(&["fmt", "--check"], &dir).status.success());

    let out = dz(&["fmt"], &dir.join("src"));
    assert!(!out.status.success(), "`dz fmt` with no project should be refused");
    assert!(String::from_utf8_lossy(&out.stderr).contains("no dazzle.toml"));
}

#[test]
fn new_in_the_current_folder() {
    let dir = scratch("here").join("hello");
    std::fs::create_dir_all(&dir).unwrap();
    let out = dz(&["new", "."], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let manifest = std::fs::read_to_string(dir.join("dazzle.toml")).unwrap();
    assert!(manifest.contains("name    = \"hello\""), "{manifest}");
    // The project is here, so the steps start at `dz run`, not `cd .` (T-0417).
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(!said.contains("cd ."), "{said}");
    assert!(said.contains("    dz run\n"), "{said}");
}

/// A project made elsewhere still says to go there first.
#[test]
fn new_elsewhere_says_where_to_go() {
    let dir = scratch("elsewhere");
    let out = dz(&["new", "game"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(String::from_utf8_lossy(&out.stdout).contains("    cd game\n    dz run\n"));
}

/// `--help` and `-h` after any command print that command's usage and succeed, as every
/// other tool takes them (T-0416).
#[test]
fn every_command_takes_help() {
    let dir = scratch("help");
    for command in ["new", "run", "build", "c", "test", "bench", "check", "fix", "fmt", "explain"] {
        for flag in ["--help", "-h"] {
            let out = dz(&[command, flag], &dir);
            let said = String::from_utf8_lossy(&out.stdout);
            assert!(
                out.status.success(),
                "`dz {command} {flag}`: {}",
                String::from_utf8_lossy(&out.stderr)
            );
            assert!(said.contains(&format!("dz {command} ")), "`dz {command} {flag}`: {said}");
        }
    }
    // Only its own lines, not the whole usage.
    let said = String::from_utf8_lossy(&dz(&["new", "--help"], &dir).stdout).into_owned();
    assert!(said.contains("dz new --agent <path>"), "{said}");
    assert!(!said.contains("dz run"), "{said}");
    // And nothing was made of the flag.
    assert!(std::fs::read_dir(&dir).unwrap().next().is_none(), "`dz new --help` made a folder");
    for command in ["api", "query", "doc", "agent", "examples", "lsp", "rename"] {
        let out = dz(&[command, "--help"], &dir);
        assert!(
            out.status.success(),
            "`dz {command} --help`: {}",
            String::from_utf8_lossy(&out.stderr)
        );
    }
}

#[test]
fn new_refuses_what_it_cannot_name_or_would_overwrite() {
    let dir = scratch("refused");
    for name in ["fn", "std", "9lives"] {
        let out = dz(&["new", name], &dir);
        assert!(!out.status.success(), "`dz new {name}` should be refused");
        assert!(!dir.join(name).exists(), "`dz new {name}` left a folder behind");
    }
    assert!(dz(&["new", "game"], &dir).status.success());
    let out = dz(&["new", "game"], &dir);
    assert!(!out.status.success(), "a second `dz new game` should be refused");
}

#[test]
fn agent_files_only_when_asked() {
    let dir = scratch("agent");
    assert!(dz(&["new", "plain"], &dir).status.success());
    assert!(!dir.join("plain/AGENTS.md").exists() && !dir.join("plain/CLAUDE.md").exists());

    let out = dz(&["new", "--agent", "helped"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let read = |name: &str| std::fs::read_to_string(dir.join("helped").join(name)).unwrap();
    assert!(read("AGENTS.md").starts_with("# Dazzle primer"));
    assert_eq!(read("CLAUDE.md"), "@AGENTS.md\n");
    assert!(read(".claude/skills/dazzle/SKILL.md").contains("dz explain"));
    // The skill's folder is a plugin whose language server is this compiler.
    let json = |p: &str| serde_json::from_str::<serde_json::Value>(&read(p)).unwrap();
    assert_eq!(json(".claude/skills/dazzle/.claude-plugin/plugin.json")["name"], "dazzle");
    let server = &json(".claude/skills/dazzle/.lsp.json")["dazzle"];
    assert_eq!((&server["command"], &server["args"][0]), (&"dz".into(), &"lsp".into()));
    assert_eq!(server["extensionToLanguage"][".dz"], "dazzle");
    assert!(dz(&["check", "helped"], &dir).status.success());
}

#[test]
fn agent_init_adds_and_never_overwrites() {
    let dir = scratch("agent_init");
    let out = dz(&["agent", "init"], &dir);
    assert!(!out.status.success(), "there is no project here");

    assert!(dz(&["new", "game"], &dir).status.success());
    std::fs::write(dir.join("game/CLAUDE.md"), "mine\n").unwrap();
    let out = dz(&["agent", "init", "game"], &dir);
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(std::fs::read_to_string(dir.join("game/CLAUDE.md")).unwrap(), "mine\n");
    assert!(dir.join("game/AGENTS.md").exists());
    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("kept CLAUDE.md"), "{said}");
}

/// Every `dz` command the skill names is one `dz` has.
#[test]
fn the_agent_skill_names_real_commands() {
    let dir = scratch("agent_skill");
    assert!(dz(&["new", "--agent", "game"], &dir).status.success());
    let skill = std::fs::read_to_string(dir.join("game/.claude/skills/dazzle/SKILL.md")).unwrap();
    let usage = String::from_utf8_lossy(&dz(&["--help"], &dir).stdout).into_owned();
    for after in skill.split("`dz ").skip(1) {
        let command = after.split([' ', '`']).next().unwrap();
        assert!(usage.contains(&format!("dz {command}")), "the skill says `dz {command}`");
    }
}
