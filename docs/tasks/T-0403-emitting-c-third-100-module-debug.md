---
id: T-0403
title: Emitting C is a third of a 100-module debug build, and 458 ms after a one-module edit
milestone: none
status: open
kind: bug
area: codegen
---

`tools/bench_scale.py` at 100 modules (51,000 lines), debug, clang, commit fec3498b,
2026-12-05 (`tests/bench_programs/SCALE.md`):

| Phase | From clean | A leaf module changed |
|---|---:|---:|
| emit C | 1,562 ms | 458 ms |
| instantiate generics | 491 ms | 15 ms |
| ownership | 277 ms | 19 ms |
| type check | 216 ms | 206 ms |
| placement | 196 ms | 195 ms |
| build stamp | 60 ms | 52 ms |
| Dazzle's own phases, all | 2.94 s | 1.08 s |

The C++ emitter it replaced took 690 ms from clean on the same project (2026-11-29), and
Dazzle's own phases after a leaf edit were 0.56 s, where they are 1.08 s now. With the
bundled TCC the C compiler is almost free, so `emit C` is the largest part of what someone
waits on: 3.2 s from clean, 1.20 s after any edit, against Rust's 0.23 s (a crate per module,
leaf changed) or 0.60 s (one crate).

After a leaf edit, T-0197's reuse should lower only the changed module, so 458 ms suggests
work done for every module regardless: candidates are `with_embedded_lines` over every file
(debug builds have `#line` directives), reading each old file back to compare, or the
lowering itself not being selected. Measure first: `dz build --timings` on
`target/scale/100/dazzle` after `python3 tools/bench_scale.py generate 100 target/scale/100`,
editing `m099`, and a profile (`perf record`) of that build.

Done when `emit C` from clean is back at or under the C++ emitter's 690 ms, and after a leaf
edit it costs what lowering one module costs, with the page's at-scale table measured again.

## Where the code is

| What | Where |
|---|---|
| The emit step, its reuse loop and the files it writes | `crates/dz/src/cbuild.rs`, the function ending in `timings.lap("emit C", …)` |
| `#line` renames applied to every file | `crate::build::with_embedded_lines`, `crates/dz/src/build.rs` |
| What an edit may reuse | `crates/dz/src/reuse.rs` (`Records`, `select`) |
| The lowering | `crates/dz_c/src/` |
| The benchmark | `tools/bench_scale.py` |
