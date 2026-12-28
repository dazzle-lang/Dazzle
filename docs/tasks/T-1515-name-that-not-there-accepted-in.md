---
id: T-1515
title: A name that is not there is accepted in a base initialiser
milestone: M12
status: done
kind: bug
area: resolve
filed: 2026-12-28
---

`pub B(l: i32) : A(n) { … }`, where nothing is called `n`, passed `dz check`, and the build then failed with `DZ0801`, which says to report it. The walk that looks names up visited a constructor's parameters and its body, and
not what it gives its base; the checker leaves an unknown name to that walk. An import used there alone was not counted as used either. Found by `tools/fuzz_mutate.py`, seed 101029.

The same fuzzer's sister, `tools/fuzz_kills.py`, did not run what it found, for `dz build` takes no single file and it gave it one: each has a project of its own now.

## Where the code is

| What | Where |
|---|---|
| the walk | `function` in `crates/dz_resolve/src/walk.rs` |
| the check of the initialiser | `base_initialiser` in `crates/dz_check/src/check/function.rs` |
| the test | `tests/errors/base_initialiser_unknown_name.dz` |
