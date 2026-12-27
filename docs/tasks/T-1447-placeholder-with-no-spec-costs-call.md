---
id: T-1447
title: A placeholder with no spec costs a call since 0.6
milestone: M22
status: done
kind: bug
area: std
filed: 2026-12-27
---

`frame` of the bench suite, which makes 1.5 million labels with `format!("{} {}/100", …)`, took 5.4% longer on Windows as 0.6 built it than as 0.5.0 did: 208 ms and 219. The other 21 rows took what they took. No one change did it: of
80 `dz` built between the two, each a little slower than the one before, none stands out.

What grew is `Formatter`, by the sides of a width (r390), a long number padded before it (T-0977) and the log (r382), and what it grew by was paid by a `{}` that asks for none of it:

- **`write_number` asked for the side of a width twice before asking whether there is a width.** It asks that first now.
- **Dropping a formatter became a call**, since what sends a stream's text out also knows the log's line. A formatter of `format!` holds nothing to send: only that question is written where it is dropped, `flush`, and the rest is
  `flush_held`.
- **`finish` set the spec back**, which nothing reads after it.
- **`set_spec` read an empty spec as it reads any.** It says that nothing is asked for, and `read_spec` reads what is not empty. A macro's spec is a literal, so the C compiler leaves the question out.

| `frame` | before | after | 0.5.0 |
|---|---|---|---|
| Windows, clang, median of 21 in turn, ms | 218.0 | 211.0 | 204.9 |
| Linux, clang, instructions of 60 frames, millions, before `finish` | 296.2 | 287.9 | 290.9 |
| the same, of the whole run | | 2828.0 | 2845.3 |

What is left on Windows, 2.9%, is within what two builds of one program differ by there (3%), and Linux counts fewer instructions than 0.5.0's.

## The rest of the suite, against 0.5.0

**Instructions on Linux are within 1% of 0.5.0's in 20 of the 22 rows.** Past it are `ecs_frames fresh buffered` and `kept buffered`, 1.5% more, whose time is the same on both systems (0.997 and 1.017 on Linux, 1.006 and 1.002 on
Windows). `expr` counts 1.6% fewer. Not looked into; the C of the two is not compared here.

On Windows `astar` was 1.4%, 3.3% and 2.4% slower in three runs and `words` 0.7% faster and 3.8% slower in two, with instructions that did not move on Linux (0.999 and 1.001): what the clock says there of one run is worth 3%.

## Where the code is

| What | Where |
|---|---|
| all three | `crates/dz_project/src/std/core/formatter.dz`: `write_number`, `flush`, `set_spec` |
