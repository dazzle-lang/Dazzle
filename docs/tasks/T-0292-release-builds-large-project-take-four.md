---
id: T-0292
title: Release builds of a large project take four times longer than they need: full LTO
milestone: none
status: done
kind: design
area: tooling
---

**Decided by the user, 2026-11-29**: `--release` takes ThinLTO with clang, and `--shipping`
keeps full LTO. The system linker, not `mold`: `mold` chose libraries before link-time
optimisation, so programs loaded libstdc++ (2 MiB more), and linked no faster.

`dz build --release` gives clang `-flto=auto`, which for clang is full LTO: the link runs on
one core. At 100 modules (`tools/bench_scale.py`, 2026-11-29, one build each) a release build
takes 37.8 s from clean, 25 of them linking, and 27.2 s after a one-line change. ThinLTO
(`-flto=thin`, linked by `mold` with `-Wl,-plugin-opt,cache-dir=`) takes 17.9 s and 1.4 s.
g++'s `-flto=auto` already runs in parallel: 15.8 s and 7.5 s.

Run time with ThinLTO against full, clang, median of 9: `astar` 347 against 317 ms and
`frame` 228 against 208 (about 9% slower), the ray tracer 459 against 480 and the ECS 129
against 133; `json` the same. Raising `-import-instr-limit` to 1000 narrows the gap to 8%
on `astar` and 3% elsewhere, and loses the fast rebuild (8.1 s).

One shape: `--release` uses ThinLTO, `--shipping` keeps full LTO.

| What | Where the code is |
|---|---|
| The flag | `lto` in `crates/dz/src/toolchain.rs` |
| The link, and the fallback without LTO | `crates/dz/src/build.rs` (`build_with`, near `no_lto`) |
| The faster linker, debug only today | `fast_linker` in `crates/dz/src/build.rs` |
