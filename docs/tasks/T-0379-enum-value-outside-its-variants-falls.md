---
id: T-0379
title: An enum value outside its variants falls through switch and reads an uninitialised result
milestone: M7b
status: open
kind: bug
area: interop
---

**Needs no input:** the fix below is decided by the spec as it stands. Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** C or C++ can return an enum value none of its variants has, and a
`switch` on it falls through every case, leaving its result unset:

```cpp
enum class Color { Red = 1, Green = 2, Blue = 3 };  Color bad_color();  // returns 9
```

```dz
let n = switch hz::bad_color() { case Red { 1 } case Green { 2 } case Blue { 3 } }
println!("{}", n)    // 0 with clang, 32577 with gcc: `int32_t n; switch (c) { case 1: … }`, no default
```

The same holds for a C enum and for one read from a C union.

**The fix.** `dz_c` gives every exhaustive `switch` over an enum a `default:` that panics,
"`9` is none of `Color`'s variants", at the switch's location. For a Dazzle enum the
default is unreachable and the C compiler drops it; for an imported one it is the check.

## Where the code is

| What | Where |
|---|---|
| A switch lowered | `crates/dz_c/src/lower.rs`, the `Switch` arm |
| A panic with a location | `crates/dz_c/src/runtime.rs` |

**Done when** the probe panics with that message under every compiler, and `tests/run/cpphazards` has it behind a flag.
