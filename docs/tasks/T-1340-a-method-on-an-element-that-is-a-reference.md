---
id: T-1340
title: A method on an element that is a `&mut` wrote over the reference kept there
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

Found by the audit of references and views (RV-16), critical, and on `master` at r400:

```dz
let mut o = List<&mut A>()
o.push(&mut a)
let x = &mut o[0]
x.hit()                 // wrote the list's pointer, not `a`
```

`&mut o[0]` is where the list keeps its `&mut A`, and the call passed that address as the `A`. The same for
`for &mut x in o`, an array, a map, `values_mut`, `get_mut`, `first_mut`, a `SlotMap`, a method of a trait and an operator,
`o[0] += 1`. C warned of the pointer types, and no test looked.

## Built

A receiver is read through every reference but the last, which is spec §5.2's "there is no reference to a reference". A
method is never one of the reference itself: a trait with a method taking `self` cannot be implemented for one (`DZ0539`).

**Found by its test, and older than it:** `let q = &l[0]` on a `List<&i32>` that may be changed was the address of a temporary, not
the reference kept there, so `q` read garbage. The C compiler warned of it (`int32_t* q = &held`), and no test had the shape. The
receiver of a loop, `for &x in z` of `let z = &mut arrays[0]`, was C that does not compile.

## Where the code is

| What | Where |
|---|---|
| Reading to the last reference | `one_reference` and `pointer_to`, `crates/dz_c/src/lower/args.rs` |
| Its uses | `calls.rs` (plain, enum, flags, number and C++ receivers), `dyn_calls.rs` (`virtual`) |
| The test | `tests/run/references_in_containers` |
| `&` of an element that is a reference | `ExprKind::Ref`, `crates/dz_c/src/lower/exprs.rs` |
| What a loop walks | `for_loop`, `crates/dz_check/src/check/for_loop.rs` |
