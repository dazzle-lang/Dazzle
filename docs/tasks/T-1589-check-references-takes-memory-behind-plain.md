---
id: T-1589
title: The check of references takes memory behind a plain pointer that a tie names for someone else's
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-30
---

A struct that keeps a plain pointer to memory it owns by another field, and says so with a tie, lent views that nothing ended:

- `struct Screen { m_box: Box<Picture>, m_at: ^Picture, tie @picture = m_at }`, with `fn picture(&self) -> &Picture in self@picture`. `let p = s.picture()`,
  then `s` given away, written over, ended by a call or out of scope, then `p.name`: accepted, and it reads freed memory. The code that does it is safe; only the library that
  makes such a type needs `unsafe`.
- A container by hand whose array is a plain `^mut T` under a tie: a body that grows it or writes over an element without its `kills` was accepted.

0.6.0 refuses all of it, so it is a regression of `master`, from T-1452: the check of references that decides since then took memory behind any plain pointer for memory that `unsafe`
vouches for. Spec §6.7 has always said whose it is: "a path ending at a pointer field names the memory the pointer owns". It was found by the SDL binding, whose programs that must be refused were not.

## What was done

A field with a plain pointer that a tie of its struct names leads to memory of the struct, as an `own` one does (`Hop::Owned`), wherever a place goes through it: in a clause, in the body, and where a container
moves its elements to an array that becomes its own. In a *view* struct such a pointer is still a view (T-1137), and one that no tie names is still vouched for.

`std` was clean but for the containers of `Reload` (T-1583), whose `reshape_items` now says `kills self`.

## Where the code is

| What | Where |
|---|---|
| which pointer fields own | `crates/dz_flow/src/steps/ties/state.rs`, `is_owning_pointer`, and `resolve` for `Step::Raw` |
| the place a clause names | `crates/dz_flow/src/steps/ties/clauses.rs` |
| what `unsafe` vouches for, and an element moved as the array grows | `crates/dz_flow/src/steps/ties.rs`, `is_vouched`, `goes`, `becomes` |
| tests | `tests/flow/memory_behind_a_tied_pointer.dz`, `tests/errors/container_with_a_plain_pointer_clauses_cut_short.dz`, `tests/steps/good_container_with_a_plain_pointer_grown_by_hand.dz` |

## Left

Writing over the *other* field, the `Box`, while a view through the pointer lives (`s.m_box = …` in the module of the struct) is accepted, as it was in 0.6.0: nothing says that the two fields are of one memory.
