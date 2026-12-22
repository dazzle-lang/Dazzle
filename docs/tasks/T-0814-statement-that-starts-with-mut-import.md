---
id: T-0814
title: A statement that starts with `mut`, `import` or `extern` is dropped without a word
milestone: M1
status: done
kind: bug
area: parser
---

From the audit of 2026-12-22, [AUD-31](../audit-2026-12-22.md#aud-31): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0839 (AUD-46).

## Where the code is

As of `7667dfba`:

- `crates/dz_parse/src/stmt.rs`, about line 113

**Done** (2026-12-22, r333): A statement that starts as a declaration does and is none is DZ0201, with what to write instead (`not_a_declaration`, `crates/dz_parse/src/stmt.rs`). The assertion the audit asked for, an error node always comes with a diagnostic, is held over every `.dz` of `tests/` and over the parser corpus with each token taken out in turn (`crates/dz_parse/tests/parse.rs`). It found two more: `return a < }` and `start<..>(x)`. The first tries `<` as type arguments, gives up, and discarded the error while remembering that it had been reported; the second discarded the errors of type arguments it kept.
