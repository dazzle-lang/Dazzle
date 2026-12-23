---
id: T-0829
title: Renaming in the editor breaks programs
milestone: M9
status: done
kind: bug
area: lsp
---

From the audit of 2026-12-22, [AUD-77](../audit-2026-12-22.md#aud-77): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_lsp/src/ide.rs`
- `crates/dz_lsp/src/lib.rs`

**Done** (2026-12-23): the server makes the trial `dz rename` does before it answers (`try_rename`,
`crates/dz_lsp/src/lib.rs`; what is compared is one function for both, `ide::rename_breaks`): the edits
are made on the open buffers, the program is checked, and a rename that brings an error, or changes
what a name means, is refused with the first error and its line. A name declared in a C or C++ header,
in a fetched library, or `main`, is refused at once.

`target_at` learned what it missed (`crates/dz_lsp/src/ide.rs`), so hover and go-to-definition know
them too: the paths of clauses, with their fields and through a static or `[*]`; a type's `tie`; a
`case`'s variant; an argument's label; a `virtual` method and its `override`s, one name; and a variant
that carries the struct of its name, one name with it.

**Measured** by `every_declaration_of_every_program` (`crates/dz_lsp/tests/rename.rs`, ignored: two
minutes in release), over every name `tests/run` declares: some 9,900 renamed and 500 refused, none
broken. Of those refused, about 40 are uses the editor still does not follow, each refused by the
trial: the pattern of a pack's spread, `..xs.f()`; the clause of a function type; types and functions
declared inside a function; a field in a variant's literal, `.Walking{ speed: 2 }`. The rest are
`main`, and names the prelude or a trait gives.
