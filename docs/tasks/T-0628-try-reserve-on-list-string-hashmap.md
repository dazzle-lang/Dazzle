---
id: T-0628
title: try_alloc goes; try_reserve is not built
milestone: none
status: dropped
kind: feature
area: std
---

**First settled (2026-12-13), then dropped below:** §9.8's `try_alloc(n)` goes. No program holds an
allocator (§14.1) and `std` gives none a raw `free`, so the pointer it returned could never
be freed. In its place, as Rust's `Vec::try_reserve`, a container's
`try_reserve(n) !-> void`: room for at least `n` more elements, or an `Error` and the
container as it was. `reserve(n)` panics when memory runs out, as a push does; after a
successful `try_reserve(n)`, the next `n` pushes allocate nothing. For a memory budget, or
streaming that can go without one asset.

**Dropped (2026-12-13, the user):** no `try_reserve`. No allocator can fail without
panicking (`Heap` through `c_malloc`, the arenas through the pages, slots and chunks
natives), so it needed a fallible path through all four and the runtime, a change to where
memory goes, for a case few programs meet: on Linux, which promises memory before it has it,
the failure comes at a write and no check sees it; on Windows a game near its commit limit is
not saved by one asset; and a size read from outside is checked by ordinary code. `try_alloc`
is gone from §9.8, which says running out of memory is a panic, from a `push` too (r277).
Built when a program needs to survive it.

| Where | |
|---|---|
| `crates/dz_project/src/std/` | `List`, `String`, `HashMap`, their `reserve` |
| `docs/spec/09-errors-and-absence.md`, §9.8 | allocation failure |
