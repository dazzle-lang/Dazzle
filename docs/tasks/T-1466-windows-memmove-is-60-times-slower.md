---
id: T-1466
title: Windows' memmove is 40 to 60 times slower for a small step down
milestone: M12
status: done
kind: feature
area: std
filed: 2026-12-27
---

The `memmove` of Visual Studio 2022's C library (14.38), which a program is linked with, copies more than 8 KiB to a place less than 64 bytes below it with `rep movsb`, a byte at a time: 10 KB
take 2.2 us, where 8 KB take 0.05 and the one in Windows' own `vcruntime140.dll`, which Rust uses, takes 0.06. That is what `remove_at(0)` does in a list of more than 2,000 numbers, and
taking a character out of a long text.

`memmove` is lowered to the runtime's `dz_memmove`, which on Windows makes such a move 4 KiB at a time, each of which the library does quickly. Elsewhere it is `memmove`.

5,000 numbers put in at the front of a list, then taken out from there: 11.83 ms before, 0.86 after, 0.83 in Rust. Windows, i5-13500, clang, release, the least of 7 runs with the sides taken in turn.

## Where the code is

| What | Where |
|---|---|
| the move | `crates/dz_c/src/runtime/dz_rt.h`: `dz_memmove`; `crates/dz_c/src/lower/builtins.rs` |
| the test | `tests/run/list_shifts` |
