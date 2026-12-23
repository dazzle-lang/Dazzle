---
id: T-0986
title: A value lent on a branch is dropped after its memory is freed
milestone: M22
status: done
kind: bug
area: ownership
filed: 2026-12-23
---

Found by `tools/fuzz_mix.py` (T-0984). **Critical**: safe code that reads freed memory, and old.

```dz
let v = if n == 1 { id_of(&make(1)) * 2 } else { 0 }
```

A value lent with `&` lives to the end of the block its statement is in (spec §6.5), and the last line of
a branch whose value is used is part of the statement around the branch (T-0138). The C kept and dropped
it so. Its memory was placed in the region of the branch's own block, which is freed as the branch ends,
so the drop read freed memory: a crash, where the type's `drop` reads what it owns. The same for a
`switch`'s case, an `or { … }` and a block's value.

**Done** (2026-12-23): what is lent there is placed in the block the statement is in; in a `while`'s
condition, on the heap, as whatever else a condition makes. Test: `tests/run/branch_lent`, which crashed
at its first line.

The region check did not refuse the placement, which is what it is for: it follows the values, and does
not look at a drop that a branch leaves to the statement around it.

## Where the code is

| What | Where |
|---|---|
| where a value nothing keeps is placed | `temporary` and `lent_from_branch`, `crates/dz_flow/src/placement.rs` |
| where the C keeps and drops it | `held`, `crates/dz_c/src/lower.rs` |
| what a branch leaves to be dropped, in the check | `hoisted`, `crates/dz_flow/src/ties/body.rs` |
