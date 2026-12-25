---
id: T-1188
title: `spans` cut a length that does not fit its C type
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-15). `int sum8(const int *xs, int8_t n)` with `spans = ["sum8(xs, n)"]` and a slice of 200 was given
-56, which C may take for a huge length: an access violation from safe code. With a `uint8_t`, 300 became 44, and the rest was
dropped with no word. An `int` and a slice over 2^31 were the same.

## Where the code is

| What | Where |
|---|---|
| the pointer and the length of a slice | `crates/dz_c/src/lower/calls.rs`, `span_parts`, for a C call and a C++ wrapper |
| the check | `crates/dz_c/src/runtime/dz_rt.h`, `dz_span_len`; `runtime/start.c`, `dz_panic_span` |

**Done** (2026-12-25). It panics, as an index out of range does, at the call. A length in a type as wide as `isize` is not checked,
as no slice in memory is longer. `spans` on a function of a C++ header, which no wrapper passed ("whose C++ declaration has a type no
wrapper passes yet"), works too.

Tests: `tests/run/c_members.rs`, `a_slice_too_long_for_its_c_length_panics`; `tests/run/c_members`, `lengths`.
