---
id: T-0604
title: Where a clone made by assignment goes, and where a `parallel for` pass's values go
milestone: none
status: open
kind: design
area: memory
---

Two places where the spec is unclear about placement:

- §14.6: "a clone made by assignment is on the heap", written when it said copy. After D-0106,
  `names = other.names.clone()` into an existing local is not listed by `dz placements` at
  all, which sits uneasily with "a value assigned to a local lives where the local lives".
- §22.6: what a `parallel for` pass makes goes on the heap, and each worker's pool holds what
  it makes and keeps. §14.6 repeats both. Say which holds when.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
