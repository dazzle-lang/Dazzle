---
id: T-1610
title: C's char is u8 on ARM Linux and i8 elsewhere
milestone: none
status: done
kind: feature
area: interop
filed: 2026-12-31
---

C leaves it to each system whether a plain `char` has a sign. It has none on ARM Linux (a Raspberry Pi, a phone), and one on Windows, macOS and
x86-64 Linux. A header read there gives `char *` as `^mut u8`, and `^mut i8` everywhere else, as spec §15.2 has a number's type be the one it is on
the target. So a program that passes a `^mut i8` to a function that takes `char *` is refused on ARM Linux (`DZ0501`), by either backend. Found by the
first run of `tests/run/cinterop` there (T-1064), in CI.

Text a C function only reads is not concerned: `const char *` is `^cstr` on each.

**`char` is `i8` on every system** (the user, [D-0286](../decisions/D-0286-c-char-i8-on-every-system.md)), by `-fsigned-char`, which GCC, clang and TCC all have:

| Where | What |
|---|---|
| `arguments` in `crates/dz_cppimport/src/clang.rs` | how a header is read |
| `CHAR_HAS_SIGN`, `command`, `cmake_command` in `crates/dz/src/toolchain.rs` | every compiler that is run, and CMake's |

`a_char_has_a_sign_on_every_system` reads a header as ARM Linux does, on any system, and CI runs `cinterop` there.
