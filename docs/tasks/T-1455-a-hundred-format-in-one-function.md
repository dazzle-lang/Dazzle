---
id: T-1455
title: cl takes most of a minute on a hundred `format!`s in one function, in a release build
milestone: M12
status: open
kind: feature
area: codegen
filed: 2026-12-28
---

What T-1211 left: a function with 50 `t = format!("{} {}", a, b)` takes `dz build --release --cc cl` 12 s and one of 100 takes 46 s.
Printing is cured. clang, gcc and the bundled TCC are not slow at it.

**The cause.** `Formatter::begin_arg` and `write_str` are `#[inline]`, and have the whole of `String::push_str` in them: the long text
with room, the growth, and the short text. For clang that is worth 5% to 15% of `frame` and `astar` (T-0217, T-1211).

**What may do:** `push_str` with only its first case written where it is called, a long text with room, and the rest a call. The short
text is what `words` and `expr` build, so `bench_ab` decides.

## Where the code is

| What | Where |
|---|---|
| `begin_arg`, `write_str` | `crates/dz_project/src/std/core/formatter.dz` |
| `push_str` | `crates/dz_project/src/std/text/string.dz` |

**Tried on 2026-12-28, and not taken.** What the task counts on is slower for clang. `push_str` with only the long text written where it is called took `cl` from 8.1 s to 3.7 for a hundred `format!`s and from 38 s to 8 for two
hundred, but `frame` ran 15% longer, `parse_then_build` 12% and `double_buffer` 8% (clang, `bench_ab`, 7 runs a side).

**It is the newest toolset's.** The same C, of 200 `format!`s, by hand with `/O2 /GL`: 43 s with 14.50, 3.4 s with 14.38. T-1307's cure is not the cause: 37 s with it. `#pragma inline_depth` before the function changes nothing.
What is left to try is a function of the compiler's own for `begin_arg`, a call, in a function with many placeholders and for `cl` alone; or to wait for a toolset that is right, as T-1307 does.
