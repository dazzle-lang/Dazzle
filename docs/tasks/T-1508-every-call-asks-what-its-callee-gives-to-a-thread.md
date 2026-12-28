---
id: T-1508
title: Every call in a program with threads walks what it calls for what goes to another thread
milestone: M12
status: done
kind: feature
area: flow
filed: 2026-12-28
---

In a program with a `#[thread_local]` static and a `parallel` block, the check over simple instructions asks of each call whether what it is given may go to another thread (`DZ0441`), and to answer it walked the body called, and each that one gives it to. On `examples/roguelike` that was
a quarter of the check of the bodies, on one thread: 1,400 samples of it, 26% in those walks. Bodies of 20 expressions took 46 ms, each being the first to ask of a large part of the program.

Something goes to another thread only in a `parallel`, in a `parallel for`, or by a call whose signature has a `lends`, which a body's tree says with no walk (`Lending::may_give`, T-0897). So a function that reaches no body with one, by what it runs, is answered at once, and nearly every one is. In a debug build each such answer is held
against the walk, which is how the tests hold that the two say the same. And a body walked for this is no longer lowered a second time.

Least of 7 of an edit's build, Windows, i5-13500: ownership from 207 to 162 ms.

## Where the code is

| What | Where |
|---|---|
| the question, the quick answer and the walk | `does_with`, `may_cross` and `found_with` in `crates/dz_flow/src/steps/ties/given.rs` |
| what may give something itself | `Lending::may_give` in `crates/dz_flow/src/thread_reads.rs` |
