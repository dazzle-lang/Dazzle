---
id: T-0660
title: A usize or isize literal is checked against 64 bits on a 32-bit target
milestone: M18
status: open
kind: bug
area: checker
---

**Found 2026-12-15**, running the run corpus for the web (T-0501). `tests/run/hazards_arith`
gives a `usize` the value 18446744073709551615 and an `isize` 9223372036854775806. On the web,
where both are 32 bits, the checker accepts them, and `emcc` warns that the C truncates them
(`-Wconstant-conversion`): generated C with a warning, invariant 7 broken, and a value
silently not the one written.

**What is wrong.** `IntTy::range` gives `isize` and `usize` the range of `i64` and `u64`
whatever the target ("64-bit is the only target so far"), so DZ0502, a literal that does not
fit its type (spec §2.5), never fires for them on 32 bits. T-0499's log named this as left
for the first 32-bit build.

**What it would take.** The range of a pointer-sized type from the target's pointer width
(`Target::pointer_bits`, kept on `Workspace::target`): every caller of `IntTy::range` that
judges a literal or folds a constant asks with the width, so the checker needs the target. A
case in `typeerrors/` built for the web, beside its `typed/` twin that fits. Then
`hazards_arith`'s two lines are host-only, which T-0502's runner records.

**Where the code is**

| What | Where |
|---|---|
| The range of each integer type | `crates/dz_hir/src/ty.rs` (`IntTy::range`) |
| DZ0502 for a typed literal, and for one past the default | `crates/dz_check/src/lib.rs` (`fits`, `untyped_past_default`) |
| The target | `crates/dz_project/src/lib.rs` (`Target::pointer_bits`), `crates/dz_driver/src/cfg.rs` |
