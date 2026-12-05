---
id: T-0391
title: An integer literal of 2^63 or more under as makes the C warn
milestone: M12
status: done
kind: bug
area: codegen
---

**Done (2026-12-05).** `int_literal` writes any value past `i64`'s range as `UINT64_C(…)`,
whatever type the literal has, so `as` casts an unsigned constant. `hazards_arith`'s
`big_literals` has both literals and the array, warning-clean under clang and GCC.

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** Invariant 7:

```dz
fn main() { let b = 18446744073709551615 as u64; let e = 9223372036854775808 as u64; println!("{} {}", b, e) }
// clang: integer literal is too large to be represented in a signed integer type
```

Also in an array, `[18446744073709551615 as u64, 1]`; `let a: u64 = 18446744073709551615`
is clean.

**The fix.** `dz_c` writes an integer literal that is the operand of `as` with the
target's type, `UINT64_C(…)`, as it does a typed one.

## Where the code is

| What | Where |
|---|---|
| Integer literals lowered | `crates/dz_c/src/lower.rs`, `int_literal` |

**Done when** the probe builds warning-clean under clang and GCC, in `hazards_arith`.
