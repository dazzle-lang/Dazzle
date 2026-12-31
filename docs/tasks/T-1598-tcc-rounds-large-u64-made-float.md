---
id: T-1598
title: TCC rounds a large u64 made a float twice on Windows
milestone: none
status: done
kind: bug
area: codegen
filed: 2026-12-31
---

On Windows, with the shipped TCC, a `u64` or a `usize` of 2^63 or more could be made the `f64` or the `f32` beside the nearest one:

```
let n: u64 = 9223372036854776833
println!("{}", (n as f64).to_bits())    // 4890909195324358656, and 4890909195324358657 everywhere else
```

TCC takes such a number as negative and adds 2^64 to it in a `long double`, which on Windows is a `double`, so it is rounded once as it is made and
once as it is added to. GCC, clang, MSVC and the Cranelift backend were right.

**Done** (2026-12-31). There, one of 2^63 or more is halved, the bit that falls off kept in the last one, made a float and doubled, which rounds once. For
every other compiler the C is the plain cast it was, by a macro. A literal is still TCC's to convert, which it does right.

Found by `tools/fuzz_constants.py`, seed 500203. Ten integer types to both float types, 1800 values, are now right on TCC, GCC, clang, MSVC and Cranelift.

Test: `tests/run/unsigned_as_float`, which `the_bundled_tcc_builds_every_c_program` runs with TCC.

## Where the code is

| What | Where |
|---|---|
| The conversion | `dz_u2f_f64` and `dz_u2f_f32` in `crates/dz_c/src/runtime/dz_rt.h` |
| What asks for it | `cast` in `crates/dz_c/src/lower/operators.rs` |
