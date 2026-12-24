---
id: T-1182
title: A switch on a tagged C type runs an Index twice, and may read two elements
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (CT-03), and critical. `switch r[i]`, where `r` is of a type with an `Index` of its own,
called `index` once for the tag and once for the member. One that counts handed out two elements, so the tag of one said
which member of the other to read: a `bool` of 2, with no `unsafe`. One that only prints printed twice.

What decided it was `is_named_place`, which took any `r[i]` for an array's element, that finding runs nothing.

## Where the code is

| What | Where |
|---|---|
| whether finding a place runs something | `crates/dz_check/src/check/tagged.rs`, `reading_twice` and `ReadTwice` |
| the place found once | `tagged.rs`, `switch_once` |

**Done** (2026-12-24). Where it runs something, the `switch` is the one on a reference bound first, `{ let on = &r[i]  switch
on … }`, and `&mut r[i]` where an arm binds `&mut`. So every rule on references holds of it, and `switch vs[next()]`, which
was refused, is allowed too, of an array as well. A value made there, `switch f()`, is still refused.

Tests: `tests/run/c_members`, `found_once`; `tests/run/c_members.rs`,
`a_switch_on_an_element_is_held_to_what_one_on_a_name_is`.
