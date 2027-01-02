---
id: D-0063
title: Integer overflow
status: decided
---

**A sum that does not fit its type stops the program in a debug build, and wraps in a release one**
(2027-01-01, r567), the owner's words: "overflows should be errors. I think on game dev that is the way
to go", and, once its cost in a release build was measured, "ok yes, release has no overflow, the
performance degrades a lot". It is what Rust does.

- **Stops**: `+`, `-`, `*`, a unary `-` and `MIN / -1` of an integer, in every build but `--release` and
  `--shipping`, by Cranelift and through C alike. The panic says both numbers and the line, and names
  the method for a wrap that is meant.
- **`[build] check_overflow = true`** has a release build stop too. In the program's own manifest it holds
  for the whole program, its dependencies and `std`'s generics included; in a dependency's, for that
  module's code alone. A sum is then checked in release where the program or the module that wrote it says
  true. The owner's: "if the module has explicitly turned on to check overflow, then I guess it's fine for
  that module to have checked overflow while the rest doesn't, right? Otherwise, it could have issues if we
  turn it off." `false` is the same as no line, and turns nothing off.
- **Whose code a sum is**: the module of the function it is written in. A generic function is its writer's,
  whoever makes it for a type, and so are a closure and a field's or a parameter's default. What a macro
  makes is a part of the function that invokes it, so it is on the side of the module the invocation is in.
- **A sum of constants that does not fit is an error** in every build (`DZ0942`, T-1639).
- **As they were**: `as`, a shift's count, `MIN % -1`, which is 0, and what is documented to wrap:
  `wrapping_add` and its like, `abs` of the most negative value, `pow`, an `Atomic`'s sums.
- **No exception for a module made for Dazzle 0.6**, the owner's: "It should check in everywhere or just on
  the game." One that wraps on purpose says `wrapping_add` from 0.7 on, as the message at the stop says.

**Why not in a release build too**, which was what was wanted first. Measured on Windows, `--release`, each
program with a check on every sum and without (the whole table, and how it was made, are in T-1640):

| Program | clang | gcc | A debug build, by Cranelift |
|---|---|---|---|
| `sum_scores`, adding up a list | 5.0 times as long | 6.4 times | +39% |
| `multiply_ints` | 2.2 times | +85% | +50% |
| `battle_i32`, the nearest enemy of each of 4000 units | +49% | +34% | -1% |
| `double_buffer` | +26% | +32% | +5% |
| `ecs_frames` | +13% | +37% | +2% |
| `astar` | +13% | +9% | +13% |
| `json` | +10% | +6% | +8% |
| `raytrace` | 0% | -2% | +3% |

Neither compiler vectorises a sum that may stop, and the processor takes only so many branches at once.

**The two builds can differ**, then, where a sum does not fit. Neither can reach outside a list for it,
since an index is checked in both.

**Before r567 it wrapped in every build** (T-0129, D-0094 point 5), as in Java and C#, and hashing code
relied on it. That was "what every mainstream language but Rust and Swift does".
