---
id: T-1010
title: A float's bits and back, without unsafe
milestone: none
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

GAME-27 of `docs/audit-game-2026-12-24.md`. A binary file, a checksum over numbers and two runs compared bit by bit
each took a pointer cast in `unsafe`.

## Where the code is

| What | Where |
|---|---|
| `to_bits` and `from_bits` | `crates/dz_project/src/std/math/float_bits.dz` |

**Done** (2026-12-24): `x.to_bits()` and `f32::from_bits(n)`, the names the game asked for and Rust's. They are a
trait of their own, `FloatBits`, whose associated type is the integer: `Float` has none, and one there would
have to be named by every bound that uses it. Test: `tests/run/float_bits`, a generic use too.
