---
id: T-0606
title: Diagnostics coloured through a pipe when CLICOLOR_FORCE asks, for the website's captures
milestone: M9
status: done
kind: feature
area: tooling
---

The website shows `dz check`'s errors as a terminal shows them, from output its
`scripts/capture.mjs` records through a pipe. Since 2026-12-05 (`816b15c7`), `dz` colours only
a terminal, as it should, so every error recorded since then was plain text, among them the
home page's `DZ0413`. The script set `TERM`, which no longer did anything.

`dz` now reads two variables, by their common conventions: `CLICOLOR_FORCE` (set, and not `0`)
colours through a pipe, as ANSI codes even on a Windows console; `NO_COLOR` turns colour off and
wins over it. With neither, a terminal is coloured and a pipe is not, as before. The website's
capture script sets `CLICOLOR_FORCE`.

## Where the code is

| Where | |
|---|---|
| `crates/dz_diag/src/lib.rs` | `emit_to_stderr`: the colour choice |
| `crates/dz/tests/fix.rs` | `piped_diagnostics_are_coloured_only_when_forced` |
| website `scripts/capture.mjs` | sets `CLICOLOR_FORCE` when it records |
