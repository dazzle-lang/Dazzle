---
id: T-1505
title: Making the C asks the same things again and does alone what threads can share
milestone: M12
status: done
kind: feature
area: codegen
filed: 2026-12-28
---

After T-1458 and T-1501 the longest phase of an edit's build was making the C, on one thread. A profile of it with `examples/roguelike` (10,000 lines in one file) showed four things that are no part of it:

| What | Share of the phase | Now |
|---|---|---|
| which `Rc` handles each function may replace, worked out twice a build, body after body | 14% | each body's part on several threads |
| the guards a body's C leaves out, a walk of the body | 12% | on several threads, for all the functions asked for at a time |
| the words of each function's text, for which file needs it | 11% | on several threads |
| whether a type's drop runs only `std`'s code, gone through at each write | 10% | asked once a type |

And each file's path in a location asked the disk where the project's folder is, 150 times.

An edit of one line and its debug build with the TCC that comes with `dz`, least of 7, Windows, i5-13500:

| Phase | before T-1458 | after T-1458 and T-1501 | now |
|---|---|---|---|
| ownership and placement | 768 ms | 226 | 227 |
| emit C | 369 | 385 | 282 |
| build stamp | 107 | 114 | 84 |
| the whole build | 1,891 | 1,200 | 1,057 |

(The first column was measured apart, by 5 runs.) The C written is the same, byte for byte, for the 451 projects of `tests/run` and `tests/bench_programs`, debug and release.

What is left of the phase is lowering itself, spread over all of it. The largest thing one thread did alone was then the type check, T-1506.

## Where the code is

| What | Where |
|---|---|
| the threads | `on_each` in `crates/dz_span/src/share.rs`, used by `RcWrites::worked_out` and `dz_c` |
| the queue of functions | `lower` in `crates/dz_c/src/lib.rs`, `unguarded` in `crates/dz_c/src/lower.rs` |
| the types asked once | `drop_is_std_only` in `crates/dz_c/src/glue.rs` |
