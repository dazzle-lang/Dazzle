---
id: T-1197
title: `tools/fuzz_layout.py`: random C structs held to C
milestone: M22
status: done
kind: feature
area: interop
filed: 2026-12-24
---

The generator the audit of 2026-12-24 wrote for one sitting, kept: random C structs whose size, alignment and members are compared
between Dazzle and C, given by value, through a callback, and from an array. Packed structs, which T-1183 made C's own, were added.

## Where the code is

| What | Where |
|---|---|
| the generator and the runs | `tools/fuzz_layout.py` |

**Done** (2026-12-25). 24 programs of 25 structs (seeds 100 to 123) were right with clang, GCC and `cl`, debug and release.
