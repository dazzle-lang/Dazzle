---
id: T-0648
title: A List, HashMap or Mat4 given a bad position panics at the caller's line
milestone: none
status: done
kind: bug
area: stdlib
---

`xs.remove(9)` on a three-element list panicked with `at <std>/collections/list.dz:153`, not
the line that removed: `List::remove` took no `loc`. T-0576 (r262) fixed this for `b[i]`;
these were left. Found on 2026-12-14 while T-0647 surveyed which `std` methods panic; the
user's call the same day, keeping D-0100's two forms and adding the location.

## What was done (2026-12-14)

Every `std` method that panics on a position it was given takes `loc: SourceLocation =
#location` and hands it to its `panic!`: `List`'s `remove`, `swap_remove`, `remove_range`,
`swap` (through `list_swap_out_of_bounds`) and `Extend::insert_slice`; `HashMap`'s `key_at`,
`value_at` and `value_at_mut` (through `checked_full`); `SlotMap::key_at`, which now checks
its index itself rather than through its own list's `[i]`; `Mat4::row`. `List::insert`
already took `loc` but did not pass it to its panic. §14.4 says so, r279 (a program's own
`Extend` implementation adds the parameter). The doc comments of `HashMap`'s slot
accessors said `null` where the answer is `none`; fixed with them.

`a_bad_position_panics_at_the_callers_line` (`crates/dz/tests/run.rs`) runs each one on line
4 of its own program and checks the message names `src/main.dz:4`.

Not measured with `bench_ab`: the location is a constant's address (r265) and only the
panic reads it, but `insert_slice` is on `String::push_str`'s path. Not measured on Windows.

| Where | |
|---|---|
| `crates/dz_project/src/std/collections/list.dz` | `insert`, `remove`, `remove_range`, `swap_remove`, `swap`, `list_swap_out_of_bounds` |
| `crates/dz_project/src/std/collections/extend.dz` | `Extend::insert_slice` |
| `crates/dz_project/src/std/collections/hash_map.dz` | `key_at`, `value_at`, `value_at_mut`, `checked_full` |
| `crates/dz_project/src/std/collections/slot_map.dz` | `key_at` |
| `crates/dz_project/src/std/math/mat4.dz` | `row` |
| `docs/spec/14-memory-and-allocators.md` §14.4 | the rule |
| `crates/dz/tests/run.rs` | `a_bad_position_panics_at_the_callers_line` |
