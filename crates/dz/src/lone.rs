//! `dz run lone.dz` and `dz check lone.dz`: one file that is in no project, as a project of its
//! own (spec §3.1, D-0234).
//!
//! The project is a folder of the user's cache with nothing in it but a `dazzle.toml` that names
//! the file where it is, and the build. So every step after this one sees a project like any
//! other, and nothing is written beside the file. The folder is named for the file's path: two
//! files of one name have two, and a second run of one finds the first's build.

use std::path::{Path, PathBuf};

use crate::native::fnv1a;

/// How many such folders the cache keeps beyond those used in the last hour.
const KEEP: usize = 32;

/// The folder of the project `path` stands for, when it is a source file in no project. `None`
/// for anything else: a project, a file of one, which loading refuses by naming the project's
/// folder, or a path that is not there.
pub fn project_of(path: &str) -> Result<Option<PathBuf>, String> {
    let given = Path::new(path);
    if !given.extension().is_some_and(|e| e == "dz") || !given.is_file() {
        return Ok(None);
    }
    let file = dz_project::one_spelling(given);
    if dz_project::project_with_source(&file).is_some() {
        return Ok(None);
    }
    let cache = dz_project::user_cache_dir().ok_or_else(|| {
        format!(
            "there is no folder to build {path} in: `DZ_CACHE_DIR` names one, which is otherwise \
             the user's cache folder"
        )
    })?;
    let source = dz_project::source_entry(&file)
        .ok_or_else(|| format!("{path} is not a path a manifest can name: it is not UTF-8"))?;
    let name = module_name(&file);
    let key = format!("{name}-{:016x}", fnv1a(source.as_bytes()));
    let folder = crate::shared::lone_dir(&cache, &key, KEEP);
    let manifest = format!(
        "# Made by `dz` for one file, which is in no project (spec §3.1).\n\
         [module]\nname    = \"{name}\"\nsources = [{source}]\n\n\
         [dependencies]\nstd = {{ open = true }}\n\n[build]\noutput = \"executable\"\n"
    );
    // Written only when it is not there already: a build's stamp has its time.
    crate::shared::write(&folder.join("dazzle.toml"), manifest.as_bytes())
        .map_err(|e| format!("cannot write {}: {e}", folder.join("dazzle.toml").display()))?;
    Ok(Some(folder))
}

/// A module's name (spec §3.2) from the file's: `my-tool.dz` is `my_tool`. The program is named
/// for it too.
fn module_name(file: &Path) -> String {
    let stem = file.file_stem().unwrap_or_default().to_string_lossy();
    let mut name: String =
        stem.chars().map(|c| if c.is_alphanumeric() || c == '_' { c } else { '_' }).collect();
    if !name.chars().next().is_some_and(|c| c.is_alphabetic() || c == '_') {
        name.insert(0, '_');
    }
    if name == dz_project::STD_MODULE || dz_lex::keyword(&name).is_some() {
        name.push('_');
    }
    name
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_file_names_its_module() {
        for (file, name) in [
            ("lone.dz", "lone"),
            ("my-tool v2.dz", "my_tool_v2"),
            ("2048.dz", "_2048"),
            ("std.dz", "std_"),
            ("if.dz", "if_"),
            (".dz", "_dz"),
        ] {
            assert_eq!(module_name(Path::new(file)), name, "{file}");
        }
    }
}
