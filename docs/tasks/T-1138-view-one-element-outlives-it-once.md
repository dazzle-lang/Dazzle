---
id: T-1138
title: A view of one element outlives it once the elements change places
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Safe code, accepted, that reads freed memory, found while T-1121 was tested:

```dz
let v = xss[0][..]
xss.swap(0, 1)
xss[1] = List<i32>()
println!("{}", v[0])
```

`v` was said to be into `xss[0]`, which an assignment to `xss[1]` leaves alone. After the swap the list it views is `xss[1]`.

## What moves elements

`swap`, `reverse`, `sort`, `sort_by` and `insert_at` of a `List`, and `push_front` of a `Deque`: they free nothing, so their clause is `kills self@items` and a view of what an element owns outlives the call (D-0095). Any function of the program's that calls one says the same clause. `remove_at`, `swap_remove_at`, `remove_range`, `retain`, `append` (of the list emptied), `pop_front` and `HashMap`'s all say `kills self[*]` too, which ends every such view, so they were right already. `replace` of one element ends views of it.

An index also said the wrong element with nothing moved, in slices, and one hole was beside it:

- `let s = &mut xss[1..]`, then `s[0] = …`, was a write to `xss[0]`. A slice kept no note of where it starts;
- a write through a slice of a `List`, `let s = &mut xss[..]`, then `s[0] = …`, ended no view got by `xss[0]`, at any index: a list's storage and its elements are two spellings of one place, and the write was filed under the first.

## Built

- A call that kills a container's storage makes every known index into it any index, for the views there are. One got after the call has its index again.
- `push`, `extend`, `append`, `resize`, `shrink_to_fit` and `reserve` of a `List`, and `push_back` and `reserve` of a `Deque`, add at the end or nothing, and leave the indices known. No clause says that of a method, so the compiler lists them (`keeps_order`). A function of the program's that only pushes is taken to move: `add(&mut xs)` between `let v = xs[0].name.as_str()` and `xs[1] = …` ends `v`, where it did not. Get the view again after the write.
- A slice that may not start at the first element says so, and an index into it is any element of the whole.
- An element written through a slice of a `List` is the list's element.

`tests/flow/elements_change_places.dz` holds each way tried, `tests/run/elements_change_places` what stays valid, and `tools/fuzz_mix.py` writes the shape.

## Where the code is

| What | Where |
|---|---|
| forgetting the indices | `Place::forget_order` in `crates/dz_flow/src/ties.rs`, `Analysis::forget_order` in `ties/body/kills.rs` |
| the methods that keep the order | `keeps_order` in `ties/body/kills.rs` |
| where a slice starts | `Origin::shifted` in `ties/body.rs`, set in `SliceRange` (`body/exprs.rs`) and `invoke` (`body/calls.rs`) |
| an element by index | `index_origins_at` in `ties/body/elements.rs` |
