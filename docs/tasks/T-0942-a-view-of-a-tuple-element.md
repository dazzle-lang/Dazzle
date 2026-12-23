---
id: T-0942
title: A view of a tuple element that is not in a local tuple outlives its owner
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

From the audit of 2026-12-23, A1 and A10: **critical**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

A10, valid moves and assignments of such an element refused, has the same cause.

## Where the code is

| What | Where |
|---|---|
| a tuple's part as a place | `crates/dz_flow/src/ties.rs`, `part_of`; `canonicalize` reads it |
| what a part's value is and views | `crates/dz_flow/src/ties/body.rs`, `tuple_part` and `kept_at` |
| whether a place owns memory, and what it is reached through | the same file, `owns_memory`, `viewed_through`, `ends_viewed` |
| a method's slice result, `[*]` | the same file, `logical_result` |

**Done** (2026-12-23): a part, `h.t.0`, is a place wherever its tuple is: in a struct's field, an
element, an optional, a box, behind a reference. Only a local tuple's were, so a view of any other
part was tied to nothing, and a move or an assignment of one was refused (A10). A clause has no way
to write a part, so in a signature a kill in one is a kill of the tuple whole, as before.

Found with it: a map's `get_mut` of an array (`HashMap<i32, [1]String>`) gave a view of the
entries that replacing the element did not end. Its result is in `[*]` as any other is.

And the same hole for a value in no place at all: an element of an array made where it is indexed,
`[s.as_str(), "c"][0]`, of a slice of one, or of a view struct's field, was tied to nothing, and so
was what `for &x in` an array of views refers to. The first three read freed memory under ASan. The code is
the `Index`, `SliceRange` and `Deref` arms, `field`, `temporary_holding` and `stands_for_views`.

`gen_nest.py` is `crates/dz_driver/tests/nested_views.rs`: 993 programs, each a view into a nest
of two types, refused after what it is in ends and accepted before.
