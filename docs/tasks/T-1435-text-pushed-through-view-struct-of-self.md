---
id: T-1435
title: A text pushed through a view struct made over `self`'s lists goes to the heap
milestone: M22
status: done
kind: feature
area: flow
filed: 2026-12-27
---

In a method, `let mut m = Merge(&mut m_ws, &mut m_history)` then `m.push(String("a"))`, where `push` says `sends s to self@into`: the proposer gives the text a place that the check of regions refuses, and it is sent to the heap. The program is right
and slower than it need be. With the two lists locals of the caller, the text is placed. Seen while writing `tests/run/view_struct_ties` for D-0273; `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` fails on it.

**What it takes** (2026-12-28). Nothing is wrong at run time: a value is built in the home of a container that a body is lent only where the receiver is a path of a parameter through fields
(`home_receiver`), and here it is a local whose tie leads to one. The home would be read through the view struct's field that the tie names, `m.m_into`, which is known where that field is a `&mut` of a container and the
clause says `sends s to self@into`. It is a value more in the home of a list, so a feature, of T-0398's kind, and not a regression.

**Built** (2026-12-29), as above and by no more than that. The proposer finds the field from the tie that the clause names, one field that is a `&mut` of a container, and the text is made with the allocator read through it,
`m.m_into->m_allocator`, just before the call. Whatever list `m` views then is the one the call puts the text in, so nothing has to be known of which it is. It has to be the caller's: the check follows what `m` views, and a view
struct over the body's own lists is placed as it was, in their region. A text held by a name first stays on the heap, since `m` may be given another list before it is pushed.

## Where the code is

| What | Where |
|---|---|
| Which receivers have a home, and through which field | `crates/dz_flow/src/placement/homes.rs`: `home_viewed`, beside `home_receiver` and `home_argument` |
| What the check accepts | `crates/dz_flow/src/ties/body/regions.rs`: `views_the_callers`, and `home_input` in `region_keep` |
| The container a home is read from | `crates/dz_c/src/lower/regions.rs`: `home_placement`, with the field |
| The test | `tests/run/view_struct_homes` |
