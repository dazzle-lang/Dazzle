---
id: T-0826
title: `dz fmt` can write a file that no longer parses, and deletes comments
milestone: M1
status: done
kind: bug
area: fmt
---

From the audit of 2026-12-22, [AUD-74](../audit-2026-12-22.md#aud-74): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_fmt/src/lib.rs`, about line 1228

**Done** (2026-12-22): `dz fmt` and the editor use `dz_fmt::format_checked`, which parses what was printed and compares its tree and its comments with the file's: a difference is an error that leaves the file as it is. The layouts are fixed too: a comment after a closure's line is not the closure's (`Printer::ends`), a macro's invocation passes over its own comments and no others (`as_written`), a block comment inside an expression keeps its lines relative to its first. The test the audit asked for, a comment of three kinds after every token of the formatter corpus, runs 8,856 files in 5 seconds; it found two more, a crash on a comment after `defer` and a comment before a one-line closure's body.
