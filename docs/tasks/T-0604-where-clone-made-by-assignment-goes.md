---
id: T-0604
title: Where a clone made by assignment goes, and where a `parallel for` pass's values go
milestone: none
status: done
kind: design
area: memory
---

Two places where the spec is unclear about placement:

- §14.6: "a clone made by assignment is on the heap", written when it said copy. After D-0106,
  `names = other.names.clone()` into an existing local is not listed by `dz placements` at
  all, which sits uneasily with "a value assigned to a local lives where the local lives".
- §22.6: what a `parallel for` pass makes goes on the heap, and each worker's pool holds what
  it makes and keeps. §14.6 repeats both. Say which holds when.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

**A clone assigned to a local goes where the local lives** (the user's call). `kept =
other.clone()` was copied to the heap and not listed by `dz placements`; a copy assigned to a
local is now a site as one a `let` takes is, and placed by the same rules: in the local's
region, on the heap when it is assigned on every pass of a loop, where the caller keeps it
when the local is returned. §14.6 says so.

**A `parallel for` pass**, checked, and the spec now says which holds when (§22.6, §14.6):
what the pass makes in its own body is on the heap, even a list that dies with the pass;
what a function the pass calls makes is in that worker's own regions, as on any thread; what
a pass stores into a lent container is where that container lives, its shared region.
Whether a pass's own body should be placed like a function on the worker is the user's
question.

| Where | |
|---|---|
| `crates/dz_flow/src/placement.rs`, `copied_by_value` | a copy assigned to a local is a site |
| `crates/dz_flow/tests/placement.rs`, `the_region_check_follows_a_region_through_values` | `kept_inside` pins it |
| `docs/spec/14-memory-and-allocators.md`, §14.6; `docs/spec/22-*.md`, §22.6 | the rules |

Measured with `tools/bench_ab.py --instructions` (Linux, clang, `--release`): every program runs the same instructions, since none assigns a copy to an existing local; time, peak and faults within noise (`load_once` 2.7% faster and `expr` +0.8 MiB with equal instructions are run-to-run noise). `bench_pins.py`: every row within its pin. Not measured on Windows.
