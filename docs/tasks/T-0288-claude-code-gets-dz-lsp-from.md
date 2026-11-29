---
id: T-0288
title: Claude Code gets dz lsp from a project dz new --agent makes
milestone: M20
status: done
kind: feature
area: llm-tooling
where: `crates/dz/src/agent.rs`
---

**Done, 2026-11-28**: `dz new --agent` and `dz agent init` make the skill's folder a Claude
Code plugin, `.claude/skills/dazzle/.claude-plugin/plugin.json` and `.lsp.json`, whose
language server is `dz lsp`. The agent gets definitions, references, hover and symbols from
its `LSP` tool, and each edit's errors without asking. It needs `dz` on `PATH` and the
folder's trust dialog accepted.

Checked with Claude Code 2.1.316 against a stand-in for its API, with no `ENABLE_LSP_TOOL`
set: definition, references, hover, document symbols, and a `DZ0501` delivered after an
edit. The documents do not say a project skill folder may carry a language server, so a
later release could change it. Its `LSP` tool has no rename: that is `dz rename` (T-0063).
