---
id: T-0987
title: A value lent in a while condition is dropped only on the last pass
milestone: M22
status: done
kind: bug
area: codegen
filed: 2026-12-23
---

Found by `tools/fuzz_mix.py` (T-0984).

```dz
while id_of(&make(k)) < limit { … }
```

Each pass makes a value and puts it where the last pass's was, which was never dropped: only the last of
all was, so what they own leaked.

**Done** (2026-12-23): a pass drops the last pass's before it makes its own, so what a condition lends
lives until the condition runs again, or to the end of the block (spec §6.5). Test:
`tests/run/branch_lent`.

## Where the code is

| What | Where |
|---|---|
| a lent value's place, its flag and its drop | `held`, `crates/dz_c/src/lower.rs` |
| a loop's condition | `StmtKind::While` in `stmt_inner`, the same file |
