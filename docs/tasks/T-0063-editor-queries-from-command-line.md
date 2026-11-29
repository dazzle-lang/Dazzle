---
id: T-0063
title: Editor queries from the command line
milestone: M20
status: done
kind: feature
area: llm-tooling
where: `crates/dz/src/query.rs`, `crates/dz/src/project.rs`; the answers are `crates/dz_lsp/src/ide.rs`'s
---

**Done, 2026-11-28**, asked by name as well as by place: `dz query <target>` (what it is and
where it is declared), `dz query references <target>` (each use and the function it is in),
`dz query outline <file>`, and `dz rename <target> <new>` (`--dry-run`). A target is
`hit`, `Player::hit`, `file:line:column` or `file:line:name`. A rename is analysed before
anything is written and refused when it would add errors. `members <Type>` is `dz api`.
Not covered: comments, and `#if` branches the build leaves out, which no analysis reads.

**Editor queries from the command line.** `dz query hover <file>:<line>:<col>`,
`dz query definition …`, `dz query members <Type>`. `dz_lsp/src/ide.rs` already answers
these from an `Analysis` and an offset with no protocol, so the CLI is a thin wrapper —
and an agent without an LSP client can ask "what type is this, what can I call on it".

**Added for 0.3 (M20), 2026-11-18:** `dz query references <file>:<line>:<col>` and
`dz rename <file>:<line>:<col> <new>` (with `--dry-run`), over `ide.rs`'s `references` and
`rename`, which the LSP already serves. An agent has text search and replace of its own;
what `dz` adds is the semantic version, which finds a name by what it resolves to, not by
how it is spelled. Plain text by default, `--format=json` for a tool.
