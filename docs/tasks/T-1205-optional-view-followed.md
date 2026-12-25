---
id: T-1205
title: A view into an array given to a call is lost, and a `(&str)?` field of a view struct is `DZ0436`
milestone: M12
status: done
kind: bug
area: flow
filed: 2026-12-24
---

Found by two audits, 2026-12-24 (VS-13, WT-02), and while fixing them.

- **`str::from_utf8(b)` with `b` an array** was `DZ0436`, though a user's function of the same shape took it. The
  built-in's array was not counted as an array taken as a slice, so the text viewed nothing known.
- **`return str::from_utf8(b)` with `b` a local array compiled**, and the caller read freed memory. The same cause.
- **An array made in the call itself**, `p = first(make())` for a `fn first(xs: &[]i32) -> (&i32)? in xs@*`, was no
  place at all: `p` was read after the array's block had ended, and `return sure(make())` handed out a reference
  into a dead frame, all in safe code. AddressSanitizer: stack-use-after-scope.
- **A `(&str)?` field of a `view struct`** could be stored and not read: only a view that is always there was
  followed out of the field.

**Done** (2026-12-24). An array made where a call wants a slice has a local of its own in the walk, as a value a
method is called on has, and dies with its block; an `if` or a `switch` that only chooses between arrays makes none
(T-0769). The built-in's argument counts as any call's. An optional of a view
held in a view struct is a view of what the struct views.

## Where the code is

| What | Where |
|---|---|
| arrays taken as slices | `crates/dz_check/src/storage.rs`, `arrays_viewed`; `crates/dz_flow/src/ties/body.rs`, `sliced_args` |
| the temporaries given a local | `crates/dz_flow/src/ties/held.rs`, `used_where_made` |
| whether an `if` only says which array is meant, which the C asks too | `crates/dz_check/src/storage.rs`, `hands_on_places` |
| a call's array as what its result views | `crates/dz_flow/src/ties/body/calls.rs`, `arrays_as_slices` |
| a field read out of a view struct | `crates/dz_flow/src/ties/body/places.rs` |

Tests: `tests/run/optional_view_kept`, `tests/run/array_chosen_for_a_slice`; `tests/errors/optional_view_outlives`,
`tests/errors/array_made_for_a_slice_outlives`.
