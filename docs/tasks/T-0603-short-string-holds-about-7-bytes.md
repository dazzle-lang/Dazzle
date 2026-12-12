---
id: T-0603
title: A short `String` holds about 7 bytes inline on a 32-bit target, not 15
milestone: none
status: done
kind: design
area: stdlib
---

Spec §14.2 (D-0095) says text of up to 15 bytes is kept inside the `String`. On a 32-bit
target, the web among them, `string_32.dz` makes a `String` 16 bytes with an 8-byte store, so
only about 7 bytes fit. The spec should give both, or the 32-bit `String` should grow.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

Only the text was wrong; the code was right (the user's call). Both `String`s keep two machine
words less the zero inline, `STRING_INLINE`, so 15 bytes on a 64-bit target and 7 on a 32-bit
one; the 64-bit `String` is three words since T-0489, the 32-bit one four. §14.2 now gives
both, and §6.7 says "short text" where it said 15 bytes. D-0095, which still said a `String`
is 32 bytes, has a "revised since" line. The site's tour (`standard-library.md`,
`memory-placement.md`) says the same; the benchmarks page records what was measured then and
is left as it is.

| Where | |
|---|---|
| `docs/spec/14-memory-and-allocators.md`, §14.2 | both sizes |
| `crates/dz_project/src/std/text/string.dz`, `string_32.dz` | `STRING_INLINE` |
