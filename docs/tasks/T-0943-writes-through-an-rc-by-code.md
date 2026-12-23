---
id: T-0943
title: Writes through an `Rc` by code called implicitly are not seen
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A2: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A `for`'s iterator methods, `sort`'s `cmp`, field defaults. In `parallel` they are data races.

## Where the code is

| What | Where |
|---|---|
| what a body runs with no call written | `crates/dz_flow/src/implicit.rs` |
| what that writes through an `Rc` | `crates/dz_flow/src/rc_writes.rs`, `of_expr`, `of_stmt`; a `std` body's, `std_ops` and `run_on` |
| where a body's views end by it | `crates/dz_flow/src/ties/body.rs`, `expr`, `stmt_writes`, `loop_body`, and the `For` arm for the `iter()` of a container |
| which `drop`s run | `crates/dz_flow/src/drop_points.rs` |

**Done** (2026-12-23): what a function writes through an `Rc` counted the calls written in it and
the `drop`s, and no other code lowering runs. It now counts a `for`'s `valid`, `get` and `advance`,
on every pass, the `iter()` of what it walks, each default (a literal's, a constructor's,
`let x: T`, what `resize` builds), and what a `std` body runs of the program's: the `cmp` of
`sort`, the `iter` of a trait's own `filter`. So a view into the value ends there, and two
branches of a `parallel` that write one value that way are `DZ0424`, a `parallel for` `DZ0430`.

Found with it: `parallel for _ in …`, with no name for the pass, was not looked at at all, so passes
that write one `Rc`'s value by a written call raced too. What is from outside such a loop is now
told by where its body's locals begin (`next_local`).

The list is one file, which `#[no_heap]` reads too (T-0959). A comparison is not in it: an
operator on a type with its own is a call in the tree, and nothing else runs one.
