---
id: T-1435
title: A text pushed through a view struct made over `self`'s lists goes to the heap
milestone: M22
status: open
kind: feature
area: flow
filed: 2026-12-27
---

In a method, `let mut m = Merge(&mut m_ws, &mut m_history)` then `m.push(String("a"))`, where `push` says `sends s to self@into`: the proposer gives the text a place that the check of regions refuses, and it is sent to the heap. The program is right
and slower than it need be. With the two lists locals of the caller, the text is placed. Seen while writing `tests/run/view_struct_ties` for D-0273; `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` fails on it.

**What it takes** (2026-12-28). Nothing is wrong at run time: a value is built in the home of a container that a body is lent only where the receiver is a path of a parameter through fields
(`home_receiver`), and here it is a local whose tie leads to one. The home would be read through the view struct's field that the tie names, `m.m_into`, which is known where that field is a `&mut` of a container and the
clause says `sends s to self@into`. It is a value more in the home of a list, so a feature, of T-0398's kind, and not a regression.

## Where the code is

| What | Where |
|---|---|
| which receivers have a home | `crates/dz_flow/src/placement/homes.rs`: `home_receiver`, `home_argument` |
| the container a home is read from | `crates/dz_c/src/lower/`: `home_placement` |
