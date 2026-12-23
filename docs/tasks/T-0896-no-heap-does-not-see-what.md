---
id: T-0896
title: `#[no_heap]` does not see what a field's default or a default array's constructor allocates
milestone: M8
status: done
kind: bug
area: checker
filed: 2026-12-22
---

`#[no_heap]` on a function says that nothing it does, and nothing it calls, allocates on the heap
(§14.6, D-0144). A default is not followed, so this is accepted and allocates:

```dz
struct D {
    pub l: Rc<i32> = Rc(1)
    pub n: i32 = 2
}

#[no_heap]
fn f() -> i32 {
    let d = D{}         // DZ0437 expected: `l`'s default allocates
    return d.n
}
```

The same goes for a constructor that runs where the tree has no call of it: for the elements of
`let xs: [2]Made`, a field of a type parameter, `let g: Of<Made>`, a union's payload, and what
`List::resize` and `take` build. Those have run since T-0798; `let m: Made` and
`let t: (Made, i32)` are seen, being calls in the tree. Found closing T-0798.

## Where the code is

| Piece | Location |
|---|---|
| What a body does, expression by expression; a literal's fields left out are not looked at | `expr`, `stmt` in `crates/dz_flow/src/no_heap.rs` |
| A walk over a type's parts to copy, for its drops; it skips arrays and tuples too | `drops_of`, same file |
| Which constructors a type's default runs, for the main-thread rule | `note_default_ctors` in `crates/dz_check/src/check/main_thread.rs` |

## Done (2026-12-23, r347)

A default is an edge, as a call is, from where it is built to the `FieldDefault`, `PayloadDefault` or
constructor bodies it runs (`Cx::built`). Two things the plan did not see:

- **A default built where nothing is placed is on the heap**, though its body says "in the result": the
  elements of `let xs: [2]Text` with a `String` in each. `Summary::result` says that a body allocates in
  its result placement, which is the heap for a call that gives it none.
- **What a generic function builds** is known only from the call. `Cx::builds` says which type parameters
  a body builds at their default, `take`, `List::resize`, and each call then builds the types it gives.

`std`'s own constructors, given nothing, allocate nothing, as `made_empty` has it. The `drop` walk goes
through arrays, tuples, optionals, unions and what a container of `std`'s holds. Tests:
`tests/errors/no_heap_default.dz`, `tests/run/no_heap`.
