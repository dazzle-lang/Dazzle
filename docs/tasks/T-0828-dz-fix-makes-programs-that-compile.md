---
id: T-0828
title: `dz fix` makes programs that compile stop compiling
milestone: M5
status: done
kind: bug
area: flow
---

From the audit of 2026-12-22, [AUD-76](../audit-2026-12-22.md#aud-76): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `tests/flow/clean.dz`
- `crates/dz_flow/src/lib.rs`, about line 344

**Done** (2026-12-23): the rename covers the function's own clauses, and `dz fix` makes it unasked only
where nothing else can name the thing or be hidden by it (`crates/dz_flow/src/unread.rs`). It is
offered, for the editor or a reader to take, where the function is `pub`, where some call passes the
parameter by name, and where `_name` is already written in the function.

An argument's label was not in the typed tree at all: `Body::labels` (`crates/dz_hir/src/lib.rs`)
keeps each, with its call. A method answers for those of its name on other types, so the fix is
sometimes only offered where it could have been made.

`crates/dz_driver/tests/fixes.rs` applies every such fix over `tests/flow` and `tests/errors` at once,
and requires that no new error appears; run once over all of `tests/run` too, it found none.
