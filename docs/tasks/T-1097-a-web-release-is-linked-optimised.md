---
id: T-1097
title: A web release was linked without an optimisation level
milestone: none
status: done
kind: bug
area: build
filed: 2026-12-24
---

GAME-47 of `docs/audit-game-2026-12-24.md`. `dz build --release --target web` compiled its C at `-O2` and
gave the link no level, so Emscripten kept its checks and long names and did not optimise the module. The
link takes the level the C has now, `-O2` for a release and `-O3` for a shipping build.

**Measured** on Windows (i5-13500, Emscripten 7.0.5, Node 22.23.5, with Windows' power throttling off for
each run): seven programs of `tests/bench_programs`, the least of seven runs, in seconds, with sizes in KB.

| Program | no level | `-O1` | `-O2` | `-O3` | wasm, none | wasm, `-O2` |
|---|---|---|---|---|---|---|
| `nbody 1000 60` | 0.579 | 0.547 | 0.314 | 0.337 | 184 | 83 |
| `raytrace 192 108 4` | 0.223 | 0.217 | 0.199 | 0.203 | 195 | 92 |
| `json 200` | 0.228 | 0.213 | 0.158 | 0.157 | 478 | 205 |
| `astar 400 60` | 0.422 | 0.443 | 0.353 | 0.311 | 230 | 100 |
| `words 600000` | 0.661 | 0.576 | 0.357 | 0.315 | 245 | 105 |
| `expr 60000` | 0.549 | 0.509 | 0.354 | 0.292 | 250 | 110 |
| `generics 8000` | 0.314 | 0.311 | 0.271 | 0.308 | 410 | 176 |

The js goes from 84 KB to 17. The link of a one-line program takes about 1.2 s more.

The entry met a large program with much arithmetic that ran a sixth slower linked at `-O2` or `-O3` than at
`-O1` or nothing. None of these does, so the level is the C's; `DZ_LDFLAGS=-O1` comes after it and wins,
for a program that is better with it. That program was not at hand to measure.

Test: `an_optimised_web_build_is_optimised_at_its_link`, which needs Emscripten.

## Where the code is

| What | Where |
|---|---|
| What the link of a web build is given | `web_link_flags` in `crates/dz/src/cbuild.rs` |
| The level its C is compiled at | `optimisation_flags` in `crates/dz/src/cbuild.rs` |
| The test | `crates/dz/tests/run/web.rs` |
