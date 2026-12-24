---
id: T-0992
title: An iterator a for walks is never dropped
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

A `for` over an iterator of the program's own takes it (spec §10.4), and never dropped it: an
iterator that held a list leaked it, and one whose `drop` closes a file never closed it. Found by
`--track-memory` on the tests of T-0943, in every release. `std`'s iterators own nothing.

## Where the code is

| What | Where |
|---|---|
| the iterator's C local, its drop, a `parallel for`'s parts | `crates/dz_c/src/lower.rs`, `for_loop`, `Head::Part` |
| that a loop drops what it took, for `Rc` writes and `#[no_heap]` | `crates/dz_flow/src/drop_points.rs`, `walked` |
| that a view of it ends with the loop | `crates/dz_flow/src/ties/held.rs`, `used_where_made` |

**Done** (2026-12-24). The loop drops it once as it ends, by `break` and `return` too, and each part
of a `parallel for` is dropped by the thread that ran it. Since the drop now runs, a view into the
iterator kept past the loop is refused (`DZ0413`), as is one its `drop` writes under an `Rc`, and a
`drop` that allocates counts in `#[no_heap]`. Tests: `tests/run/owned_iterators`,
`tests/errors/owned_iterator_ends.dz`.
