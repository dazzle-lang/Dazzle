---
id: T-1435
title: A text pushed through a view struct made over `self`'s lists goes to the heap
milestone: M22
status: open
kind: bug
area: flow
filed: 2026-12-27
---

In a method, `let mut m = Merge(&mut m_ws, &mut m_history)` then `m.push(String("a"))`, where `push` says `sends s to self@into`: the proposer gives the text a place that the check of regions refuses, and it is sent to the heap. The program is right
and slower than it need be. With the two lists locals of the caller, the text is placed. Seen while writing `tests/run/view_struct_ties` for D-0273; `the_region_check_refuses_nothing_the_proposer_places_in_the_corpus` fails on it.
