---
id: T-0479
title: Regions on targets without a region stack
milestone: M22
status: open
kind: feature
area: memory
---

D-0156 (2), decided 2026-12-08: a 32-bit target with virtual memory (a handheld running
Linux, as the RG35XX does; the web's 32-bit `usize`, M18) keeps the region stack, smaller;
only a target with no virtual memory (boards, M17) takes regions' chunks from the heap from
the start, as 0.4 did. Today neither can even compile the stack's code: `SCOPE_STACK` is 16
GiB and the slots 8 of 1 GiB, which do not fit a 32-bit `usize`, and a target with no
virtual memory has no `pages_reserve` to call.

What to build:

- **The sizes by pointer width,** under `#if` on it (see spec §16 and how `TRACK_MEMORY`
  is spelled for what `#if` can test). On 32 bits a process has about 3 GiB of address
  space, shared with its heap, its libraries and every thread: a stack of a few hundred MiB
  a thread (256 MiB is a starting point: `json`, the largest benchmark, reached 152 MiB) and
  fewer, smaller slots (say 4 of 64 MiB), each measured, not taken from here. A stack that
  fills falls back to heap chunks (T-0478, `ScopePool::holds`), so a small one is safe; an
  array past its slot already moves into its region's chunks. Check that the 64-bit
  constants still compile where they are not used, or define them only where they fit.
- **No virtual memory:** `has_stack` is `false` without calling `pages_reserve`, and the
  pages natives are not declared; `dz_c`'s runtime already splits Windows from POSIX, and a
  freestanding target adds its own branch.
- **Tests:** a 32-bit build of the run corpus if CI can make one (`-m32` on Linux with gcc
  or clang and the 32-bit libc, which checks the 32-bit stack end to end: every program's
  output, and `region_stack`'s rules at the small sizes); until there is one, the
  capped-address-space test (`regions_run_without_their_stack`) holds the heap's path.
- Update `docs/memory.md`'s "Targets without a stack" and D-0156's sizes once measured.

## Where the code is

| What | Where |
|---|---|
| `has_stack`, the stack's constants | `crates/dz_project/src/std/memory/scope_pool.dz` |
| `grow` choosing the stack or the heap's chunks; `release` giving them back | `crates/dz_project/src/std/memory/scope_arena.dz` |
| The pages natives | `crates/dz_c/src/runtime.rs`, `crates/dz_project/src/std/memory/checking.dz` |
| The decision | `docs/decisions/D-0156-where-region-memory-comes-from.md` |
