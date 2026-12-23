---
id: T-0858
title: A breakpoint near the top of a function stops too early
milestone: M4
status: done
kind: bug
area: codegen
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-81](../audit-2026-12-22.md#aud-81): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 1202
- `crates/dz/tests/gdb_printers.rs`

Done 2026-12-23. What the C of a body begins with (its trace frame, regions, a parameter's guard) stands at
the line of the function's head: `Lower::at_the_head` in `crates/dz_c/src/lower.rs`. It had no `#line` of its
own, so a C compiler counted its lines on from the head as the next lines of the `.dz` file, and a breakpoint
on one of those stopped there. Test: `gdb_shows_dazzle_values_as_their_values` in
`crates/dz/tests/gdb_printers.rs` stops near the top of `main` too; on Windows, run by hand with gdb, a list one
line after its first `push` was empty and holds the element.
