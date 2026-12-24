---
id: T-1082
title: `Error("…")` is told of the ownership check, not of `error("…")`
milestone: none
status: done
kind: bug
area: diagnostics
filed: 2026-12-24
---

Found while writing an example for the website, 2026-12-24. `return Error("{} is odd", n)` was
`DZ0436`, "the ownership check cannot follow this: the callee's signature is unknown", with a help
about views and `unsafe`. The checker said nothing itself: `Error` is in scope as a built-in type is,
but has been `std`'s struct since T-0617, so neither rule for a type used as a function saw it.

It is `DZ0503` now, whose help is to write `error("…")`. The help for a struct with no constructor
told the reader to call its constructor, and says that it has none; and `SourceLocation(…)` was told
to convert with `as`, and is told of `#location`. Test: `tests/errors/error_called_as_a_type.dz`.

## Where the code is

| What | Where |
|---|---|
| A type's name where a value is wanted | `path` and `not_a_value` in `crates/dz_check/src/check/paths.rs` |
