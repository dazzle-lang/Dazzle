---
id: T-1536
title: Compare and hash a list of numbers as bytes
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-28
---

`==` on a `List<T>` and its `hash` went an element at a time, through `T`'s own. For a number but a float, a `bool` or a `char` they
are now the bytes', compared by `memcmp` and hashed as text is (T-1535). LangArena's LZW encoder keeps its dictionary in a
`HashMap<List<u8>, i32>`.

Which types those are is `compared_by_bytes(T)`, which only `std` may ask, as `counted_across_threads(T)`: `T::is_trivially_copyable`
says too much, as a struct may have an `Eq` of its own, and `0.0 == -0.0`.

## Where the code is

| What | Where |
|---|---|
| The two | `impl Eq` and `impl Hash` for `List`, `as_bytes`, `crates/dz_project/src/std/collections/list.dz` |
| The question | `TypeQuery::ComparedByBytes`, `crates/dz_hir/src/lib.rs`; `compared_by_bytes`, `crates/dz_c/src/lower/operators.rs` |
