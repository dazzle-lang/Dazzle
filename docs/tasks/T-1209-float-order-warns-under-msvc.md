---
id: T-1209
title: A generic's `cmp` of floats warns under MSVC
milestone: M21
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-09). `a.cmp(b)` in a `T: Ord` body, or `std`'s `Reverse`, given
an `f64` was `dz_float_cmp(…)`, an `int32_t`, returned as an `Ordering`, an `int8_t`: MSVC's C4244 at `/W4`,
which CI's `/WX` refuses (invariant 7).

**Done** (2026-12-24). The call is cast to the `Ordering` it is.

## Where the code is

| What | Where |
|---|---|
| a float's `cmp` | `crates/dz_c/src/lower/coerce.rs`, `dz_float_cmp` |

Test: `tests/run/float_order_in_a_generic`, which CI's msvc row builds with `/W4 /WX`.
