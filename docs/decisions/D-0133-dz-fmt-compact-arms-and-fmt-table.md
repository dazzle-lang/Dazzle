---
id: D-0133
title: "`dz fmt` keeps a short arm on one line, breaks long arrays, and reads `[fmt]`"
status: decided
---

**Decided, 2026-11-30: spec §17.3 and §3.1.** The user's call, from the roguelike
([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)): of compact defaults with a
`[fmt]` table, a `[fmt]` table with today's layout, or compact defaults with no options, the
user chose the first. Not a language change: no program's meaning changes, so no §21 row.

**The question.** Every `switch` arm took three lines, so a table from a number to a variant
was three lines a row: the roguelike's save code had 250 lines of `case 3 {` / `Kind::Orc` /
`}`. Arrays never broke, so eight `Point`s were one line of 280 columns (T-0308 row 8). And
nothing could be configured.

**Decided.**

- **A short arm stays on its `case` line**: `case 0 { Kind::Rat }`, `default { none }`, when
  its body is one value — a literal, a name, a variant, a struct literal, a field, or an
  operator or cast of those — with no comment inside, and the line fits. An arm that calls
  something or returns keeps its lines, so what has an effect, or leaves, stands alone.
- **An array past the width breaks one element to a line**, as a struct literal already did.
- **`[fmt]` in `dazzle.toml`** says `max_width` (40 to 400, default 100) and `compact_arms`
  (default `true`). Nothing else is configurable: every project reads alike, and the
  defaults are what nearly everyone writes. `dz fmt` reads the nearest `dazzle.toml` above a
  file, and so does the editor's formatting; a wrong key or value is a manifest error.

**Not chosen.** `compact_literals`, offered with the choice, would have switched nothing:
a struct literal that fits was already one line.

**What it changed.** Every example was formatted again: 17 files, 362 lines fewer.
