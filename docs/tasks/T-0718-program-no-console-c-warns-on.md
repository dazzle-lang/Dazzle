---
id: T-0718
title: A program of no console's C warns on Windows
milestone: M12
status: done
kind: bug
area: build
---

Found 2026-12-16, checking T-0538 on Windows, where it had not been built: written on Linux,
where `_WIN32` is not defined, so neither line below was compiled there. Invariant 7.

- **`WinMain`** (`crates/dz_c/src/lib.rs`) named `struct HINSTANCE__` first in its parameter
  list, which scopes the struct to it: cl warned C4115, clang `-Wvisibility`, GCC "declared
  inside parameter list", on every program of `console = false`. CI's Windows rows, clang
  and cl at `-Werror` and `/WX`, would have failed `every_example_builds` on `breakout`.
  Fixed by declaring `struct HINSTANCE__;` at file scope first.
- **`dz_say`** (`crates/dz_c/src/runtime.rs`), which T-0538 gave every panic's text, was
  declared `format(printf, 1, 2)`. MinGW's GCC takes `printf` there to mean the old msvcrt's
  format, which has no `%zu`, so `dz_rt.c` warned at `dz_panic_bounds` and `dz_panic_range`
  ("unknown conversion type character 'z'"), and failed at `-Werror`. Its C library prints
  `%zu` (checked), and declares its own `fprintf` `gnu_printf`; `dz_say` now does too under
  MinGW's GCC. Clang has no `gnu_printf` and keeps `printf`. No CI row builds with MinGW's
  GCC, so nothing but a hand run catches this one.

Checked: the `console` and `files` tests of `crates/dz/tests/run.rs` with `DZ_CC=cl` at `/WX`,
clang and gcc at `-Werror`, and the bundled TCC, all passing.

## Where the code is

| What | Where |
|---|---|
| `WinMain` | `crates/dz_c/src/lib.rs`, after the `main` it writes |
| `dz_say`'s format attribute | `crates/dz_c/src/runtime.rs` (`dz_say`) |
