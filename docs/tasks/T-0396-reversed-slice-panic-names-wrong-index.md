---
id: T-0396
title: A reversed slice's panic names the wrong index, and some kills are reported twice
milestone: M5
status: done
kind: bug
area: diagnostics
---

**Needs no input.** Found 2026-12-05 by the language probe.

- `arr[3..1]` on a 5-element array panics "index 3 is out of bounds for length 1": it
  should say the range's start is past its end, `3..1`.
- Invariant 6, one diagnostic per mistake: a `for` loop over a killed iterator reports at
  the loop and again in its body, and `n.name` and `n.hits` read in one statement after one
  kill report twice at one site.

## What was done (2026-12-10)

- `arr[3..1]` panics "range 3..1 starts past its end" (`dz_panic_range`); `dz_check_range`
  had passed the range's ends to the bounds panic, which called the end a length.
  `tests/run/hazards_slices` pins the line exactly.
- One kill is reported once for each tie it ends, at the first use, as Rust reports a
  borrow once (`read` in `crates/dz_flow/src/ties/body.rs`): `t` read twice after the push
  that freed its text, a loop's element and the loop's next pass, a split and the pieces
  read through it. A drop that reads a dead view is still reported apart, since there the
  mistake does something (`edit_guard_after_its_doc_moved`). Five corpus files had pinned
  the second report; each lost exactly that (checked against the old compiler's output).
- `n.name` and `n.hits` reported twice was T-0395's `Rc`, which now accepts the program.

## Where the code is

| What | Where |
|---|---|
| The range check | `dz_check_range` in `crates/dz_c/src/runtime.rs` |
| DZ0413's reports | `crates/dz_flow/src/ties/report.rs` |

**Done when** the panic names the reversed range, and each case reports once
(`tests/run/hazards_slices`' last line pinned exactly again).
| Reported once per kill and tie | `read` and `drop_reads` (`dropping`), `crates/dz_flow/src/ties/body.rs` |

