---
id: T-1482
title: Arithmetic in a shift's count is held to the type of what is shifted
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs, writing a savegame's bytes. Refused, `DZ0514`:

```dz
let bits: u32 = 0x01020304
for i in 0..4 {
    w.byte((bits >> (8 * i)) as u8)       // `*` cannot mix `u32` and `i32`
}
```

`bits >> i` and `bits >> (i * 8)` were accepted, so the order of the factors decided. §11.1: a shift's count is any integer,
apart from what it shifts (T-0535). `<<=`, `>>=` and a constant's value, `1u64 << (32 + K)`, did the same.

**Done** (2026-12-27): a count that is arithmetic with a type of its own is read without the shifted value's. One of literals alone
still takes that type.

## Where the code is

| What | Where |
|---|---|
| which counts take the type | `types_count` in `crates/dz_check/src/check/operators.rs`, asked there and in `check/stmts.rs` |
| a constant's | `fold_binary` in `crates/dz_check/src/constants.rs` |
| the test | `tests/run/shift_counts` |
