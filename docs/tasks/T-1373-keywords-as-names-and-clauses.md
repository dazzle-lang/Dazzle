---
id: T-1373
title: Messages for a keyword used as a name and for a function type's clause
milestone: M22
status: done
kind: bug
area: parser
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. Three mistakes whose errors did not say what was wrong:

- **`pub kills: i32`**, a field, was "expected a member, found keyword `kills`" and several more. A keyword followed by `:` or `=` is a name now, refused once where
  it is written: a field, a parameter, a `let`, a field of a literal.
- **`f: view fn(me: &mut A, ctx: &mut B) kills me, ctx`** was "expected `:` after a parameter name" at the end of the line. A function type's clause takes one path or several in
  parentheses (§6.7), which it says now, at the path left out.
- **`view fn(&mut Node) kills node`**, whose parameter has no name, was `DZ0562` at the type and then "expected `X`, found `X`", one text twice, at every function given
  for it. A clause that names nothing covers nothing, not even itself. The second error is gone.

## Where the code is

| What | Where |
|---|---|
| a keyword as a name | `keyword_as_name` in `crates/dz_parse/src/lib.rs` |
| the clause's comma | `clause_went_on` there, set in `ty.rs`'s function type |
| the clause of no parameter | `FnKills::unresolved` in `crates/dz_hir/src/ty.rs`, asked in `dz_check/src/check/coerce.rs` |
| the tests | `tests/errors/keywords_as_names.dz`, `function_type_clause_without_parentheses.dz`, `function_type_clause_of_no_parameter.dz` |
