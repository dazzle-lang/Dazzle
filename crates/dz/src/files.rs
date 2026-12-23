//! What goes with a program (spec §3.1, T-0716): the files and folders `[build] files` names,
//! copied beside a desktop program at the same relative paths, so the folder it is in is the
//! whole program, ready to be zipped, and the program, which starts there, finds them. A page
//! carries them in its package instead (`cbuild`'s `--preload-file`).
//!
//! Only what changed is copied: a copy is taken to be current when its length and its time
//! are the source's, which the copy is given. What an earlier copy put there and the project
//! no longer has is taken away, and nothing else: what the program writes beside itself, a
//! save, stays.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Copy what `entries`, relative to `from`, name into `bin_dir`, beside `exe`, and take away
/// what the last copy, recorded in `record`, put there and is no longer named.
pub fn carry(
    from: &Path,
    entries: &[String],
    bin_dir: &Path,
    exe: &Path,
    record: &Path,
) -> Result<(), String> {
    let mut wanted: BTreeMap<PathBuf, PathBuf> = BTreeMap::new();
    for entry in entries {
        walk(&from.join(entry), Path::new(entry), &mut wanted)?;
    }
    // A file of the project's in the program's place, or the folder that holds it, would be
    // overwritten by the next build, or overwrite it.
    if let Some(name) = exe.file_name() {
        if wanted.keys().any(|rel| rel.iter().next() == Some(name)) {
            return Err(format!(
                "`{}` in `[build] files` would be copied where the program itself is built, \
                 `{}`: rename the file or folder, or the module",
                name.to_string_lossy(),
                exe.display()
            ));
        }
    }
    let before = std::fs::read_to_string(record).unwrap_or_default();
    for old in before.lines().map(PathBuf::from) {
        if wanted.contains_key(&old) || old.is_absolute() || old.as_os_str().is_empty() {
            continue;
        }
        let gone = bin_dir.join(&old);
        if gone.is_file() {
            let _ = std::fs::remove_file(&gone);
        }
        // The folders it was in, once they are empty, as far as `bin_dir`.
        let mut dir = old.parent();
        while let Some(d) = dir.filter(|d| !d.as_os_str().is_empty()) {
            if std::fs::remove_dir(bin_dir.join(d)).is_err() {
                break;
            }
            dir = d.parent();
        }
    }
    for (rel, src) in &wanted {
        let dest = bin_dir.join(rel);
        let meta =
            std::fs::metadata(src).map_err(|e| format!("cannot read {}: {e}", src.display()))?;
        if let Ok(had) = std::fs::metadata(&dest) {
            if had.is_file()
                && had.len() == meta.len()
                && had.modified().ok().is_some_and(|t| meta.modified().ok() == Some(t))
            {
                continue;
            }
            if had.is_dir() {
                let _ = std::fs::remove_dir_all(&dest);
            }
        }
        if let Some(parent) = dest.parent() {
            // A file where a folder now goes is the project's old shape: it gives way.
            let mut up = Some(parent);
            while let Some(p) = up.filter(|p| p.starts_with(bin_dir) && *p != bin_dir) {
                if p.is_file() {
                    let _ = std::fs::remove_file(p);
                }
                up = p.parent();
            }
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("cannot make {}: {e}", parent.display()))?;
        }
        // A copy of a read-only file is read-only, and is not written over (T-0869).
        if let Some(had) = std::fs::metadata(&dest).ok().filter(|m| m.permissions().readonly()) {
            let mut open = had.permissions();
            #[allow(clippy::permissions_set_readonly_false)]
            open.set_readonly(false);
            let _ = std::fs::set_permissions(&dest, open);
        }
        std::fs::copy(src, &dest)
            .map_err(|e| format!("cannot copy {} to {}: {e}", src.display(), dest.display()))?;
        if let Ok(t) = meta.modified() {
            if let Ok(f) = std::fs::File::options().write(true).open(&dest) {
                let _ = f.set_modified(t);
            }
        }
    }
    let mut text = String::new();
    for rel in wanted.keys() {
        // `/` on every system, so a record reads the same wherever it was written.
        text.push_str(&rel.to_string_lossy().replace('\\', "/"));
        text.push('\n');
    }
    if text != before {
        if let Some(parent) = record.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let _ = std::fs::write(record, text);
    }
    Ok(())
}

/// Every file at or under `path`, by its path relative to the project, `rel`.
fn walk(path: &Path, rel: &Path, out: &mut BTreeMap<PathBuf, PathBuf>) -> Result<(), String> {
    let meta =
        std::fs::metadata(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    if meta.is_file() {
        out.insert(rel.to_path_buf(), path.to_path_buf());
        return Ok(());
    }
    if !meta.is_dir() {
        return Ok(());
    }
    let read =
        std::fs::read_dir(path).map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    for item in read.flatten() {
        let name = item.file_name();
        walk(&path.join(&name), &rel.join(&name), out)?;
    }
    Ok(())
}
