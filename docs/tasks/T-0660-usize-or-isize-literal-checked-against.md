---
id: T-0660
title: A usize or isize literal is checked against 64 bits on a 32-bit target
milestone: M18
status: done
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

## Done (2026-12-15)

`IntTy::range` takes the target's pointer width: 32 bits makes `usize` `0..=u32::MAX` and
`isize` `i32`'s range. The checker's callers (an enum's backing, a typed literal, a negated
one, a cast, a foreign constant) pass `ws.target.pointer_bits()`, so DZ0502 fires for the web
alone. `dz_c`'s `folded_int` wraps at the target's width as well (`fold_bits`): a
`usize` constant `3 - 5` is 4294967294 in the web's C, which `emcc` had warned about. Ties'
index keys use 32 bits on every target, which is sound on 64, so `dz_flow` does not need the
target. Tested by `dz_driver`'s `a_pointer_sized_literal_fits_the_target`, one program checked
for both targets, refused at three lines for the web and clean on the host, which stands for
the `typed/` and `typeerrors/` pair: the workspace corpus has no target of its own.
`hazards_arith` tests a pointer-sized type's last values under `#if POINTER_64`, and builds
for the web with no warning; three of its lines print 32-bit values there, for T-0502.

**Where the code is**

| What | Where |
|---|---|
| The range of each integer type | `crates/dz_hir/src/ty.rs` (`IntTy::range`) |
| DZ0502 for a typed literal, and for one past the default | `crates/dz_check/src/lib.rs` (`fits`, `untyped_past_default`) |
| The fold in the C | `crates/dz_c/src/lower.rs` (`folded_int`, `wrap_int`, `fold_bits`) |
| The test | `crates/dz_driver/tests/target.rs`, fixture `target_usize/` |
| The target | `crates/dz_project/src/lib.rs` (`Target::pointer_bits`), `crates/dz_driver/src/cfg.rs` |
