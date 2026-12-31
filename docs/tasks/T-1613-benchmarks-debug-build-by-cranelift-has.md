---
id: T-1613
title: Benchmarks: a debug build by Cranelift has a row of its own
milestone: none
status: open
kind: feature
area: tooling
filed: 2026-12-31
---

Since [T-1606](T-1606-debug-builds-made-by-cranelift.md) a debug build is made by Cranelift, and the suite times what
came before: through C, by the bundled TCC (`tcc_build`, `tcc_rebuild`), clang and gcc. The page tells what someone waits for
all day, so it needs a row for the build they get, from clean and after a one-line change, and how long the program
it makes runs beside TCC's.

| What | Where |
|---|---|
| The build and its times | `tools/bench_programs.py`, `dz_build`, `build_dazzle`, `bench`; `tools/bench_scale.py` for a hundred modules |
| The page's rows | `src/components/Benchmarks.astro` in the website's repository, by `tcc_build` |
| What the page says of a debug build | `src/content/docs/project/benchmarks.mdx` there |
