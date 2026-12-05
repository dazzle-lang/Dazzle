---
id: T-0382
title: A bit-field assigned a constant that does not fit makes the C warn
milestone: M7b
status: done
kind: bug
area: interop
---

**Done** (2026-12-05, r205). The importer keeps a bit-field's width, `Field::width`,
which becomes `FieldSig::bit_width`. The checker folds a value assigned to one, or given for
one in a literal (`const_int`), and refuses one outside the width's range for the field's
signedness with DZ0502 (`check_bitfield_constant`). A value known only at run time truncates,
as C does: `b.s = hz::takes_int(7)` reads back -1 in `tests/run/cpphazards`. Tested by
`bitfield_constant_assigned` and `bitfield_constant_literal` in
`cpp_interop_hazards_are_refused`. A compound assignment, `b.u += 20`, is not checked: C
does not warn on it either.

**What is wrong.**

```cpp
struct Bits { int s : 3; unsigned u : 4; bool b : 1; };
```

```dz
let mut b = hz::Bits{ s: 3 }
b.s = 7
b.u = 20      // prints -1 and 4; clang -Wbitfield-constant-conversion, gcc -Woverflow
```

The C warns, which breaks invariant 7.

**The fix.** The checker checks a constant assigned to, or given in a literal for, a
bit-field against its width and signedness, DZ0502 as for any constant that does not fit.
A value known only at run time truncates as C does; §15.2's bit-field row says so (T-0362
imported them).

## Where the code is

| What | Where |
|---|---|
| Bit-fields imported | `crates/dz_cppimport/src/clang.rs` (T-0362); the field's width in `lib.rs` |
| A constant that does not fit | `crates/dz_check/src/check.rs`, `check_bitfield_constant`, called from the assignment and `struct_literal` |

**Done when** the probe is refused at both lines, and a run-time value truncates, in `tests/run/cpphazards`.
