---
id: T-0396
title: A reversed slice's panic names the wrong index, and some kills are reported twice
milestone: M5
status: open
kind: bug
area: diagnostics
---

**Needs no input.** Found 2026-12-05 by the language probe.

- `arr[3..1]` on a 5-element array panics "index 3 is out of bounds for length 1": it
  should say the range's start is past its end, `3..1`.
- Invariant 6, one diagnostic per mistake: a `for` loop over a killed iterator reports at
  the loop and again in its body, and `n.name` and `n.hits` read in one statement after one
  kill report twice at one site.

## Where the code is

| What | Where |
|---|---|
| The range check | `dz_check_range` in `crates/dz_c/src/runtime.rs` |
| DZ0413's reports | `crates/dz_flow/src/ties/report.rs` |

**Done when** the panic names the reversed range, and each case reports once
(`tests/run/hazards_slices`' last line pinned exactly again).
