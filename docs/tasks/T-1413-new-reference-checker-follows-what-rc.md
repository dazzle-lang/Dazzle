---
id: T-1413
title: The new reference checker follows what an Rc keeps: what a call, drop or comparison frees there
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

Stage 4 of T-1394, its first part. The new check now answers for the value an `Rc` or a `Weak` keeps (spec §14.5), and `tools/steps_compare.py` no longer sets the programs with one apart: its
`guards` column is gone.

## The rules

- **The value is one place, whichever handle leads to it** (`Root::Shared`), and a view got through a guard ends with the guard and with what ends there.
- **No signature says what a function frees through a handle of its own**, so it is worked out: each body's own ends at such places, and those of all it runs, a call, a `drop`, a `clone`, a `==`, a
  field's default. What cannot be known is taken as all it may be: a method of a trait on an open type is every impl's, a function value is every one of its type that is made, and the drop of an open
  type is every `drop`.
- **Two handles may be of one value** unless their types say not, or they have no birthplace in common (D-0164): written again here, as arrows between places, and not shared with today's check.
- **A guard that is not the last handle frees nothing when it is dropped**: it was got from another, and nothing that ran while it was there let one go.
- **A call may not end by a `kills` what it also looks at through a handle** (`DZ0420`), which only a body with a `kills` can do to what it views.
- **Writing over an `Rc` ends no view got through it**, wherever the `Rc` is.

Two things were wrong outside handles, and the column had hidden both:

- The key `@[..List<Q::Component>]` was one key, a tuple, so a call that ended one of the lists did not end the walk's view of it.
- A slice, or an iterator over one, was not seen to lead to what the elements own, so `wipe(xs.iter(), &mut xs)` with `kills xs[*]` was accepted, and read freed memory.
  `fuzz_closures`' `given_bad_iter_element_fn` showed it: it was about to go on the safe list, and the sanitizer's run of it ended in a heap-use-after-free.

## What today's check refuses and this one accepts

Each was run with AddressSanitizer twice, as it is and with every value on the heap (`fuzz_mix`'s `asan` and `heap`). **All ended clean, with the output they should have.**

| Programs | Why each is good | Runs |
|---|---|---|
| `ties`: seed 3 case 25, 4 case 35, 11 case 31, 14 case 15, 19 case 3, 22 case 26, 23 case 37 | the loop holds an element of one type's list, and the other's changes | 14, clean |
| `closures`: 420 of `rc_tuple_*` and `rc_nested_*` | a closure puts another `Rc` in a tuple's part or a field's field, and the guard keeps the value | 28 (14 programs of 30 cases, twice), clean, the output compared |
| `closures`: `rc_lent_tuple_if_let`, `rc_lent_tuple_or` | the same through a reference in a tuple | 4, clean |
| `closures`: `given_good_each_reads_closure`, `given_good_kept_across_reads_closure`, each alone | the closure only reads | 4, clean |

Today's check **accepts** a `TypeMap` put in another's place that drops a value whose `drop` frees, through a `Weak`, what a view is of: a heap-use-after-free in both runs (T-1431). It is the
`by_a_drop_not_named` of `tests/steps/rc_value_freed_by_what_runs.dz`.

## Where the code is

| What | Where |
|---|---|
| what a body, a drop or a value runs, and does to what handles keep | `crates/dz_flow/src/steps/ties/program.rs`, `Program::does`, `Run` |
| the value's place, the guard, what a call ends there | `crates/dz_flow/src/steps/ties/handles.rs` |
| birthplaces | `crates/dz_flow/src/steps/ties/births.rs` |
| a pack's keys | `crates/dz_flow/src/steps/ties/callee.rs`, `keys_of_pack`, `keys_in` |
| whether writing over a place lets anything go | `crates/dz_flow/src/steps/ties/state.rs`, `Walk::lets_go` |
| tests | `tests/steps/rc_value_freed_by_what_runs.dz`, `good_rc_value_left_as_it_is.dz`, `walk_over_lists_of_two_types.dz`, `good_walk_over_lists_of_two_types.dz`, `slice_whose_element_is_written_over.dz` |
