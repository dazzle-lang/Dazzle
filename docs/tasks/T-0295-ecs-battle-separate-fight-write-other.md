---
id: T-0295
title: The ECS battle's separate and fight write other units, so no parallel for can take them
milestone: M19
status: done
kind: design
area: concurrency
---

**Measured on 2026-11-29.** With `movement` alone in a `parallel for`
([T-0294](T-0294-system-that-splits-its-loop-cannot.md)), the battle is no faster: 120 ms
serial against 125 ms at 600 units and 100 steps (clang++, 16 cores), 4.02 s against 4.09 s
at 8000 units and 20 steps; g++ the same way. The time is in `separate` and `fight`, which
are quadratic, and each writes a component of a unit other than its pass's own: `separate`
pushes both units of a pair apart, `fight` takes health from its target. D-0096 found this
(its hole 4) and set per-pass output aside on 2026-11-18.

So the proof's "splits its systems' loops across cores" is met in letter by `movement` and
gains nothing.

## What could be done, for the user to decide

1. **Per-pass output** (D-0096, hole 4): each worker writes what it would do to others into
   memory of its own (a list of hits), merged after the loop. A language or `std` design,
   not written yet. It keeps the battle's rules, but the order of merged writes must be
   fixed, since `separate` adds `f32`s and the three halves compare checksums.
2. **Rewrite the two systems** so a pass writes only its own unit: `separate` reads every
   position and sums its own push, and `fight` collects `(target, damage)` first. That
   computes each pair twice, and changes float summation order, so the C++ and Rust halves
   must change the same way.
3. **Leave the battle as it is** and change M19's criterion to what `movement` shows.

The benchmark compares Dazzle with C++ and Rust. A Dazzle half on 16 cores beside serial
halves is not that comparison, so the parallel run may want to be a flag or a program of its
own.

## Option 2 tried (2026-11-29), not committed

A scratch copy, accepted by the checker with no language change: each pass writes only its own
slot of a local `List`, and a serial loop applies the slots in the original order.

- `separate`: a slot starts as the unit's velocity and adds its pushes in the order the pair
  walk would have (row by row, and at the unit's own row its pairs with higher indices), so
  the checksum is unchanged and **the C++ and Rust halves need not change**, which corrects
  option 2 above.
- `fight`: the search for the nearest enemy fills an `Aim` per unit in parallel; damage and
  steering are applied serially.
- The storages are fetched before the loop, since a pass cannot ask the world for a query
  (DZ0430), and the library gained `Storage::at(row) -> &T`.
- It assumed the storages share their row order, which holds in this program and nothing
  guarantees: look units up by entity in a real version.

Same checksums with clang++ and g++, no ThreadSanitizer report, 16 cores:

| Case | Serial | Rewritten | CPU time |
|---|---:|---:|---|
| 600 units, 100 steps, clang++ | 116 ms | 20 ms | 116 → 185 ms |
| 600 units, 100 steps, g++ | 105 ms | 22 ms | 105 → 211 ms |
| 8000 units, 20 steps, clang++ | 3852 ms | 355 ms | 3.9 → 5.2 s |
| 8000 units, 20 steps, g++ | 3403 ms | 439 ms | 3.4 → 6.1 s |

**Proposed to the user, undecided:** keep it as an opt-in mode of the same program
(`battle 8000 20 parallel`), the default staying serial for the comparison.

**Checked 2026-12-05:** still as above; `separate` and `fight` in `main.dz` are serial and
the rewrite was not kept. The times in this file were taken when Dazzle compiled through
C++, so "clang++" and "g++" in the tables are the compilers that built the Dazzle half then.
Dazzle now builds through C (T-0342), so whoever picks this up measures again with clang and
gcc; the C++ and Rust halves (`main.cpp`, `rust/`) are unchanged.

## Built (2026-12-06)

The user chose the opt-in mode: `battle <units> <steps> parallel` runs `separate_parallel`
and `fight_parallel`, option 2 above, in place of `separate` and `fight`; with no third
argument the program is the serial one the C++ and Rust halves are compared with. The
storages are read into local lists before each loop, so the library needed nothing new (no
`Storage::at`), and a unit is found by entity when its slot is put back, so nothing assumes
the storages share their row order. The test suite runs the battle a second time with
`parallel_args.txt` added and requires the serial checksum.

Measured on 2026-12-06, built through C with `DZ_CFLAGS=-ffp-contract=off`, best of five
interleaved runs, 16 cores, same checksum in every row:

| Case | Serial | Parallel | CPU time |
|---|---:|---:|---|
| 600 units, 100 steps, clang | 119 ms | 18 ms | 0.12 → 0.17 s |
| 600 units, 100 steps, gcc | 105 ms | 19 ms | 0.10 → 0.18 s |
| 8000 units, 20 steps, clang | 3947 ms | 346 ms | 3.95 → 4.85 s |
| 8000 units, 20 steps, gcc | 3429 ms | 370 ms | 3.43 → 5.29 s |

`movement` stays serial: it is linear, and a pass through the world would lend it (§22.12).
The other half of M19's proof, systems side by side in a `parallel` block, waits on a tie
per component (T-0301).

## Where the code is

| Piece | Location |
|---|---|
| The systems | `tests/bench_programs/ecs/src/main.dz` (`separate`, `fight`, and `separate_parallel`, `fight_parallel` for the `parallel` mode); `main.cpp` and `rust/src` beside it |
| The checksum check | `crates/dz/tests/run.rs`, `whole_program_benchmarks_agree_with_their_cpp_halves`, reading `parallel_args.txt` |
| The criterion | `docs/spec/19-roadmap.md`, M19's row |
