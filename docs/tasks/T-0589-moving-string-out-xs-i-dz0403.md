---
id: T-0589
title: Moving a `String` out of `xs[i]` is DZ0403 where §6.4 names DZ0402
milestone: none
status: done
kind: bug
area: tooling
---

Reading a `String` by value out of a list element, `let first = names[0]`, is refused with
`DZ0403` ("`first` would be a copy of a `String`, which is not plain data"). Spec §6.4 names
`DZ0402` for it. One of the two is wrong; the codes are stable, so it is the spec's text or
the check's choice of code.

## What was done (2026-12-12)

The spec said both: §6.4 that a move out of `xs[i]` is `DZ0402`, §11.2 that `let s = names[i]`
on a `List<String>` is `DZ0403`. The compiler followed §6.4 everywhere but there: an element
passed to a call, returned, or bound out of an array or a slice was `DZ0402`, from `dz_flow`,
and only a `let` (or an `if` arm, T-0493) binding a `List` element through `Index`, which the
checker's `read_element` refuses before `dz_flow` runs, was `DZ0403`. That one is `DZ0402` now,
with `DZ0402`'s reason and `take(&mut …)` beside `&` and `.clone()` in its help, and §11.2 names
it. `DZ0403` is still a `for`, `if let` or `case` binding that would copy (§10.4), and a
clone of what cannot be cloned (§6.3). The codes' meanings, and `dz explain`'s pages, are
unchanged: they already said an element of a container was `DZ0402`.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, `read_element` | a `let` or an arm reading a `List` element through `Index` |
| `crates/dz_flow/src/lib.rs` | every other move out of an element, `DZ0402` (`Denotes::Borrowed`) |
| `tests/errors/if_arm_copies_element_not_plain.dz`, `typeerrors` `element_not_plain` | the cases |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
