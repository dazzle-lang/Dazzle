---
id: T-1302
title: The random programs put a call that frees beside what refers to the memory
milestone: M22
status: done
kind: feature
area: tests
filed: 2026-12-25
---

`tools/fuzz_mix.py` missed T-1300 in several hundred programs: it wrote an index as a number, a local or a sum. It has a
statement now, `one_expression`, that makes a slice, a reference or an element, and in the same expression runs a call that grows or
replaces the list: as an index, a bound, an operand, an argument, a part of a tuple, an array, a view struct, a loop's range.

On the compiler before T-1300 it finds that bug in its second program; after it, nothing.

## Where the code is

| What | Where |
|---|---|
| The statement | `Gen.one_expression`, `tools/fuzz_mix.py` |
| The calls that free | `grown`, `grown_lists`, `replaced`, in its prelude |
