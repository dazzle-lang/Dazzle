---
id: T-0320
title: Show what a body kills where its kills clause promises more
milestone: M9
status: open
kind: feature
area: editor
---

Left from [D-0135](../decisions/D-0135-how-exact-kills-clause-must-be.md) (r174), which made a
`kills` clause the most a function may kill rather than exactly what it kills.

## Where the code is

| Piece | Where |
|---|---|
| The clause hint today: only where no clause is written, read off `DZ0415`'s fix | `clause_hints` in `crates/dz_lsp/src/ide.rs` |
| What a body really kills | `BodyAnalysis::actual` in `crates/dz_flow/src/ties/body.rs`, filled at the end of `analyse` |
| What the driver keeps of flow: diagnostics and placements only | `Analysis` in `crates/dz_driver/src/lib.rs` |

**What it is.** A clause may now say more than its body kills, `kills world` over a body that
only pushes to `world.log`. A reader of the signature learns what may die, not what does. The
editor could show the exact clause beside a wider one, as it shows the clause a body needs
where none is written, so a reader can see both.

**Why it matters.** D-0091's reason for exactness was in part that the editor's hint stays
truthful; this is what keeps that once a clause may be a promise.

**What it would take.** Flow returns only diagnostics, so the exact clause per body has to
reach `Analysis` (a map from body to the clause `report` would write), then `clause_hints`
shows it where the written clause covers more. A clause wider than the body is no error and
must not become a warning: a wide `pub` clause is meant.
