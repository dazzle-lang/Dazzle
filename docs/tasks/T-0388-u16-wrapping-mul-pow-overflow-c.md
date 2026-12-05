---
id: T-0388
title: u16 wrapping_mul and pow overflow C's int
milestone: M12
status: done
kind: bug
area: codegen
---

**Done (2026-12-05).** `num_call` computes every helper of a type under 32 bits in
`uint32_t` (`pow`, `wrapping_*`, and the result of `checked_*` and `saturating_*`), as
`*` does, and casts back through the unsigned type of the width. The probe prints `1 1`
clean under UBSan; `tests/run/hazards_arith`'s `narrow_methods` calls each helper at 8 and
16 bits, `i16`'s `checked_mul(-181, -181)` among them, which overflowed `int` too.

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.**

```dz
fn id(x: u16) -> u16 { return x }
fn main() { let a = id(65535); println!("{} {}", a.wrapping_mul(a), a.pow(2)) }
// UBSan: signed integer overflow: 65535 * 65535 cannot be represented in type 'int'
```

`crates/dz_c/src/num.rs` multiplies `uint16_t`s, which C promotes to `int`. The `*`
operator already goes through `uint32_t` and is right.

**The fix.** In `num.rs`, every helper for a width under 32 bits (`pow`, `wrapping_*`, and
the result of `checked_*` and `saturating_*`) computes in `uint32_t`, as `*` does.

## Where the code is

| What | Where |
|---|---|
| The integer helpers, and `w`, the type they compute in | `crates/dz_c/src/num.rs`, `num_call` |

**Done when** the probe prints `1 1` clean under UBSan, and `hazards_arith` covers each helper at 8 and 16 bits.
