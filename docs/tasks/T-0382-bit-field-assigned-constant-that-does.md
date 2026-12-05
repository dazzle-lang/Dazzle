---
id: T-0382
title: A bit-field assigned a constant that does not fit makes the C warn
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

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
| A constant that does not fit | `crates/dz_check/src/check.rs`, DZ0502 |

**Done when** the probe is refused at both lines, and a run-time value truncates, in `tests/run/cpphazards`.
