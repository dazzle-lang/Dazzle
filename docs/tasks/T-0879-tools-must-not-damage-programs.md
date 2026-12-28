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
the program has, and holds what `dz rename` accepts to building, writing what it wrote and ending as it did. Of 1000, 304 were renamed
and none differs, 9 changed nothing and 687 were refused; the reasons of some 130 refusals of another run were read, and hold. It runs `dz fix`
over every file of `tests/errors`: 84 are changed, none has more errors after, and a second run changes nothing. The server's rename calls
the same functions (`crates/dz_lsp/src/ide.rs`). The formatter has tests of its own for the tree and the comments (`crates/dz_fmt/tests`).
