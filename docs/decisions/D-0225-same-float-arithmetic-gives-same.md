---
id: D-0225
title: Whether the same float arithmetic gives the same bits everywhere
status: decided
---

**Decided by the user, 2026-12-24: it does, once its cost is measured** (spec §5.1). Raised by the game
audit of that day, [GAME-02](../audit-game-2026-12-24.md#game-02): a loop of `3.9 * x * (1 - x)` printed
`0.5204852` with GCC and `0.20339713` with clang, where the processor can round `a * b + c` once.

Every C compiler is told not to join the two steps, for Dazzle's own code. It is what Rust, Go on x86, C#
and Java do; C leaves it to the compiler, and clang and GCC choose differently.

**What it costs** is in T-1080: nothing on x86-64 as programs are built today, since the instruction is
used only where a build names a processor that has it, and up to 5% in one program of three where one
does. ARM always has it, and was not measured.

**Not promised**: `sin`, `cos`, `exp`, `pow` and their like, which are the system's C library's. Giving
the same bits there takes `std` its own, and nobody has asked for it yet but the game, which wrote its own.
