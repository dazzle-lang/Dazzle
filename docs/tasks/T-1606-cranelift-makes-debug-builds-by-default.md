---
id: T-1606
title: Cranelift makes debug builds unless told otherwise
milestone: none
status: done
kind: feature
area: codegen
filed: 2026-12-31
---

[D-0285](../decisions/D-0285-cranelift-makes-debug-builds.md), the user's. Part of
[T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md).

`dz build`, `dz run` and `dz dev` without `--backend` are made by Cranelift where `clif::suits` says so, and through C otherwise. Both put the program in
`build/c/bin/`, under one lock and with one record of the files that go with it. The C libraries are compiled there too, in
`build/c/obj/`, so `dz fetch`, `dz check` and a build by either backend share them.

One that Cranelift refuses is analysed again for C. So an edit to such a program costs the analysis twice, and a build with nothing
changed costs nothing more, as `build/clif/refused.txt` says to look at C's stamp first. Under `dz dev` the choice stays with C until it
is started again: code from the other backend starts the program again, which says that this is why.

## Where the code is

| What | Where |
|---|---|
| The choice | `build_by` in `crates/dz/src/main.rs`, `suits` in `clif.rs` |
| From a refusal to C | `cmd` and `Refusals` in `crates/dz/src/clif.rs` |
| One place for the program | `Backend::place` in `crates/dz/src/cbuild.rs` |
| The tests | `crates/dz/tests/default_backend.rs`; under `dz dev`, `code_cranelift_refuses_is_built_through_c` in `dev.rs` |
