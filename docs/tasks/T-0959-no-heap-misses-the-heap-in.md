---
id: T-0959
title: `#[no_heap]` misses the heap in code called implicitly
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A13: **medium**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

Its cause may be A2's, in the no-heap check.

## Where the code is

| What | Where |
|---|---|
| what a body runs with no call written | `crates/dz_flow/src/implicit.rs`, which T-0943 reads too |
| each as a call of the body | `crates/dz_flow/src/no_heap.rs`, `implicit`, `method_of`, `clones`, `drops` |
| a parameter's default | the same file, `Facts::defaults`, `Summary::defaults`, and `left_out` in `edge_effect` |

**Done** (2026-12-23): `#[no_heap]` counted the defaults of a literal and the `drop` of a local
bound by `let`. It now counts a loop's iterator, the `clone` of what an array, a tuple or a struct
holds, a field's default a constructor leaves, a parameter's default at each call that leaves the
argument out, and the `drop` of a parameter, of what an assignment replaces and of a result nothing
takes, from the one list of where values die (`drop_points.rs`).

A parameter's default is the caller's to run, so a call that gives the argument is not refused. A
default that is an allocator is left out, as placement passes its own there.
