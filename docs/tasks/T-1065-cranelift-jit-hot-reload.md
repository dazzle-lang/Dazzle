---
id: T-1065
title: Cranelift JIT: a rebuilt function swapped into a running program
milestone: none
status: done
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

`cranelift-jit` puts the same functions into memory. A question of design for the user before any
code: what a reload keeps (statics, regions, threads), what it refuses (a struct whose fields
changed), and how a program asks for it. The runtime as a DLL is what a host and a reloaded module
would share.

The design is settled (D-0282), and `dz dev` does it with the C backend (T-1580): this is the same swap with Cranelift's code, for a faster rebuild.

## What was built

`dz dev --backend cranelift`, on Windows, in a `dz` that has the backend. The program's library is linked from
Cranelift's object where the C backend links it from C's, and the rest of `dz dev` is the same: the base, the host and what the runtime
does with new code. It is not in memory without a link, as `cranelift-jit` would have it: the swap is of a library, for the
unwinding, the C libraries and a debugger's sake, and TCC links one in some 20 ms.

- The runtime's header is read with `DZ_SWAP`, and the object begins at `dz_hot_code_here`, which it marks as exported.
- `rt.c`, which has a thread's own statics, is each library's own.
- An object that is the same as the last is not written again, so nothing is linked for it.

On Windows, bundled TCC, the middle of 8 reloads, two runs of each:

| Modules | TCC | Cranelift |
|---|---|---|
| 1 | 170 ms | 130 ms |
| 10 | 210, 220 ms | 150, 170 ms |
| 50 | 370 ms | 330, 340 ms |

What it runs is faster, the best of 3 runs of debug builds of `tests/bench_programs`, in ms:

| | TCC | Cranelift |
|---|---|---|
| astar | 2871 | 1476 |
| json | 1618 | 829 |
| nbody | 893 | 303 |
| raytrace | 14421 | 3556 |
| words | 1856 | 932 |
| frame | 3937 | 1889 |

All of `crates/dz/tests/dev.rs` runs with it too, as `dev_cranelift.rs`, in a `dz` with the feature.

## Where the code is

| What | Where |
|---|---|
| The link of the library | `swapped` in `crates/dz/src/clif.rs`, `link` in `hot.rs` |
| What the object begins at and exports | `HOT_ROOT` in `crates/dz_clif/src/emit.rs` |
| Which folder `dz dev` looks in | `Session::of` in `crates/dz/src/dev.rs` |
