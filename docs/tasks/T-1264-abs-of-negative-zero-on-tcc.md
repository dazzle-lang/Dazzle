---
id: T-1264
title: The abs of a negative zero is negative on the shipped TCC
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

Found by `tools/fuzz_std.py` (T-1260), through a text that was read wrong: `"-0e30".parse_f64()` was `0` on Windows with the shipped
TCC, and `-0.0` with every other compiler. TCC's own `<math.h>` has `fabs(x)` as `x < 0 ? -x : x`, and a negative zero is not below zero. So
`(-0.0).abs()` was `-0.0`: it prints as `-0`, and `1 / x.abs()` is minus infinity.

**Done** (2026-12-25). `fabs` and `fabsf` clear the sign's bit where TCC compiles on Windows, beside the `trunc` that T-0924 replaced for
the same header. The Cranelift backend uses its own instruction, as before.

A C library that `dz` builds with TCC and that calls `fabs` itself still has TCC's: `tools/release.py` would have to change the header it ships.

Tests: `tests/run/float_bits`; two of `tests/run/parse_numbers`.

## Where the code is

| What | Where |
|---|---|
| what replaces TCC's own mathematics | the top of `crates/dz_c/src/runtime/dz_rt.h` |
| TCC's | `lib/tcc/include/tcc/tcc_libm.h` in a build of TCC |
| the same names in the Cranelift backend | `OURS` in `crates/dz_clif/src/program.rs` |
