---
id: D-0153
title: "A parallel block's results: a let per line, bound after the block"
status: decided
---

**Decided, 2026-12-06, by the user: spec §22.3.** Built in
[T-0267](../tasks/T-0267-parallel-block-hands-back-its-calls.md). D-0118 left results out of the block's
first step; this is how they come back.

**A line may be a `let` of a call.** The name is a local of the block around, from the line
after `parallel { … }` on:

```dz
parallel {
    let mesh = build_mesh(&chunk)
    let path = find_path(&grid, start, goal)
    log_frame(&stats)
}
draw(&mesh, &path)
```

Not chosen: the block as an expression whose value is a tuple of its calls' results, Rust's
`rayon::join`. The user's reason: with positions, a call added later can be left out of the
`let` that takes the tuple apart, and a `bool` read from one place may be another call's. A
name written beside its call cannot drift from it.

**The rules.**

| | |
|---|---|
| **One call's result in another** | Refused, DZ0324: every call starts before any has finished, so a name is bound only after the block |
| **Crossing back** | A result is made on the thread that ran its call and read on this one, so its type is `Send` (DZ0599) |
| **Where it is built** | On the heap, as anything a call in `parallel` makes (§22.6) |
| **A view** | A call that returns `-> &T in a` is tied as its signature says, as after a plain call |
| **A fallible call** | Its `let` takes an `or` clause, as anywhere (DZ0510). The clause runs after every call has finished, on the block's thread, in written order |
| **`or return`** | Allowed: the first failure in written order is passed on, and what the other lines made is dropped. The user's choice over refusing it as a first step |
| **Patterns** | `let (a, b) = f()` takes a tuple apart, as outside the block |
| **Under `defer`** | A deferred block binds nothing (DZ0597): it runs as its scope ends, after anything that could read a result |

The clauses run on the block's thread rather than on the worker, which the proposal had: a
fallback then needs nothing of §22.2, may touch the main thread, and runs in the order it was
written, which is what makes `or return`'s choice of failure the first line's.
