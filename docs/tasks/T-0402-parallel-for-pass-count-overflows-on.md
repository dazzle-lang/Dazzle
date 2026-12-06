---
id: T-0402
title: parallel_for's pass count overflows on a range spanning its type
milestone: M19
status: done
kind: bug
area: codegen
---

**Needs no input.** Found 2026-12-05 by the agent that closed T-0387.

A `parallel_for` over a range computes its number of passes as `(size_t)(et - st)`, with
the subtraction in the element type. For an `i32` range from `i32::MIN` to `i32::MAX` that
subtraction overflows `int`, which is undefined behaviour in C; for `i64` it overflows
`int64_t`.

**The fix.** Subtract in the unsigned type of the same width, then widen:
`(size_t)((uint32_t)et - (uint32_t)st)` for 32 bits and narrower, `uint64_t` for 64. The
`+ 1` of an inclusive range from MIN to MAX of a 64-bit type does not fit `size_t` either:
such a loop is refused at run time with a panic, since no machine runs 2^64 passes.

## Where the code is

| What | Where |
|---|---|
| The count | `parallel_for` in `crates/dz_c/src/lower.rs`, the `count` for a range |
| A probe to extend | `tests/run/hazards_arith` (`ranges`), or a `parallel_for` fixture under `tests/run` |

**Done when** an `i32` range spanning the type runs its passes with UBSan clean.

**Done 2026-12-06.** The count subtracts the ends as `uint64_t`; an inclusive range over every
value of a 64-bit type panics before any pass (`dz_passes_inclusive` in the runtime). The
fixture is `tests/run/hazards_panic_parallel_range`, over `i64` rather than `i32`: a spanning
`i32` range is four billion passes, and the old count overflowed `int64_t` the same way. A pass
binding `_` had emitted its item as a statement with no effect, which compilers warn of; it is
cast to `void` now.
