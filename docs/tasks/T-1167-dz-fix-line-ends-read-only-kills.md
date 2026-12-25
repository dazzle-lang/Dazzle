---
id: T-1167
title: "`dz fix` writes `\n` into CRLF files, says 'applied' of a file it cannot write, adds a refused `kills`, and counts what it does not show"
milestone: M9
status: done
kind: bug
area: tools
filed: 2026-12-24
---

Four things of `dz fix`, three from the tools audit (WT-05, WT-33, WT-34):

- a fix of more than one line put `\n` in a file whose lines end in `\r\n`;
- of a read-only file it said "applied 1 fix", and to run it again, before the error;
- for a parameter that is a view taken by value, `DZ0415`'s fix wrote `kills w.items…`, which the next check refuses (`DZ0564`): no clause
  can name what is ended through one;
- it said "1 diagnostic not fixed" and never which.

## Where the code is

| What | Where |
|---|---|
| one pass, and what it leaves | `fix_pass`, `FixPass::rest`, `with_the_files_line_ends` in `crates/dz/src/main.rs` |
| the clause a fix writes | the `KILL_NOT_DECLARED` part of `crates/dz_flow/src/ties/report.rs`, `unnamed` |

**Done** (2026-12-25). A fix takes the line ends of its file. Every file is opened for writing before any fix is applied, and a fix that edits one
that cannot be is not applied anywhere. The clause leaves out what is ended through a view taken by value, and where nothing else is left to
write there is no fix: the help already says to take it by `&mut`. What is left is printed after the count, as `dz check` prints it, so `dz fix`
that ends with an error shows the error.

Tests: `a_fix_is_written_with_the_files_line_ends`, `what_dz_fix_leaves_is_said` and `a_kill_no_clause_can_name_is_offered_none` in
`crates/dz/tests/fix.rs`.
