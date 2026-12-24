---
id: T-0989
title: Self in a function of no type gives no error
milestone: M22
status: done
kind: bug
area: types
filed: 2026-12-23
---

`let x: Self = 1` in a plain function, and `Self` in its signature, a constant or a closure there, gave no
error: the type was one nothing is known of. The build then stopped in the C backend (`DZ0801`). Found by
the agent that built `#for` (T-0029).

**Done** (2026-12-23): `DZ0301`, "there is no `Self` here", once for each. Test:
`tests/errors/self_outside_a_type.dz`.

## Where the code is

| What | Where |
|---|---|
| where `Self` names something, and the error | `in_a_type` and `self_type`, `crates/dz_resolve/src/walk.rs` |
