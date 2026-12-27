---
id: T-1368
title: a function value frees what an `Rc` holds while it is given it
milestone: M22
status: done
kind: bug
area: flow
---

Found by trying the language as a newcomer (the audit of 2026-12-26).

```dz
fn with(e: &Rc<Texture>, f: view fn(&Texture)) {
    if let &x = e { f(x) }
}

with(&stone, fn(t) {
    let p = &t.pixels[0]
    reload(&stone)          // frees the pixels, through a clone of the handle
    println!("{}", p)       // read freed memory
})
```

What a call frees through the `Rc`s it reaches is worked out from the bodies (D-0185), and a call that is given a view of it
is `DZ0420`. A call of a function's own parameter was left for its caller to count. The caller did count it, but sees only a handle
lent, `&stone`; that `with` lends what is in it is seen in `with` alone. So neither end saw both.

It was refused where the caller opened the `Rc` itself, since the view and the closure are then in one call, and through a trait's
value or a view struct's field, since a call of a value that is no parameter was always taken to run any function made into its type.

## The family

`tools/fuzz_closures.py`, family `given`: a view of the value, a part, a text, a list, a slice, by `if let` and `or`, of a handle, a list
of handles, a struct's, a `Weak` and a clone, given directly, through another function, a closure, a struct or a generic, to a closure
and to a plain function given the other handle beside. 90 of 140 were accepted. A static's was refused before, as a function's type says
which it kills, and so was what is shown by `std`'s `retain`, `sort_by`, `filter` and `map`, whose collection is in the same call.

**A slice was accepted by itself**, with no function value: `read(n.items[..], &names)`, `read` taking the text of an element and then freeing
that element through the other handle. So was an iterator, a view struct that holds either, and the text of an element got from a slice and kept
over the call. And with no `Rc`: `put(xs[..], &mut xs)`, `put` with `kills w[*]`. A slice is of `xs@items`, and an element is `xs[*]`, no
place under it; and in an `Rc`'s value the two spellings of an element, by the list and by its memory, were never made one.

## What was done (r503)

In a body, a call of its own parameter may run any function that the program makes into a value of the type, as any other
function value's does. So `f(x)` in `with` is refused where one of them frees what `x` views, and so is `hand_on(x, f)`. The same
answer says which views the body holds across the call end, and which guards the C may not leave out (T-1365).

What it writes is still its caller's to count for the caller's own views.

What is given leads to the elements of the memory it is of (`leads_to`), for an `Rc`'s value and for a clause's kill, and a place in an `Rc`'s
value is spelt as its ties name it, as any other is (`canonical`).

## Where the code is

| What | Where |
|---|---|
| what a call may run and write | `crates/dz_flow/src/rc_writes.rs`, `call`, `fits` |
| what is given against what is freed | `crates/dz_flow/src/ties/body/handles.rs`, `freed_through_an_rc` |
| a slice and its elements | `crates/dz_flow/src/ties/body/elements.rs`, `leads_to`, `canonical`; `ties/body/calls.rs`, `reaches` |
| the tests | `tests/errors/rc_value_given_to_a_function_value.dz`, `tests/errors/slice_beside_what_its_elements_lose.dz`, `tests/run/rc_value_given_to_a_closure`, `tools/fuzz_closures.py` |
