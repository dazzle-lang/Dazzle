---
id: T-1507
title: What a function gives to another thread is looked for in one body after another
milestone: M12
status: done
kind: feature
area: flow
filed: 2026-12-28
---

In a program with a `#[thread_local]` static and a `parallel` block, which of its parameters each function gives to another thread (T-0897) is found by a walk of each body that may give one, and each walk reads its body alone. They ran one after another before any body was checked, a fifth of what the main thread did in the ownership
phase of `examples/roguelike`. They are now shared out. Least of 9 of an edit's build, Windows, i5-13500: the phase from 223 to 209 ms.

## Where the code is

| What | Where |
|---|---|
| the walks | `ThreadReads::of` in `crates/dz_flow/src/thread_reads.rs` |
