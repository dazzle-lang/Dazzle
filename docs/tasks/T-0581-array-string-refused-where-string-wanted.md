---
id: T-0581
title: An array of `String`s is refused where a `&[]String` is wanted
milestone: none
status: done
kind: bug
area: checker
---

```dz
fn count(xs: &[]String) -> usize {
    return xs.len()
}

fn count_t<T>(xs: &[]T) -> usize {
    return xs.len()
}

fn main() {
    let names = [String("ada"), String("bo")]
    println!("{}", count(&names))      // DZ0402: `[2]String` cannot be moved out of a reference
    println!("{}", count_t(&names))    // DZ0534: cannot infer `T`
}
```

The same calls with an array of `i32` or `f64` are accepted. Spec §5.3: `&[N]T` becomes `&[]T`.

## What was found (2026-12-12)

Looked at, not fixed. It is wider than `&`:

- **No node says an array is lent as a slice.** An array given where a slice is wanted stays
  the array in the HIR (`call count` over `local nums: [2]i32`), and the C lowering slices the
  place. `&nums` is `deref(ref(nums))`, typed `[2]i32`: `expr`'s rule that reads a `&T`
  where a `T` is wanted wraps it in a `Deref`, since a slice is assignable from the array
  inside the reference. A `deref` is a place too, so C copies nothing.
- **So the move passes see a move.** For plain data a read is a copy and nothing is said. For
  `[2]String`, `count(names)` moves `names` (DZ0401 at its next use), `count(&names)` and a
  `p: &[2]String` passed on as `count(p)` are DZ0402, a move out of a reference, and so is
  `let s: &[]String = &names`.
- **`dz check` misses it inside `println!`'s arguments**, where `dz build` reports it:
  `println!("{}", count(&names))` checks clean and fails to build. Outside a macro both agree.
  A check and a build that disagree is a bug of its own, to look at with this one.
- **`count_t(&nums)`**, a generic `&[]T` from `&[2]i32`, is DZ0534 for `i32` as for `String`:
  inference does not look through the reference to the array's element. `count_t(nums)` too.

The fix is a conversion the checker writes where an array place meets a slice, a node of its
own or a `Ref` typed as the slice, which `dz_check::moves` and `dz_flow` read as a borrow of
the array, as they read `a[..]`, and the C lowering as the slice it makes today. Then `expr`'s
`Deref` rule leaves `&[N]T` to it, and inference unifies `[]T` with the array's element.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

No node of its own was needed. `&names` is a borrow of the array already, a `Ref` of its place,
and the C lowering's `coerce` made a slice of a `&[N]T` already, dereferencing it. What went
wrong was in between: `&[2]String` was not assignable to `&[]String`, so `expr`'s rule for a
`&T` read where a `T` is wanted wrapped it in a `Deref`, a read of the array, which moved it.

- `assignable` (`dz_hir`) takes a `&[N]T` where a `&[]T` is wanted, and a `&mut [N]T` where a
  `&mut []T` is, as `&mut T` for `&T`. The `Ref` stays, typed as the array, and the move
  passes, the ties walk and the C see the borrow they see for `a[..]`.
- `unify` looks through the reference to the element, so `count_t(&names)` infers `T`.
- `expr` no longer reads an array out of a reference where a slice is wanted: `&names` for a
  `&mut []String` is `DZ0501`, a `&` where a `&mut` is wanted, where it was `DZ0402`.

`count(names)`, the array itself where a slice is wanted, still moves it: a value given where
a view is wanted, as with any other type, and no finding asked otherwise. The disagreement
between `dz check` and `dz build` inside `println!` is gone: both said `DZ0402` there by the
time this was built.

`owning_arrays_as_slices` in `tests/run/` runs every form; `typed.dz`'s
`owning_arrays_as_slices` and `errors.dz`'s `shared_array_as_mutable_slice` are the pair.

| Where | |
|---|---|
| `crates/dz_hir/src/ty.rs`, `assignable` | `&[N]T` as `&[]T` |
| `crates/dz_check/src/check.rs`, `unify` | inference through the reference |
| `crates/dz_check/src/check.rs`, `expr` | `lends_array`: no `Deref` of a borrowed array |
| `crates/dz_c/src/lower.rs`, `coerce` | the slice of a `&[N]T`, unchanged |
