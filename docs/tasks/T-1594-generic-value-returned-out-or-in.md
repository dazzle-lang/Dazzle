---
id: T-1594
title: A generic value taken out of an `or` is in memory its function gives back
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-30
---

```dz
fn whole<T: Make>() -> T? {
    return read<T>() or return none
}
```

What `read` gives was built in `whole`'s own region, which ends as `whole` does, so the caller had freed memory: safe code, and a crash. The same where the value is kept in a local first, given an
`or { e -> … }`, pushed into a list that is returned, or put in a tuple, and for a `Self` in a trait's default method. In 0.6.0 too. It was found by reading JSON into a generic `T?` (T-1564). A function that is not
generic was always right, and so was `or return` in a function that gives a plain `T`.

`tests/run/resource_cache` had it: what its loader makes is kept in an `Rc`, and was built in the loading function's region.

## What was done

A fallible call whose value owns no memory builds only its error (T-0617), and an error goes elsewhere than a value does. Whether a value owns memory was asked with `keeps_allocator`, which says that a
type parameter does not: the right answer about a *signature*, since every instance is called the same way, and the wrong one here. `builds_only_error` asks it for all three places, and a type with a
parameter or `Self` in it may own memory.

Such a value is built on the heap where the function gives back a `T?`, which takes no place to build in, and where the result goes otherwise.

## Where the code is

| What | Where |
|---|---|
| the one answer | `crates/dz_flow/src/placement.rs`, `builds_only_error` |
| who asks | `error_returned_at_once` and `error_fate` there; `crates/dz_flow/src/ties/body/exprs.rs`, the `or` |
| tests | `tests/run/generic_out_of_or`, `crates/dz_flow/tests/placement/stored.rs` |

## Measured

`tools/bench_ab.py` on Windows, clang: the C of all 16 programs is the same but for the names of folders and what `std` gained beside it (T-1564), so none of them has such a call. Three rows were marked slower and one
faster, each of the same code: noise. Not measured on Linux.
