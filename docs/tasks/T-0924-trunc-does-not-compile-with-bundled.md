---
id: T-0924
title: trunc does not compile with the bundled TCC on Windows
milestone: M12
status: done
kind: bug
area: codegen
---

`x.trunc()` on an `f64` stopped the build with the TCC a Windows installation brings:
`tcc_libm.h:384: error: 'FE_TONEAREST' undeclared`. TCC's `math.h` defines `trunc` itself, by the
constants of `<fenv.h>`, and does not include that. No test called `trunc`. On an `f32` it built and
was wrong: that `truncf` goes through an integer, so a number past 2^63 and a NaN came out as
whatever the conversion gives. Found while testing T-0819.

**Done** (2026-12-23): the header every C file includes defines both for that compiler, by `floor`
and `ceil` (`dz_tcc_trunc`, `crates/dz_c/src/runtime.rs`). `tests/run/rounding`.
