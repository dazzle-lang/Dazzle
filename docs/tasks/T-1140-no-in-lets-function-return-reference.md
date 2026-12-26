---
id: T-1140
title: No in lets a function return a reference to a view it was given
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

Found while testing T-1136. No spelling was accepted:

```dz
fn same(p: &mut &[]i32) -> &mut &[]i32 in p {
    return p
}
```

was `DZ0414`, "this may point anywhere under `p`, into what it owns", and its help said to write `in p@*`, which gave the same error with the same help. It was so before T-1136 too, and a view struct's method could not return `&mut self`. A `&mut List<i32>` handed on the same way was accepted.

**Two neighbours of it were accepted and read freed memory.** Found by writing the programs that must be refused:

```dz
view struct Peek { pub text: &[]i32 }
fn slot(p: &mut Peek) -> &mut &[]i32 in p.text { return &mut p.text }

{ let w = made(6)  let q = slot(&mut p)  q = w[..] }
println!("{}", p.text[0])      // read what `w` had freed
```

So did a read of the result once `p` was gone, or, for `in self.rows@items`, once the list of views had grown. And a view stored by a method in a view struct made where it is used, `Peek{ text: a }.put(w[..])[0..]`, was followed nowhere, nor did a reference to a part of that struct end with its block.

## Built

- A result `in p` may be the view's own place where `p` is a reference, or is `self`, and the result's type refers to a view: a caller already took it to be there, since T-1136. A method of a trait whose declared result does not say so, `-> Item`, stays refused, and so does a view taken by value, with a message that says why.
- A result `in` a field that is a view is at the field's own place as well, where its type may refer to a view the field keeps.
- A view struct has a place of its own where a method is called on it as it is made, if the method gives back a reference to a view or says `sends`.
- The programs to be refused were written first, about 180: what is viewed ends, the view ends, a view that dies is written through the result, by one call or several, for generics, lists, optionals, arrays, tuples, view structs, methods, closures, function values. Each is refused, but for the kinds at the end.

## Refused though valid

- `return b.at(w).at(w)`, in a function `in b sends w to b`: what the call gives is in `w` too by then. `b.at(w).at(w)` and then `return b` is accepted.
- `c.seek(2).rest()` kept after `c`, where `rest` is `-> &[]i32 in self.text`: what `seek` gives may be in `c`, and so may the rest of it. `c.seek(2).text` is accepted.
- A view put back through the result does not make the reading valid again, `q = w[..]` and then `q = a[..]`, as through any reference that may be to more than one place.
- `same(&mut rows).push(…)` twice, `rows` a list of views: the push ends the storage of all that the result may be in, what the views are of included. A `push` on `rows`, or on a result `in self.rows`, is accepted twice.

## Not this task's, and open

Accepted before and after, and each reads memory that is gone:

- A reference to a view taken by value, kept in something: `fn f(a: &[]i32) -> W in a { return W{ r: &a } }`, `(&a, 1)`, a list of `&a`; and to a field of one, `fn f(p: Peek) -> &usize in p.at { return &p.at }`.
- A number of a view struct made where it is used, `-> &usize in self.at`, after its block.
- `fn apply<view T, view U>(mut x: T, f: fn(p: &mut T) -> U in p) -> U in x@* { return f(&mut x) }`: the body does not know that a `U` may refer into `x`. So for `-> T::Item` of an iterator whose `Item` is a reference to a view it holds.

## Where the code is

| What | Where |
|---|---|
| the body: what a result `in p` may not be | `own_storage`, `callers_know_of_the_place` in `crates/dz_flow/src/ties/body/calls.rs` |
| the caller of `in p` | `in_what_it_views` in `crates/dz_flow/src/ties/body/stored.rs` |
| the caller of `in p.text` | `through_view_field` in `crates/dz_flow/src/ties/body/views.rs`, `may_refer_into` in `stored.rs` |
| a view struct made where it is used | `views_lent` in `crates/dz_flow/src/ties/held.rs` |
| the message | `invalid_returns` in `crates/dz_flow/src/ties/report.rs` |
| the tests | `tests/errors/reference_to_a_view_handed_on.dz`, `tests/run/reference_to_a_view_handed_on` |
