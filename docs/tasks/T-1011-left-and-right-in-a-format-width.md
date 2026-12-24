---
id: T-1011
title: A format width that says left or right
milestone: none
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

GAME-20 of `docs/audit-game-2026-12-24.md`. `{:<8}` and `{:>8.2}` were refused. A width together with decimals,
`{:8.2}`, was there already, whatever the entry says.

## Where the code is

| What | Where |
|---|---|
| which specs are right | `crates/dz_check/src/check/format.rs`, `spec_fits`, `alignment_fits` |
| reading one | `crates/dz_project/src/std/core/formatter.dz`, `set_spec` |
| padding before what is written | there, `mark_start`, `pad_before` |

**Done** (2026-12-24), as D-0212 says, an open decision. Tests: `tests/run/format_align`,
`tests/errors/format_alignment.dz`.

**Not covered**: centring and another fill. A type's own `Format` that calls `set_spec` with a side of its own
in the middle of a placeholder with a width changes how that placeholder is padded, as it does a width.

**What it costs** (Windows, clang `--release`, CPU cycles of ten million `format!("{} {:6}|{}", i, i, "abc")`,
the least of 25 runs each): 1187 to 1231 million, about 4 cycles for each `format!`. The same program against
itself moved by 6 million.
