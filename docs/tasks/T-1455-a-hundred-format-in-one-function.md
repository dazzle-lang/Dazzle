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
