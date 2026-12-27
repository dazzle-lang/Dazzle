---
id: T-1405
title: A view written through a `&mut` from what converts to it went to the function's own reference
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-27
---

Found 2026-12-27 beside the new reference checker. In `fn c(s: &mut (&i32)?, x: &i32)`, `s = &x` is a write to the caller's optional. The C pointed `s` itself at `x`, so the caller's stayed `none`, with a warning from the C compiler and none from `dz`. With a slice, `s = &array` to a `&mut &[]i32`, the C
did not compile. Only what converts was wrong, a `&T` to a `(&T)?` and a `&` of an array to a slice: a value of the very type was written where it should be.

## Where the code is

- `crates/dz_c/src/lower/assign.rs`: `assign`, `converts`
- `tests/run/view_written_through_a_reference`
