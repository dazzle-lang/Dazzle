---
id: T-0351
title: C is the default backend; `--backend cpp` keeps C++ until T-0342
milestone: none
status: done
kind: feature
area: driver
---

**What it is.** The first step of leaving C++ (D-0145), the user's call on 2026-12-04: `dz
build`, `dz run`, `dz test` and `dz bench` go through C unless told otherwise, so the editor's
Run and F5, which run `dz run` and `dz build`, do too. The C++ backend stays, behind `--backend
cpp`, until T-0342 removes it; `dz cpp` still writes C++.

**Decided.**

- `--backend` given wins. Without it, `--cxx` naming a C++ compiler asks for C++ as plainly as
  `--backend cpp` does, so a command written for the C++ build keeps meaning it. `DZ_CXX` and
  the manifest's `[build] cxx` do not: CI sets `DZ_CXX` for the whole job.
- The tests that pin the C++ backend's own behaviour (`build/cpp`, its stamps, its reuse, the
  C++ compilers' precedence) name `--backend cpp`; T-0342 moves or removes them. The examples
  build the way a user builds them, through C, and the feature matrix runs through C.
- The C build's `#line`s name `std`'s sources in the cache (`shared::c_std_sources`) and a
  project's by absolute path, as the C++ build's do, so a debugger steps into `List::push`.
  `dazzle.natvis` shows the C backend's `dz_str` as text; its other types are a struct per
  element type, which natvis cannot match.

**Found on the way.** The feature matrix had only ever run through C++. Through C, `return r.n`
from a function owning `r` read the field after `r`'s drop ran (`held_past_drops`).

## Where the code is

| What | Where |
|---|---|
| Choosing the backend | `crates/dz/src/main.rs`, `backend_is_c`, `build_args`, `cmd_harness` |
| `std`'s sources for the debugger | `crates/dz/src/shared.rs`, `c_std_sources`; applied in `cbuild::build` |
| The return value read before the drops | `crates/dz_c/src/lower.rs`, `held_past_drops` |
| The editor's Run and F5 | `editors/vscode/extension.js`, `runProject`, `buildForDebugging` (unchanged: they run `dz`) |
| Tests pinned to C++ | `crates/dz/tests/run.rs`, `incremental.rs`, `reuse.rs` |
