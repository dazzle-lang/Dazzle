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
| a type's or a function's signature: `std`, a dependency, a C header | `dz api <name>`, `dz api search <words>` |
| where a name is declared, and what it is | `dz query <name>`, `dz query <file>:<line>:<name>` |
| every use of it, and which function each is in | `dz query references <name>` |
| where the project touches files, other programs, threads, the time, randomness, C code | `dz query uses` |
| what it uses of a library, and where | `dz query uses <library>` |
| whether the code is right | `dz check --format=json` |
| what a diagnostic code means | `dz explain DZ0401` |
| what a section an error cites says | `dz doc §6.7` |
| how something is done in Dazzle | `dz doc search <words>` |
| what a working program looks like | `dz examples`, `dz examples show <name>` |
| what the compiler can fix by itself | `dz fix --dry-run`, then `dz fix` |
| whether it works | `dz test --format=json` (exit 1: did not build, 2: a test failed), `dz run` |
| the C and C++ libraries built ahead, a CMake one taking minutes (start it in the background) | `dz fetch` |
| how it should be laid out | `dz fmt` (the project), `dz fmt <file.dz>` |
| what a macro expands to | `dz expand <file.dz>` |
| where memory is placed | `dz placements --format=json`; `--heap` for only what is on the heap or in a shared region |

Do not guess a name or its arguments: ask `dz api`. To rename something, use
`dz rename <name> <new>` (`--dry-run` lists the places), which changes what means that name
and nothing else spelled like it.

The `LSP` tool, when you have it, answers definitions, references, hover and symbols in
`.dz` files.

After changing code: `dz check`, fix every error and warning, `dz test`, then `dz fmt`.
";

/// The skill's folder is also a Claude Code plugin, `dazzle@skills-dir`, whose only part
/// is the language server: definitions, references and hover for the agent, and each edit's
/// errors without asking. It loads once the folder's trust dialog has been accepted, and
/// needs `dz` on `PATH`.
const PLUGIN: &str = "\
{
  \"name\": \"dazzle\",
  \"version\": \"0.1.0\",
  \"description\": \"Dazzle: the skill, and dz lsp as the language server for .dz files\"
}
";

const LSP: &str = "\
{
  \"dazzle\": {
    \"command\": \"dz\",
    \"args\": [\"lsp\"],
    \"extensionToLanguage\": { \".dz\": \"dazzle\" }
  }
}
";

/// The files and what goes in them, by path from the project's root.
const FILES: [(&str, &str); 5] = [
    ("AGENTS.md", PRIMER),
    ("CLAUDE.md", CLAUDE),
    (".claude/skills/dazzle/SKILL.md", SKILL),
    (".claude/skills/dazzle/.claude-plugin/plugin.json", PLUGIN),
    (".claude/skills/dazzle/.lsp.json", LSP),
];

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
