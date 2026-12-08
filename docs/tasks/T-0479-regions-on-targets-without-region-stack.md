---
id: T-0479
title: Regions on targets without a region stack
milestone: M22
status: open
kind: feature
area: memory
---

D-0156 (2) proposes that targets without 64 bits of address space or without virtual
memory (the web's 32-bit `usize`, M18; boards, M17) take regions' chunks from the heap, as
0.4 did. The mechanism exists: a thread whose reservation fails does exactly that
(`ScopePool::has_stack`, T-0476). What is left is that such a target cannot even compile the
stack's code: `SCOPE_STACK` is 16 GiB, which does not fit a 32-bit `usize`, and a target
with no virtual memory has no `pages_reserve` to call.

**Wait for the user's answer to D-0156 (2) before building**, since it is open; the
recommended answer is the heap's chunks, and this task is written for it. Then:

- Under `#if` on the target's pointer width (or whatever `#if` can test: see spec §16 and
  how `TRACK_MEMORY` is spelled), `has_stack` is `false` without calling `pages_reserve`,
  and the stack's constants are defined only where they fit.
- The pages natives are not declared where the target has none; `dz_c`'s runtime already
  splits Windows from POSIX, and a freestanding target would add its own branch.
- A test that builds for a 32-bit target, if CI has one (the web target, M18, when it
  exists); until then, the capped-address-space test (`regions_run_without_their_stack`)
  is what holds the heap's path.

## Where the code is

| What | Where |
|---|---|
| `has_stack`, the stack's constants | `crates/dz_project/src/std/memory/scope_pool.dz` |
| `grow` choosing the stack or the heap's chunks; `release` giving them back | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The pages natives | `crates/dz_c/src/runtime.rs`, `crates/dz_project/src/std/memory/checking.dz` |
| The decision | `docs/decisions/D-0156-where-region-memory-comes-from.md` |
