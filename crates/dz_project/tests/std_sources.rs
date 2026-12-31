//! The standard library is compiled into `dz` from a list written by hand (spec §14.4). A
//! file added under `src/std` and not listed would silently not exist, so the list is held to
//! the directory.

use std::path::{Path, PathBuf};

fn walk(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap().flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk(&path, out);
        } else if path.extension().is_some_and(|e| e == "dz") {
            out.push(path);
        }
    }
}

#[test]
fn every_std_file_is_listed_and_every_listed_file_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    let mut on_disk: Vec<String> = Vec::new();
    let mut files = Vec::new();
    walk(&root, &mut files);
    for f in files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        on_disk.push(format!("<std>/{rel}"));
    }
    on_disk.sort();
    let mut listed: Vec<String> =
        dz_project::STD_SOURCES.iter().map(|(p, _)| (*p).to_owned()).collect();
    listed.sort();
    assert_eq!(listed, on_disk, "STD_SOURCES and src/std disagree");
}

#[test]
fn each_listed_file_holds_its_own_text() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("src/std");
    for (pseudo, text) in dz_project::STD_SOURCES {
        let rel = pseudo.strip_prefix("<std>/").unwrap();
        let on_disk = std::fs::read_to_string(root.join(rel)).unwrap().replace("\r\n", "\n");
        assert_eq!(
            text.replace("\r\n", "\n"),
            on_disk,
            "{pseudo} is listed with another file's text"
        );
    }
}

/// A build is without a part of `std` that the program does not name (T-1614), so nothing of `std`
/// outside it may name it either.
#[test]
fn every_submodule_is_a_part_that_only_its_users_name() {
    for (pseudo, text) in dz_project::STD_SOURCES {
        let part = dz_project::std_part(pseudo);
        assert!(!pseudo.starts_with("<std>/modules/") || part.is_some(), "{pseudo} is in no part");
        let code: String =
            text.lines().map(|l| l.split("//").next().unwrap_or("")).collect::<Vec<_>>().join("\n");
        for (name, words, _) in dz_project::STD_PARTS {
            let needs = dz_project::STD_PARTS
                .iter()
                .any(|(p, _, needs)| Some(*p) == part && (p == name || needs.contains(name)));
            let path = format!("{name}::");
            let named =
                code.contains(&path) || *name == "data" && words.iter().any(|w| code.contains(w));
            assert!(needs || !named, "{pseudo} names something of `{name}`");
        }
    }
}

/// The editor shows it where the function is used, and `std` is where a name is met first (T-0892).
#[test]
fn every_public_function_says_what_it_does() {
    let mut bare = Vec::new();
    for (pseudo, text) in dz_project::STD_SOURCES {
        let lines: Vec<&str> = text.lines().map(str::trim).collect();
        for (i, line) in lines.iter().enumerate() {
            let Some(rest) = line.strip_prefix("pub ") else { continue };
            let rest = rest.strip_prefix("unsafe ").unwrap_or(rest);
            // `pub List(…)`: a constructor.
            let word = rest.chars().take_while(|c| c.is_alphanumeric() || *c == '_').count();
            let constructor =
                rest.starts_with(|c: char| c.is_ascii_uppercase()) && rest[word..].starts_with('(');
            if !rest.starts_with("fn ") && !constructor {
                continue;
            }
            let above = lines[..i].iter().rev().find(|l| !l.starts_with("#["));
            if !above.is_some_and(|l| l.starts_with("///")) {
                bare.push(format!("{pseudo}:{}: {line}", i + 1));
            }
        }
    }
    assert!(bare.is_empty(), "with no doc comment:\n{}", bare.join("\n"));
}
