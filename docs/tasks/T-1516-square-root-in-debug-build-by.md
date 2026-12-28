---
id: T-1516
title: A square root in a debug build by GCC on Windows is off by a bit
milestone: M12
status: done
kind: bug
area: backend
filed: 2026-12-28
---

MinGW's `sqrt` works in the 64 bits of the old floating-point unit and rounds again to 53: of 20 million numbers taken at random, 4872 roots were off by their last bit. GCC writes the processor's own instruction from `-O1`, so a debug
build and a release one of the same program differed. Found by `tools/fuzz_std.py`, seed 122834, by the root of the largest `f64`. clang, `cl` and the bundled TCC were right, and so is GCC now.

## Where the code is

| What | Where |
|---|---|
| `dz_gcc_sqrt` | the top of `crates/dz_c/src/runtime/dz_rt.h` |
| the test | `tests/run/square_roots` |
