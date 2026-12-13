---
id: T-0628
title: try_reserve on List, String and HashMap, in place of try_alloc
milestone: none
status: open
kind: feature
area: std
---

**Settled (2026-12-13, the user):** §9.8's `try_alloc(n)` goes. No program holds an
allocator (§14.1) and `std` gives none a raw `free`, so the pointer it returned could never
be freed. In its place, as Rust's `Vec::try_reserve`, a container's
`try_reserve(n) !-> void`: room for at least `n` more elements, or an `Error` and the
container as it was. `reserve(n)` panics when memory runs out, as a push does; after a
successful `try_reserve(n)`, the next `n` pushes allocate nothing. For a memory budget, or
streaming that can go without one asset.

**Done when** `List`, `String` and `HashMap` have it, a test makes it fail (a request past
what can be had) and the container is unchanged, §9.8 says so, and a §21 row.

| Where | |
|---|---|
| `crates/dz_project/src/std/` | `List`, `String`, `HashMap`, their `reserve` |
| `docs/spec/09-errors-and-absence.md`, §9.8 | allocation failure |
