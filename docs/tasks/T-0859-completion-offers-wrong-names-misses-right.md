---
id: T-0859
title: Completion offers wrong names and misses right ones
milestone: M9
status: done
kind: bug
area: lsp
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-82](../audit-2026-12-22.md#aud-82): **medium**, ran in part. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_lsp/src/ide.rs`

Done 2026-12-23. What the cursor is in is read off the lexer's tokens now, in
`crates/dz_lsp/src/ide/context.rs`: a string that holds `//` is no comment, and a struct literal is told from
a block. In `ide.rs`:

- `builtin_methods`: after a `.` on text, a number, a slice or a literal of one, what the traits the language
  gives it and the `impl`s written for it offer. `1.` stays silent, being half a number.
- Private methods are offered inside the type alone, an associated function it holds included, and those with
  no receiver not at all after a value. `dz api` left out a dependency's private methods only when they were
  written in the struct itself, and does for an `impl World { … }` block's too.
- `literal_fields`: the fields a struct literal, or a union variant's, has not been given, and `case_variants`:
  the variants no arm above names.
- `locals_at`: a local is offered until its block ends, a pattern's until the end of the block after it.
  `type_params_at`: the type parameters of the declarations around. A name a macro made up is never offered.

Tests: six in `crates/dz_lsp/tests/ide.rs`, `completion_…`, and three beside the module.
