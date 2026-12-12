---
id: T-0616
title: Storing a pointer into an own field is safe, so two owners can free one pointer
milestone: none
status: open
kind: bug
area: ownership
---

§6.3: "Acquiring ownership is an ordinary assignment. A plain `^T` may be stored into an
`own ^T` field … The reverse is allowed too, since an `own ^T` satisfies a `^T`." So one
owner's pointer can be read as a `^T` and stored into a second owner, and both `drop`s free
it:

```dz
struct Person { pub h: own ^mut c::Person }
impl Drop for Person { fn drop(&mut self) { if h != null { c::free_person(h) } } }

fn main() {
    let a = Person{ h: c::make_person("Ada", 36) }
    let b = Person{ h: a.h }   // a's pointer, stored into a second own field
}                              // both drops free the same Person
```

With a recipe that vouches for the library (`keeps = []`, §15.1) no `unsafe` appears
anywhere. A pointer made from `&mut local`, which is safe, can become an `own` field the same
way. Rust needs `unsafe` for this step: `Box::from_raw` is where ownership is taken.

**The fix:** storing into an `own` field needs `unsafe`, except `null`, the result of a C
call (a create function or `malloc`, what §6.3 means to allow), and another `own` handed over
by `take` or `replace`. Language change: a §21 row, and `std`, the examples and the tests
checked for stores that now need `unsafe`. Not decided: the user settles it before it is
built.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/06-value-semantics-ownership-copy.md`, §6.3 "Acquiring ownership" | the rule |
| `crates/dz_check/src/check.rs`, `require_unsafe` | how an operation is made to need `unsafe` |
| the checker's assignment and struct-literal field checks | not yet located |
