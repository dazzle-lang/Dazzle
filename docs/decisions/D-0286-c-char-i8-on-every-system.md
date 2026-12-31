---
id: D-0286
title: C's char is i8 on every system
status: decided
---

**Decided by the user, 2026-12-31**: "I obviously want the same result everywhere."

C leaves it to each system whether a plain `char` has a sign. It has none on ARM Linux, and one on Windows, macOS and x86-64 Linux. A
header's `char *` was `^mut u8` there and `^mut i8` elsewhere, so a program had to be written twice (T-1610).

It is `i8` everywhere. Where C has it otherwise, every C and C++ compiler that `dz` runs is given `-fsigned-char`, and so is libclang as it reads a
header, so a value read in C, in a library's own code, and in a header's constant is the same as on a PC. Nothing of how a `char` is passed changes,
so a library that somebody else built can be linked.

Not taken: a type of its own, as Rust's `c_char`, which leaves it to each program to be right on both.
