---
id: T-1506
title: Bodies are type-checked one after another, on one thread
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-28
---

With ownership, placement and instantiation shared out (T-1458, T-1501) and the C made faster (T-1505), type checking was half of what the main thread did alone in analysis. Four fifths of it is bodies, each checked against signatures that are all known by then, and what
one makes is its own: its tree, its diagnostics and the `T?`s written in it. That is what let the editor keep one body and check another (T-0023), and it is what lets several threads each check some.

The last pass now puts each function's body in a list, with what was in scope there, and checks everything else. The list is shared out, and what each body made is put where the pass had come to it, so the bodies and the diagnostics are in the order they were.

One thing is between bodies: a constant whose value needs itself is said once, at its first use (T-1283). A program with one has its bodies checked in order on one thread.

An edit of one line in `examples/roguelike` (10,000 lines) and its debug build with the TCC that comes with `dz`, least of 7, Windows, i5-13500:

| Phase | before | now |
|---|---|---|
| type check | 138 ms | 52 |
| the whole build | 978 | 868 |

What `dz check --format=json` says of 1,292 programs, 788 of them refused, and the C written for the 451 projects of `tests/run` and `tests/bench_programs`, debug and release, are the same as before it, byte for byte.

Tried and left out: keeping the answers asked of the types while the bodies are checked, as later phases do. It made no difference to the time.

## Where the code is

| What | Where |
|---|---|
| the list, the threads and where what they made goes | `crates/dz_check/src/bodies.rs` |
| the types the threads read together | `crates/dz_check/src/shared.rs` |
| the four passes, bodies the last | `check_layer` in `crates/dz_check/src/lib.rs` |
| one body | `function_body` in `crates/dz_check/src/check/decls.rs` |
| the threads | `on_each_with` in `crates/dz_span/src/share.rs`, which was `dz_flow`'s |
