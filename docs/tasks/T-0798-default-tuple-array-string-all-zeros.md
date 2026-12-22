---
id: T-0798
title: The default of a tuple, and of an array of `String`, is all zeros
milestone: M5
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-15](../audit-2026-12-22.md#aud-15): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

- `crates/dz_c/src/glue.rs`: `default_built`, `default_parts`, `default_ctor`
- `crates/dz_check/src/check.rs`: `default_built`, which writes out a tuple's parts

**Done** (2026-12-22, r315): every part of a value at its default is built as `let x: T` is. The audit's
list, and three it did not have: a field of a type parameter, a union's payload, and a constructor
whose parameters all have defaults. `tests/run/defaults_in_parts` has each. The main-thread
rule sees the constructors that run now (`tests/errors/main_thread_default_in_parts.dz`);
`#[no_heap]` never followed a default, which is T-0896.

**Measured** (Linux, clang, not on Windows): `tools/bench_ab.py` over the suite, with T-0790 in the same
tree. Every bench program compiles to the same instructions as before, peak and faults are the same, and
the rows that moved (`ecs_frames kept alone` 5%, on a second run another by 4%) are noise.
