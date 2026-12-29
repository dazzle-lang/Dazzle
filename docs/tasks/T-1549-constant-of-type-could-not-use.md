---
id: T-1549
title: A constant of a type could not use the type's private ones, nor Self
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-29
---

`struct H { const M: i32 = 6  const D: i32 = H::M * 7 }` was refused, `H::M` "is not visible here" (DZ0506), though it is written in `H`; and `Self::M` there was "must be a constant" (DZ0553), public or not, though §7.3 says that
`Self::` reaches a type's constants inside the type. A field's default, a parameter's, a field's array length and a method could each do both: only the value of another constant was checked as if it were written outside
any type.

A constant whose value has an error of its own is now not said to be no constant as well: `Self::M` for an `M` the type does not have was two errors.

Left as it is: a constant a type inherits is not reached by `Self` (DZ0305), and a constant needs its type written where its value names one of a type, `const X: i32 = H::M` (DZ0521), which `dz fix` writes.

## Where the code is

| What | Where |
|---|---|
| The value's check | `crates/dz_check/src/check/decls.rs`, `MemberKind::Const` |
| The test | `Atlas` and `Point` in `tests/run/self_members` |
