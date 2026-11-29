//! `docs/primer.md`, the page an agent or a newcomer reads first, held to the compiler: every
//! `dz` block is a whole program that checks with no diagnostics and is laid out as `dz fmt`
//! lays it out, a block marked `error=DZ…` gives exactly that code, the manifest it shows
//! loads, and every command it lists exists (T-0064). A primer that drifts teaches the
//! language as it was.

use std::path::{Path, PathBuf};
use std::process::Command;

fn dz(args: &[&str], dir: &Path) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_dz")).args(args).current_dir(dir).output().unwrap();
    let mut text = String::from_utf8_lossy(&out.stdout).into_owned();
    text.push_str(&String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn primer() -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/primer.md");
    std::fs::read_to_string(path).unwrap().replace("\r\n", "\n")
}

/// The fenced blocks opening with ```` ```<language> ````, each with the rest of that line.
fn blocks(text: &str, language: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let Some(info) = line.strip_prefix("```") else { continue };
        let mut body = String::new();
        for inner in lines.by_ref() {
            if inner == "```" {
                break;
            }
            body.push_str(inner);
            body.push('\n');
        }
        let (name, rest) = info.split_once(' ').unwrap_or((info, ""));
        if name == language {
            found.push((rest.to_owned(), body));
        }
    }
    found
}

fn project(manifest: &str, main: &str) -> PathBuf {
    let dir = std::env::temp_dir().join("dz_primer");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
    std::fs::write(dir.join("src/main.dz"), main).unwrap();
    dir
}

fn codes(text: &str) -> Vec<String> {
    let mut found: Vec<String> = ["error[DZ", "warning[DZ"]
        .iter()
        .flat_map(|mark| text.match_indices(mark))
        .map(|(at, mark)| {
            let rest = &text[at + mark.len() - 2..];
            rest[..rest.find(']').unwrap()].to_owned()
        })
        .collect();
    found.sort();
    found.dedup();
    found
}

#[test]
fn every_program_in_the_primer_is_what_it_says() {
    let text = primer();
    let manifest = blocks(&text, "toml").remove(0).1;
    let programs = blocks(&text, "dz");
    assert!(programs.len() >= 12, "the primer's programs were not found: {}", programs.len());
    for (info, source) in programs {
        let dir = project(&manifest, &source);
        let (_, output) = dz(&["check", "."], &dir);
        let expected: Vec<String> =
            info.strip_prefix("error=").into_iter().map(Into::into).collect();
        assert_eq!(codes(&output), expected, "in the primer:\n{source}\n{output}");
        let (laid_out, output) = dz(&["fmt", "--check", "src/main.dz"], &dir);
        assert!(laid_out, "not as `dz fmt` writes it:\n{source}\n{output}");
    }
}

#[test]
fn every_command_the_primer_lists_exists() {
    let commands = blocks(&primer(), "text").remove(0).1;
    let (_, usage) = dz(&["--help"], &std::env::temp_dir());
    let listed: Vec<&str> =
        commands.split("dz ").skip(1).filter_map(|s| s.split_whitespace().next()).collect();
    assert!(listed.len() >= 6, "the primer's commands were not found: {listed:?}");
    for command in listed {
        let known = usage.contains(&format!("dz {command}"));
        assert!(known, "the primer says `dz {command}`:\n{usage}");
    }
}
