---
id: T-1616
title: A one-line change writes all that a build keeps again
milestone: none
status: open
kind: feature
area: build
filed: 2026-12-31
---

In a project of 100 modules and 51,000 lines, `dz build` after a change to one module took 0.85 s by Cranelift, 0.76 by TCC and 0.86 by clang
(Windows, T-1613). The compiler behind them hardly shows, since most of the time is `dz`'s own and is the same for all three (the user asked why, 2026-12-31).

The steps of such a build by Cranelift, in ms, the third of three edits, **with the test suite running beside it**, so only what they are to each other counts:

| Step | ms | What it does for one changed module |
|---|---|---|
| build stamp | 244 | writes all it keeps for the next build, whole: `pieces`, 32 MB, and `code`, 14 MB |
| cranelift | 139 | compiles what changed, and writes one object of the whole program, 17 MB |
| placement | 120 | |
| lower | 93 | |
| type check | 89 | |
| lex and parse | 57 | |
| manifests | 46 | reads a hundred |
| link | 31 | |
| ownership | 25 | |
| all | 888 | |

TCC keeps an object for each module, and so writes one. That is why Cranelift's build is no faster here, though it is from clean (2.46 s against 3.39).

What to try, in this order, measuring each on a quiet machine:

1. What is kept, in a file for each module, or added to at the end, so an edit writes what it changed.
2. An object for each module by Cranelift, linked together, for the same reason.
3. Why placement, lowering and type checking take this long where one module changed: how much is work on the others, and how much is reading what was kept.

A reload of `dz dev` goes through the same steps, but for what the staying compiler has in memory (T-1596, T-1611). It must get no slower.
