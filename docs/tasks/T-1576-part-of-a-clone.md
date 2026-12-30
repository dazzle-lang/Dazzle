---
id: T-1576
title: A part read of a clone was taken out of what was cloned
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-29
---

`let b = a.clone().d` moved `d` out of `a`: `a` was refused after it (`DZ0401`, "was moved and cannot be used again"), and where it was not used again, `a.d = a.clone().d` or `t.clone().0`, its own `d` was
never dropped, so what it held leaked. In 0.6.0 too.

Found on 2026-12-29 by `tools/fuzz_place.py`, seed 9019, in the first run after it had learnt to take fields out of any expression.

## Why

A clone has no node of its own in the tree: `a.clone()` is the read of `a`, listed in `Body::clones`. The base of `a.clone().d` was therefore the local `a`, and what climbs from a part to its owner, in about forty places, came to
`a`. The pass that writes the moves gives such a clone a block of its own first, whose value nothing holds, so that no later phase can take one for the other.

## Where the code is

| What | Where |
|---|---|
| The block around a clone a part is read of | `part_from_clones` in `crates/dz_check/src/moves.rs` |
| The test | `tests/run/part_of_a_clone` |
