---
id: T-0649
title: A method that takes a position ends in _at
milestone: none
status: done
kind: feature
area: stdlib
---

`remove` had three contracts in `std`: `List::remove(i)` panicked on a missing position,
`HashMap::remove(&k)` and `SlotMap::remove(k)` give `none` on a missing key, and a set's
`remove(&v)` says whether it was there. `insert` had two: a list's takes a position, a map's
a key. The user found it inconsistent (2026-12-14, while settling T-0647 after the
r/Compilers review) and took the rule proposed there: "Yes, take _at".

## What was done (2026-12-14)

**A method that takes a position ends in `_at`** (r280, §14.4). `List`'s `insert`, `remove`,
`swap_remove` and `Extend::insert_slice` are `insert_at`, `remove_at`, `swap_remove_at` and
`insert_slice_at`; `String`'s `insert`, `insert_str` and `remove` are `insert_at`,
`insert_str_at` and `remove_at`. The maps' and sets' `insert` and `remove` keep their names,
and a set's `remove` still gives `bool`, "was it there" (T-0647's question 1; the user's call,
"Keep bool"). `remove_range(from, to)` and `swap(i, j)` keep theirs: no keyed method shares them.

An old name is the unknown method it now is, `DZ0520`, with a help that names the new one and
a certain fix, since the arguments are the same; the checker gives it only for `std`'s `List`
and `String`, so a program's own type with an `insert` is untouched (`renamed_positional` in
`check.rs`). Every call in the corpus was renamed by those fixes alone, through `dz check
--format=json`, so the error corpora kept their deliberate mistakes: 75 calls in 19 projects,
`examples/roguelike` most, plus three in tests that hold their programs inline.

| Where | |
|---|---|
| `crates/dz_project/src/std/collections/list.dz`, `extend.dz`, `slot_map.dz`; `text/string.dz`, `string_32.dz` | the renames, and `std`'s own calls |
| `crates/dz_check/src/check.rs`, `renamed_positional` and the unknown-method report beside `did_you_mean` | the fix |
| `crates/dz/tests/fix.rs`, `a_positional_methods_old_name_is_renamed_to_at` | `dz fix` renames every one and leaves a map's |
| `tests/errors/positional_method_needs_at.dz` | the refusal |
| `docs/spec/14-memory-and-allocators.md` §14.4, `06-value-semantics-ownership-copy.md` §6.7 | the rule, and the tables of `std`'s ties |
