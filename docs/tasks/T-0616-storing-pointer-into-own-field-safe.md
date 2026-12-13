---
id: T-0616
title: Storing a pointer into an own field is safe, so two owners can free one pointer
milestone: none
status: done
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
checked for stores that now need `unsafe`.

**Decided, 2026-12-13, by the user, narrowing the fix above: a C call's result is not
the caller's unless the recipe says so.** "The result of a C call" was too wide: a getter
returns a pointer its library still owns (`person_partner`, `SDL_GetWindowSurface`), and
stored into `own` it is freed twice, once by its `drop` and once by the library. The header
cannot say which kind a function returns, so the recipe does, beside `frees`:

```toml
owns  = ["make_person"]   # its result is the caller's, to free
frees = ["free_person"]
```

An `own` field takes, with no `unsafe`: `null`, the result of a function the recipe lists in
`owns`, and another `own` handed over by `take` or `replace`. Anything else stored into one,
a getter's result included, is an error outside `unsafe`, whose help says to keep it as a
plain `^T`, which has no `drop` and frees nothing. So a line left out of a recipe is an
error that names it, never a double free, and the right code for a getter is safe. A
listed function must return a pointer; an entry the headers do not declare is an error, as
for the other lists. `borrows`, the opposite list, was put to the user and refused: a getter
left out of it would still have freed twice, and one listed was only pushed into `unsafe`.

Rust does the same by hand: a safe wrapper gives a creator's result a type that frees on
drop and a getter's a reference with none. Cost: one `own ^` field in `examples/`
(`ownership`) and six in `std`; each recipe that fills one gets an `owns` line. §15.1 lists
`owns` with the other recipe keys, §6.3 says what an `own` field takes; a §21 row.

Shown on 2026-12-13 by a project built against r265, both halves accepted with no
`unsafe` and both aborting with "double free detected": a pointer copied into a second
owner, and `person_partner`'s result stored as one. It becomes the `tests/errors` cases.

Found on 2026-12-12 by a review of the spec for safety holes, after a Reddit review of the
0.4 docs.

## Where the code is

| Where | |
|---|---|
| `docs/spec/06-value-semantics-ownership-copy.md`, §6.3 "Acquiring ownership" | the rule |
| `crates/dz_check/src/check.rs`, `require_unsafe` | how an operation is made to need `unsafe` |
| `crates/dz_check/src/check.rs`, `own_store`, `owned_value` | the rule, called from `field_values` and the assignment statement |
| `crates/dz_check/src/lib.rs`, `FnSig::owns_result` | an imported function its recipe lists in `owns` |
| `crates/dz_project/src/lib.rs`, `owns`, `not_pointer` | the recipe key, and the check of its entries |
| `tests/errors/own_field_takes_no_copy.dz`, `crates/dz/tests/run.rs` `an_own_field_takes_what_owns_lists` | the tests |
