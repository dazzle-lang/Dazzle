---
id: T-1538
title: Use Windows' own mathematics under MinGW's GCC
milestone: M12
status: done
kind: bug
area: runtime
filed: 2026-12-28
---

**What was wrong.** On Windows, MinGW's GCC links its own `exp`, `log`, `sin`, `cos`, `pow`, `atan2` and `fmod`, written for the old
floating-point unit. They are slow, and far from zero they are wrong: `(1e22).sin()` was 0.4626 where every other compiler says -0.8522.
`dz` takes `cc` first on the path, so a Windows with MSYS2 got these. Found by LangArena's neural network, whose time is mostly `exp`.

**What was done.** Under that one compiler, `dz_rt.h` declares each of the seven, and its `float` twin, again with another name for the
linker, and the runtime's function of that name calls Windows' own, from `ucrtbase.dll`. It is found the first time it is called. A macro would have been
shorter, but would take a trait's method called `log` too.

Measured apart from a program, GCC 14.2 `-O2`, a call of each, before and after:

| Function | Before | After |
|---|---|---|
| `exp` | 38.7 ns | 4.0 ns |
| `sin` | 30.6 ns | 2.2 ns |
| `cos` | 34.0 ns | 2.1 ns |
| `pow` | 64.5 ns | 10.8 ns |

Of the others asked, `tan`, `asin`, `acos`, `atan`, `log10`, `sinh`, `cosh`, `tanh` and the roundings are as fast as Windows' already.
`log2` is not, 17 ns against 5, and is left: only `ucrtbase.dll` has it.

## Where the code is

| What | Where |
|---|---|
| The other names | `DZ_WIN_MATH`, `crates/dz_c/src/runtime/dz_rt.h` |
| The calls of Windows' | `dz_win_math`, `crates/dz_c/src/runtime/natives.c` |
| The test | `far_and_special`, `tests/run/math` |
