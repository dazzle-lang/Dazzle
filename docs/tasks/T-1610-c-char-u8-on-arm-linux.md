---
id: T-1610
title: C's char is u8 on ARM Linux and i8 elsewhere
milestone: none
status: open
kind: feature
area: interop
filed: 2026-12-31
---

C leaves it to each system whether a plain `char` has a sign. It has none on ARM Linux (a Raspberry Pi, a phone), and one on Windows, macOS and
x86-64 Linux. A header read there gives `char *` as `^mut u8`, and `^mut i8` everywhere else, as spec §15.2 has a number's type be the one it is on
the target. So a program that passes a `^mut i8` to a function that takes `char *` is refused on ARM Linux (`DZ0501`), by either backend. Found by the
first run of `tests/run/cinterop` there (T-1064), which CI leaves out until this is settled.

Text a C function only reads is not concerned: `const char *` is `^cstr` on each.

**To decide** (the user's), as it is the language's:

- **`char` is `i8` on every system** (recommended). A program is then the same on each. The C that calls the library casts, as it does already where `int8_t` is not
  `char`. A `char` of 200 read there is -56, as it is on a PC.
- A name of its own, as Rust's `c_char`, which is `i8` or `u8`. What is right on each system is then up to whoever writes the program.
- As it is.
