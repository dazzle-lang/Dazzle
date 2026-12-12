---
id: T-0603
title: A short `String` holds about 7 bytes inline on a 32-bit target, not 15
milestone: none
status: open
kind: design
area: stdlib
---

Spec §14.2 (D-0095) says text of up to 15 bytes is kept inside the `String`. On a 32-bit
target, the web among them, `string_32.dz` makes a `String` 16 bytes with an 8-byte store, so
only about 7 bytes fit. The spec should give both, or the 32-bit `String` should grow.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
