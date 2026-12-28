---
id: T-1456
title: Each loop around another doubles the time its body is checked
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-28
---

Found on 2026-12-28 by timing `dz check` on programs of one construct inside itself, up to 20 deep. A loop's
body is walked twice, so that a move in one pass is found by the next, and a loop in it four times: 20
loops took 2.1 s, and each one more twice that. Every other construct tried took no longer deep than
shallow.

**Done 2026-12-28.** A walk that reports nothing and ends with the moves it began with, which is every loop
that moves nothing out, is the second pass too. 20 loops are checked in under a millisecond.

| What | Where |
|---|---|
| The two walks | `Flow::loop_body`, `crates/dz_flow/src/lib.rs` |
| Test | `tests/run/nested_deep` |
