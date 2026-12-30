//! A source file on its own: whether a project has it, and how a manifest names it (spec §3.1,
//! D-0234).

use std::path::{Path, PathBuf};

use dz_diag::Diagnostics;
use dz_span::SourceMap;

use crate::toml::{self, Value};
use crate::{as_str, glob_entries, pattern_in};

/// `path` spelt one way, whatever folder it was named from and through whatever link.
pub fn one_spelling(path: &Path) -> PathBuf {
    crate::absolute(path)
}

/// The folder of the project whose `sources` name `file`, asking each `dazzle.toml` in its folder
/// and above. A folder is no answer by itself: a file beside a project's own that its manifest
/// does not list is in no project (spec §3). A manifest whose `sources` cannot be read may name
/// it, so it counts as one that does.
pub fn project_with_source(file: &Path) -> Option<PathBuf> {
    let file = one_spelling(file);
    let has = |folder: &Path| {
        let manifest = folder.join("dazzle.toml");
        manifest.is_file() && names(&manifest, folder, &file).unwrap_or(true)
    };
    file.ancestors().skip(1).find(|d| has(d)).map(Path::to_owned)
}

/// Whether `manifest`, in `folder`, lists `file`. `None` when what it lists cannot be read.
fn names(manifest: &Path, folder: &Path, file: &Path) -> Option<bool> {
    let text = std::fs::read_to_string(manifest).ok()?;
    let mut map = SourceMap::new();
    let mut diags = Diagnostics::new();
    let id = map.add(manifest.to_owned(), text.clone());
    let doc = toml::parse(id, &text, &mut diags);
    if diags.has_errors() {
        return None;
    }
    let module = doc.table("module")?;
    let patterns = |key: &str| match module.get(key) {
        Some(Value::Array(items, _)) => {
            Some(items.iter().filter_map(as_str).map(|p| pattern_in(folder, p)).collect::<Vec<_>>())
        }
        _ => None,
    };
    let excluded = patterns("exclude").unwrap_or_default();
    let excluded: Vec<_> = excluded.iter().filter_map(|p| glob::Pattern::new(p).ok()).collect();
    for pattern in patterns("sources")? {
        let found = glob_entries(&pattern).ok()?;
        let mut kept = found.iter().filter(|p| !excluded.iter().any(|e| e.matches_path(p)));
        if kept.any(|p| p.file_name() == file.file_name() && one_spelling(p) == file) {
            return Some(true);
        }
    }
    Some(false)
}

/// `file`, an absolute path, as an entry of `sources` in quotes: the pattern that matches it and
/// nothing else, whatever `*` and `[` its name has. `None` when it is not UTF-8, which no manifest
/// can say.
pub fn source_entry(file: &Path) -> Option<String> {
    let path = file.to_str()?;
    let path = if cfg!(windows) { path.replace('\\', "/") } else { path.to_owned() };
    Some(format!("\"{}\"", glob::Pattern::escape(&path).replace('"', "\\\"")))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dz_lone_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("src/old")).unwrap();
        for file in ["src/main.dz", "src/old/was.dz", "try.dz"] {
            std::fs::write(dir.join(file), "on start() {}\n").unwrap();
        }
        one_spelling(&dir)
    }

    #[test]
    fn a_project_has_the_files_its_sources_name() {
        let dir = scratch("sources");
        let of = |file: &str| project_with_source(&dir.join(file));
        assert_eq!(of("src/main.dz"), None, "no manifest yet");
        let manifest =
            "[module]\nname = \"a\"\nsources = [\"src/**/*.dz\"]\nexclude = [\"src/old/**\"]\n";
        std::fs::write(dir.join("dazzle.toml"), manifest).unwrap();
        assert_eq!(of("src/main.dz"), Some(dir.clone()));
        assert_eq!(of("src/old/was.dz"), None, "excluded");
        assert_eq!(of("try.dz"), None, "beside it, and not listed");
        std::fs::write(dir.join("dazzle.toml"), "[module\n").unwrap();
        assert_eq!(of("try.dz"), Some(dir.clone()), "what it lists cannot be read");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_entry_matches_one_file() {
        assert_eq!(source_entry(Path::new("/a/b[1]*.dz")).unwrap(), "\"/a/b[[]1[]][*].dz\"");
        assert_eq!(source_entry(Path::new("/a/say \"x\".dz")).unwrap(), "\"/a/say \\\"x\\\".dz\"");
    }
}
