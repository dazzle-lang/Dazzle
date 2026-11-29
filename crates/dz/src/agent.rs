//! The files that tell an agent how to write Dazzle, added to a project only when asked
//! (T-0064): `dz new --agent`, and `dz agent init` for a project there already is.

use std::path::Path;

/// The primer, built into `dz` so a project's copy says what this compiler does.
const PRIMER: &str = include_str!("../../../docs/primer.md");

/// Claude Code reads `CLAUDE.md` and not `AGENTS.md`, so it takes the primer from there.
const CLAUDE: &str = "@AGENTS.md\n";

const SKILL: &str = "\
---
name: dazzle
description: Use when writing, building, testing or fixing Dazzle code (.dz files, dazzle.toml).
---

Read `AGENTS.md` at the project's root first: Dazzle is close enough to C++ and Rust to
mislead you.

| To find out | Run |
|---|---|
| whether the code is right | `dz check --format=json` |
| what a diagnostic code means | `dz explain DZ0401` |
| what a section an error cites says | `dz doc §6.7` |
| how something is done in Dazzle | `dz doc search <words>` |
| what a working program looks like | `dz examples`, `dz examples show <name>` |
| what the compiler can fix by itself | `dz fix --dry-run`, then `dz fix` |
| whether it works | `dz test`, `dz run` |
| how it should be laid out | `dz fmt <file.dz>` |
| what a macro expands to | `dz expand <file.dz>` |
| where memory is placed | `dz placements --format=json` |

After changing code: `dz check`, fix every error and warning, `dz test`, then `dz fmt`.
";

/// The files and what goes in them, by path from the project's root.
const FILES: [(&str, &str); 3] =
    [("AGENTS.md", PRIMER), ("CLAUDE.md", CLAUDE), (".claude/skills/dazzle/SKILL.md", SKILL)];

/// Write each file that is not already there. What it wrote, and what it left alone.
pub fn add(project: &Path) -> std::io::Result<(Vec<&'static str>, Vec<&'static str>)> {
    let (mut written, mut kept) = (Vec::new(), Vec::new());
    for (name, text) in FILES {
        let path = project.join(name);
        if path.exists() {
            kept.push(name);
            continue;
        }
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(path, text)?;
        written.push(name);
    }
    Ok((written, kept))
}

/// Whether `dir` is inside the Dazzle compiler's own checkout, whose `CLAUDE.md` an agent
/// working there would load as well: notes on writing the compiler, not on writing Dazzle.
pub fn inside_the_compiler(dir: &Path) -> bool {
    let absolute = std::fs::canonicalize(dir).unwrap_or_else(|_| dir.to_path_buf());
    absolute.ancestors().any(|a| a.join("crates/dz_check/Cargo.toml").is_file())
}
