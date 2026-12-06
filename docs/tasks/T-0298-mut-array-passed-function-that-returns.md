---
id: T-0298
title: &mut of an array passed to a function that returns a view of it is DZ0436
milestone: M19
status: done
kind: deferral
area: checker
---

**A false refusal**, found on 2026-11-29. With `Evens` a view struct over a `&mut []i32` and
`fn evens(slice: &mut []i32) -> Evens in slice`:

```dz
let mut xs = [1, 2, 4, 5]
let mut found = evens(&mut xs)     // DZ0436: aggregate view bindings are not modeled yet
```

Binding the slice first is accepted:

```dz
let mut whole = xs[..]
let mut found = evens(&mut whole)
```

It fails closed, so it is a limitation and not a hole. The message names "aggregate view
bindings", which says nothing of the array's conversion to a slice in the argument.

## Where the code is

Still refused as above on 2026-12-05.

| Piece | Location |
|---|---|
| The refusal, "aggregate view bindings are not modeled yet" | `bind_views` in `crates/dz_flow/src/ties/body.rs` |

**Done 2026-12-06.** The checker gives a call `&mut xs` of an array as the array itself, typed
`[4]i32`, and a slice parameter is bound by what its argument views, which for an array is
nothing: `evens`'s result was in nothing, and the binding refused. An array argument for a
slice parameter now views the array (`arrays_as_slices` in `crates/dz_flow/src/ties/body.rs`),
so the result is in `xs`. `tests/run/parallel_for` passes the array with no slice bound first;
`tests/errors/array_as_slice_view_escapes.dz` (DZ0413) returns such a view of a local.
