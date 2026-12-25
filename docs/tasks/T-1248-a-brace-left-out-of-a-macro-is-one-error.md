---
id: T-1248
title: A brace left out of a macro was an error for each token after it
milestone: M22
status: done
kind: bug
area: parser
filed: 2026-12-25
---

Found by the mutants T-1242 is measured with, seeds 3 and 5: a macro's body said `expected syntax, pattern or expand` of each token that was none, 48 for one `}`
and 25 for one `{`.

## Where the code is

| What | Where |
|---|---|
| the macro's body | `crates/dz_parse/src/macros.rs`, `parse_macro_decl` |

**Done** (2026-12-25). It is said once for a macro, and the body ends at the next declaration where the file has a `}` too few.

Tests: `tests/errors`: `brace_left_out_of_a_macro`, `closing_brace_left_out_of_a_macro`.
