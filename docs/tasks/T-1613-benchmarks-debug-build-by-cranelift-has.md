---
id: T-1613
title: Benchmarks: a debug build by Cranelift has a row of its own
milestone: none
status: done
kind: feature
area: tooling
filed: 2026-12-31
---

Since [T-1606](T-1606-debug-builds-made-by-cranelift.md) a debug build is made by Cranelift, and the suite times what
came before: through C, by the bundled TCC (`tcc_build`, `tcc_rebuild`), clang and gcc. The page tells what someone waits for
all day, so it needs a row for the build they get, from clean and after a one-line change, and how long the program
it makes runs beside TCC's.

**Done 2026-12-31.** `bench_programs.py` builds each program by Cranelift and by the TCC (`clif_build`, `clif_rebuild`, `clif_run`, and the same of
`tcc`), and runs what each made. `bench_scale.py` has a row for each. The page shows Cranelift's once a recorded run has it.

`bench_scale.py` did not run on Windows, as it read a drive's `:` as the end of a makefile's target, and since r538 nowhere, as its Rust programs had
`on start` for `fn main`. Both are mended.

On Windows, medians of 3 (`--runs 3 astar json nbody`), from clean, after a one-line change, and the program's run:

| | Cranelift | TCC |
|---|---|---|
| `astar` | 0.19 s, 0.17 s, runs in 1.11 s | 0.23 s, 0.37 s, 2.75 s |
| `json` | 0.19 s, 0.21 s, 0.79 s | 0.30 s, 0.40 s, 1.69 s |
| `nbody` | 0.19 s, 0.19 s, 0.48 s | 0.25 s, 0.21 s, 0.91 s |

A hundred modules, in debug:

| | from clean | a leaf changed | the root changed |
|---|---|---|---|
| Dazzle, Cranelift | 2.46 s | 0.85 s | 0.80 s |
| Dazzle, its TCC | 3.39 s | 0.76 s | 0.77 s |
| Dazzle, clang | 5.36 s | 0.86 s | 0.90 s |
| C++, clang++ | 6.50 s | 0.86 s | 1.03 s |
| Rust, a crate per module | 12.33 s | 1.14 s | 10.05 s |
| Rust, one crate | 4.51 s | 1.29 s | 1.23 s |

**Left:** the page's numbers are of the Linux machine that all its runs are of, so its Cranelift row waits for the next run recorded there ([T-1615](T-1615-benchmarks-record-run-on-linux-machine.md)).

| What | Where |
|---|---|
| The build and its times | `tools/bench_programs.py`, `dz_build`, `build_dazzle`, `bench`; `tools/bench_scale.py` for a hundred modules |
| The page's rows | `src/components/Benchmarks.astro` in the website's repository, by `tcc_build` |
| What the page says of a debug build | `src/content/docs/project/benchmarks.mdx` there |
