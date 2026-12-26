---
id: T-1353
title: A tuple, an array, an optional or a view struct with a container of views may not be dropped after the views died
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

RV-26 of the audit. Valid code, refused (`DZ0413`, "dropped after"): `let q: List<&i32>`, `let h = (q, 1)`, then a kill of what `q` views. `[q]`, `H{ q: q }` and an optional are the same.
A container of views reads nothing it holds when dropped (§6.7).

## Built

Whether a drop reads what is viewed is asked of each part of a tuple, an array and an optional, and of each field of a view struct that has no `drop` of its own or of a base. Where one
of them reads, as a view struct with a `drop` does, the whole does. A type parameter, a trait's value, a union and a C++ object are taken to read, as before.

Two expected errors of `tests/flow` are gone with it, each a value that only holds views, "dropped after" a kill. The same function still has the error at the use it was there for.

## Where the code is

| What | Where |
|---|---|
| what a drop reads | `drop_reads_views` in `crates/dz_flow/src/ties/body.rs` |
| the tests | `tests/errors/drop_of_a_value_that_holds_a_reader.dz`, `tests/run/drop_of_what_holds_views` |
