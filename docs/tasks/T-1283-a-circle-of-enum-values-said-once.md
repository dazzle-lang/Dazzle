---
id: T-1283
title: Enum values that need each other were reported once for each
milestone: M12
status: done
kind: bug
area: diagnostics
filed: 2026-12-25
---

`enum E { A = E::B as i32, B = E::C as i32, C = E::A as i32 }` was three `DZ0929`, one mistake said three times, and a
value outside the circle that needs one of it, `enum F { X = E::A as i32 }`, was a fourth: `X` does not need itself.

**Done** (2026-12-25): a circle is noted where the folder meets it, with the values in it, and said at the first variant
whose own value is checked. The help names the others: "`E::A` needs `E::B`, which needs `E::C`, which needs `E::A`".
What only needs a value of the circle says nothing. Two circles are two errors, in one enum too. A circle through
constants and a type's constants is followed the same way.

**Left:** an array's length that needs a value of a circle is `DZ0501` besides, at the length.

## Where the code is

| What | Where |
|---|---|
| Finding a circle | `crates/dz_check/src/constants.rs`, `named_const`, `Circle` |
| Saying it | the same file, `report_value_circle`, from `variant_number` |
| The same for values that are run | `crates/dz_check/src/cycles.rs` |
| Tests | `tests/errors/enum_values_in_a_circle.dz`, `enum_value_refused.dz` |
