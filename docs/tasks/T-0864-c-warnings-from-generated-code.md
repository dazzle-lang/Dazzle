---
id: T-0864
title: C warnings from generated code
milestone: M4
status: done
kind: bug
area: codegen
filed: 2026-12-22
---

From the audit of 2026-12-22, [AUD-52](../audit-2026-12-22.md#aud-52): **low**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/glue.rs`, about line 1455
- `random.dz`, about line 30
- `scope_arena.dz`, about line 329

## Done (2026-12-23)

- **Braces around a scalar**: `zero_elem` (`crates/dz_c/src/glue.rs`) knew the numbers and pointers, and not an
  enum, a function pointer or an optional that is one pointer. A pointer to a trait, which is two words, had too few.
- **gcc under the sanitizers**: `dz_unreachable()` was written in two ways, and what tells whether a body ends knew
  one of them, so a frame was unlinked after the other and gcc saw a way to the end. `Expr::unreachable` is now the
  only one. The warnings show at `-O0` with `-fsanitize=address,undefined`.
- **`-Wno-psabi`** for gcc (`crates/dz/src/cbuild.rs`).

Test: `tests/run/default_arrays`, which `run.rs` fails on any C warning. The sanitizer one was checked by hand, by
compiling `std.c` alone with gcc 14 on Windows, which has no sanitizer library to link: four warnings before, none after.
