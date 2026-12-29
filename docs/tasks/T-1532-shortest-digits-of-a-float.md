---
id: T-1532
title: Write a float in a few multiplications
milestone: M12
status: done
kind: feature
area: runtime
filed: 2026-12-28
---

**What was slow.** `{}` of an `f64` tries up to 22 powers of ten, five divisions each, and past those goes to numbers of 48 words
(T-0341). LangArena's `Json::Generate`, which prints 60,000 of them a pass, took nine times what Rust takes.

**What was done.** The digits come from Giulietti's Schubfach: three products of 64 by 128 bits and a table of 617 powers of ten, 10 KiB in a
program that prints a float. The digits are the same, the shortest that read back and of those the closest.

Measured apart from a program, clang -O2, the old against the new:

| Numbers | Before | After |
|---|---|---|
| `f64`, eight decimals | 93 ns | 48 ns |
| `f64`, all 17 digits | 483 ns | 46 ns |
| `f32` | 50 ns | 31 ns |

Checked against the old code on 90 million numbers, `f64` and `f32`: any bits at random, eight decimals, fractions of 2^53, and every
power of two with the three values on each side of it. None differs.

## Where the code is

| What | Where |
|---|---|
| The digits and their table | `crates/dz_c/src/runtime/digits.c` |
| Where the point goes | `dz_shortest_fixed`, `crates/dz_c/src/runtime/natives.c` |
| A set number of decimals, `{:.2}` | `dz_fixed_fast`, the same file |
