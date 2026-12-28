---
id: T-1497
title: A function with an empty body is accepted where it promises a value
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-28
---

Found on 2026-12-28 by `tools/fuzz_mutate.py`, in its first fifteen hundred programs: a line of a test taken out.
`fn text(n: i32) -> String {}`, or one with a comment alone in it, had no error, and a call stopped the program with
"reached code marked unreachable". The check of definite return (§6.4) let any body with no statement be, for a
trait's method and an `extern fn`, which have none.

**Done 2026-12-28.** It asks whether the function was written with a body.

| What | Where |
|---|---|
| The check | `Flow::body`, `crates/dz_flow/src/lib.rs` |
| Test | `tests/errors/empty_body_returns_nothing.dz` |
