---
id: T-0818
title: A struct that holds itself by value crashes the compiler
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-41](../audit-2026-12-22.md#aud-41): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/lib.rs`, about line 1227

**Done** (2026-12-23, r337): `DZ0928`, asked once every signature of a layer is known and before
anything asks what a type holds (`crates/dz_check/src/contain.rs`). It follows fields through
optionals, arrays, tuples, a union's payloads and generic types at their arguments, names the field to
change and, where there is more than one, the way round. A generic type that holds a larger instance of
itself, `Tree<[2]T>` in `Tree<T>`, is one too. That field then holds the error type, so what comes
after goes round no more, and says nothing more of it: a field whose type is an error is no longer
also a missing field in a literal (`DZ0512`).

`tests/errors/holds_itself_*`, one for each shape, and `tests/workspace/typed/src/holds_others.dz` for
the types that only look the same. `Self` in a field's type is T-0925.
