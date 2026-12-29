---
id: T-1553
title: A flush of a file after a read lost the place in it
milestone: M12
status: done
kind: bug
area: std
filed: 2026-12-29
---

`File::flush` between two reads of a file opened `.ReadWrite` made the second read bytes that were not the next ones, or none, with no error: one byte read, a flush, and a read after it gave nothing, at the end of a file of five bytes.
It is what C leaves undefined: `fflush` is for a stream last written to (C11 7.21.5.2). Windows' older C library, which TCC links and so what an install of Dazzle builds with, throws away what it had read ahead, and goes on from there.
With clang, whose library is the newer one, it was right.

`flush` hands over only what a write left. `turn` already kept which of the two came last, for C's other rule of the kind (7.21.5.3).

`tools/fuzz_std.py` found it, in the first forty programs with its new kinds of case: `rcs` and `trees`, `Rc`s and `Weak`s against counts kept in Python; `channels`, both ends on one thread; `durations`; `paths`; `files`, a folder against
a `dict` and an open file against a `bytearray`; `random`. 136 programs of them, on TCC, gcc, cl, AddressSanitizer and the heap, found nothing else.

## Where the code is

| What | Where |
|---|---|
| The flush | `flush` in `crates/dz_project/src/std/io/file.dz` |
| The test | `read past a flush` in `tests/run/files` |
| The cases | `rcs_case` to `random_case` in `tools/fuzz_std.py` |
