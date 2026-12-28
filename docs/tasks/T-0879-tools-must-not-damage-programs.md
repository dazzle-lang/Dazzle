---
id: T-0879
title: Tools must not damage programs
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-08](../audit-2026-12-22.md#test-08), which says what to cover.

Related: T-0827 (AUD-75), T-0829 (AUD-77), T-0826 (AUD-74).

**Done 2026-12-28.** `tools/fuzz_tools.py` renames a name of a program of `tests/run`, taken at random, to a fresh one or to one that
the program has, and holds what `dz rename` accepts to checking, building and printing what it did: 300 of 1000, none wrong, and the
rest refused with a reason that holds. It runs `dz fix` over every file of `tests/errors`: 84 are changed, none has more errors after,
and a second run changes nothing. The server's rename is the same code (`ide/rename.rs`), and the formatter is held by
`crates/dz_fmt`'s tests to keep the tree and the comments of every corpus.
