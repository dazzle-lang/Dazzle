---
id: T-0878
title: Mutated source
milestone: none
status: done
kind: feature
area: testing
---

From the audit of 2026-12-22, [TEST-07](../audit-2026-12-22.md#test-07), which says what to cover.

Related: T-0826 (AUD-74).

`crates/dz_driver/tests/tolerant.rs` damages each program of `tests/run` for the editor, at words sampled over them all, and `tools/fuzz_mutate.py` (2026-12-28) for `dz check`. Left: the formatter, the comments and the server.

**Closed** (2026-12-28). What was left:

- The server: `crates/dz_lsp/tests/broken.rs` breaks the programs of `tests/run` at some 800 places, and asks each query of the server where it was broken, beside it and over the file. None panicked, and
  each place an answer names is one of its file. It was run once at 2,200 places too, which take a minute.
- The formatter and comments: `a_comment_after_every_token_is_kept_and_changes_nothing` (T-0826) puts a comment after every token of every program. Broken source it refuses, which the test above asks of it too.
