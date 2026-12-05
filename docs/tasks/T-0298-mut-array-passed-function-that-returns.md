---
id: T-0298
title: &mut of an array passed to a function that returns a view of it is DZ0436
milestone: M19
status: open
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
