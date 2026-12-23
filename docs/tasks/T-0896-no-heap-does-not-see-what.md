---
id: T-0896
title: `#[no_heap]` does not see what a field's default or a default array's constructor allocates
milestone: M8
status: open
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

## The plan

Add an edge, as a call's, from a literal to the `FieldDefault` or `PayloadDefault` body of each
field it leaves out, and from a `let` with no value, a `Defaults` and a `construct` of one argument
to the constructors the type's default runs, by the walk `note_default_ctors` does. Give `drops_of`
the array and tuple arms. A default built in a placed literal is in that placement (T-0398), so
the edge is `placed` where the literal is. Tests: each of the above in `tests/errors`, and the same
with a default that does not allocate in `tests/run/no_heap`.
