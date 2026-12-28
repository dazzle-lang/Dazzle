---
id: T-1457
title: A list of lists of lists takes four times as long to check for each level
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found with T-1456. `List<List<…<String>>>` with 8 levels took 0.4 s in the ownership check, 12 levels did not end in
12 s. Whether a type has a trait was answered from every trait it has, and each of those of a `List`, `Clone`,
`Eq`, `Format`, `Hash`, asks the same of what it holds.

**Done 2026-12-28.** Only the implementations of the trait asked about, or of one that requires it, are looked
at.

| What | Where |
|---|---|
| Whether a type has a trait | `TypeTable::implements` and `requires`, `crates/dz_check/src/impls.rs` |
| Test | `tests/run/nested_deep` |
