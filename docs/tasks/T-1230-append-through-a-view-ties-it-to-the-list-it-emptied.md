---
id: T-1230
title: `append` through a view struct's reference ties the view to the list it emptied
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

**Medium.** Found by the audit of ownership and memory of 2026-12-24 (MO-04). After `all.append(&mut found)`, `all` out of a `Mutex`'s guard `g`, `g` was
taken to hold views of `found`, so `found`'s end before `g`'s was `DZ0413`. The lists were of `i32`.

`sends other[*] to self` hands over the elements of what `other` refers to. The check held `self` to every view `&mut found` is or
holds, and the reference is one: of `found`.

**Done** (2026-12-25). Where the clause names the contents of what a reference refers to, what is held is the views kept there, not
the reference, and nothing where its type can hold none. So a list of views given by `append` is not tied to the emptied
list either (`a.append(&mut b)`, then `a[0]`, was refused for any `List<&str>`), but to what its views are of.

Tests: `tests/run/append_through_a_guard` (a `Mutex`, a `view struct`, a function of the program's own that `sends`), refused before,
and `tests/errors/append_of_views_ends.dz`: text, a view struct and references.

## Where the code is

| What | Where |
|---|---|
| what a `sends` hands over, in views | `crates/dz_flow/src/ties/body/parallel.rs`, `hold_sent` |
