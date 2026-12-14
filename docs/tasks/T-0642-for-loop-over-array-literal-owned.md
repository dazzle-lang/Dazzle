---
id: T-0642
title: A for loop over an array literal of owned values never drops it
milestone: none
status: done
kind: bug
area: backend
---

Found fixing T-0636 (2026-12-14). A `for` by reference over an array no place holds, a
literal or a call's result, never dropped the array, so what it owned leaked:

```dz
fn sum(a: Box<i32>, b: Box<i32>) -> i32 {
    let mut n = 0
    for &child in [a, b] {
        if let &v = child {
            n += v
        }
    }
    return n
}
```

`a` and `b` move into the array, and the array was evaluated into a temporary the loop
walked and left. Only a consuming loop (`for x in [a, b]`) registered the array's drop
(T-0440). Regions hid it: the boxes are in the caller's region, freed whole, so only
`DZ_REGIONS=0` showed the 2 allocations leaked.

**Fixed (2026-12-14).** A loop by reference over an array that is no place's (`names_place`,
T-0639) and not behind a reference owns it as a consuming loop does, and drops it at the end
of the scope around the loop. `tests/run/for_over_a_made_array` holds a literal, a call's
result and a local's array (4 allocations leaked with regions off without the fix). It is
held only by its output: `every_program_frees_everything_it_allocates` runs with regions on,
where nothing leaks either way.

## Where the code is

| What | Where |
|---|---|
| A `for` over an array or a slice: the subject evaluated once, and its drop | `for_loop` in `crates/dz_c/src/lower.rs`, the `Ty::Array` arm |
| Which expressions name a place | `names_place` in `crates/dz_c/src/lower.rs` |
