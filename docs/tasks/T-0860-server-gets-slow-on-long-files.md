---
id: T-0860
title: The server gets slow on long files and ignores cancelled requests
milestone: M9
status: done
kind: bug
area: lsp
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-83](../audit-2026-12-22.md#aud-83): **medium**, reproduced once. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23. `crates/dz_lsp/src/ide/index.rs` keeps what a file holds by position: its expressions, locals,
labels, `case` heads, signatures and declarations. Each name's lookup read all of them. The methods of a type are
kept for the length of a query too.

| file | names | before | after |
|---|---|---|---|
| 7,644 lines | | 4.7 s (audit) | |
| 13,602 lines | 15,201 | | 0.06 s |
| 19,128 lines | | 24.5 s (audit) | |
| 34,002 lines | 38,001 | | 0.17 s |

References and rename ask the same of every name and gain as much. In the server, `Inbox` takes in all that has
arrived before the next message is worked on, so a request taken back while it waits is answered as cancelled
at once.

Tests: `colouring_a_long_file_takes_as_long_a_name` in `crates/dz_lsp/tests/ide.rs`,
`every_span_around_a_position_is_found_in_order` beside the index, `a_cancelled_request_is_not_worked_on` in
`crates/dz_lsp/src/lib.rs`.
