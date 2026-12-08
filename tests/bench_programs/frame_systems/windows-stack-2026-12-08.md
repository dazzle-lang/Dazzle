# Regions on one bump stack per thread, on Windows (2026-12-08)

`stack` is `region-stack` at 2cb39865 (T-0473's experiment: regions on one bump stack per
thread), built with `cargo build --release -p dz`. `v040` (tag `v0.4.0`, 7956ebce) and `t0471`
(`reuse-region-blocks`, a76ec418) are the binaries built on 2026-12-07, not rebuilt. All three
print `dz 0.4.0`. The tools and programs are `region-stack`'s. Everything ran with `cl` only,
one step after another, with nothing else running: 12:19 to 12:35.

- CPU: Intel64 Family 6 Model 158 Stepping 9, GenuineIntel (8 threads), an i7-7700
- OS: Windows-10-10.0.19045-SP0
- `cl`: Microsoft (R) C/C++ Optimizing Compiler Version 19.51.36257 for x64 (Visual Studio
  18). `cl` has no `--version`, so this is its banner. `bench_memory.py`'s own machine
  line shows cl's usage line instead.

## The commands

Each `--markdown` was written outside the checkout, so the checkout is left as it was:

    python tools/bench_memory.py --cc cl --runs 5 --build stack=C:/dz/stack/dz.exe --build v040=C:/dz/v040/dz.exe --build t0471=C:/dz/t0471/dz.exe --markdown memory.md
    python tools/bench_frame_systems.py --cc cl --runs 7 --each --build stack=C:/dz/stack/dz.exe --build v040=C:/dz/v040/dz.exe --build t0471=C:/dz/t0471/dz.exe --markdown systems.md
    python tools/bench_server.py --cc cl --runs 3 --build stack=C:/dz/stack/dz.exe --build v040=C:/dz/v040/dz.exe --build t0471=C:/dz/t0471/dz.exe --markdown server.md
    $env:DZ_CC = "cl"; C:/dz/stack/dz.exe run tests/run/foreign_thread_regions
    C:/dz/stack/dz.exe build --release --cc cl tests/bench_programs/server

## Memory, program by program (`bench_memory.py`)

| Program | Build | Run | / heap | Peak | Page faults |
|---|---|---:|---:|---:|---:|
| frame_systems | heap | 6.448 s | 1.00 | 19.8 MiB | 855064 |
| frame_systems | stack | 5.561 s | 0.86 | 23.6 MiB | 10513 |
| frame_systems | v040 | 6.370 s | 0.99 | 19.4 MiB | 820564 |
| frame_systems | t0471 | 6.208 s | 0.96 | 18.8 MiB | 626911 |
| frame_temps | heap | 1.366 s | 1.00 | 9.9 MiB | 889890 |
| frame_temps | stack | 0.448 s | 0.33 | 9.3 MiB | 3341 |
| frame_temps | v040 | 1.352 s | 0.99 | 10.0 MiB | 889252 |
| frame_temps | t0471 | 0.451 s | 0.33 | 10.0 MiB | 5237 |
| astar | heap | 0.538 s | 1.00 | 10.4 MiB | 39828 |
| astar | stack | 0.484 s | 0.90 | 12.5 MiB | 6282 |
| astar | v040 | 0.541 s | 1.01 | 10.1 MiB | 41405 |
| astar | t0471 | 0.537 s | 1.00 | 10.2 MiB | 39275 |
| words | heap | 0.275 s | 1.00 | 32.7 MiB | 14869 |
| words | stack | 0.271 s | 0.98 | 39.5 MiB | 10306 |
| words | v040 | 0.272 s | 0.99 | 32.7 MiB | 14850 |
| words | t0471 | 0.269 s | 0.98 | 32.7 MiB | 14872 |
| expr | heap | 0.329 s | 1.00 | 109.9 MiB | 49969 |
| expr | stack | 0.225 s | 0.68 | 88.5 MiB | 22892 |
| expr | v040 | 0.237 s | 0.72 | 108.9 MiB | 49886 |
| expr | t0471 | 0.237 s | 0.72 | 110.6 MiB | 49864 |
| json | heap | 0.378 s | 1.00 | 169.2 MiB | 58494 |
| json | stack | 0.314 s | 0.83 | 169.8 MiB | 43745 |
| json | v040 | 0.294 s | 0.78 | 172.8 MiB | 60175 |
| json | t0471 | 0.297 s | 0.79 | 172.9 MiB | 60228 |
| generics | heap | 0.856 s | 1.00 | 18.2 MiB | 17577 |
| generics | stack | 0.837 s | 0.98 | 19.3 MiB | 5675 |
| generics | v040 | 0.844 s | 0.99 | 17.8 MiB | 17646 |
| generics | t0471 | 0.849 s | 0.99 | 17.8 MiB | 17649 |
| load_once | heap | 0.187 s | 1.00 | 134.0 MiB | 129483 |
| load_once | stack | 0.180 s | 0.97 | 136.1 MiB | 96941 |
| load_once | v040 | 0.193 s | 1.03 | 134.0 MiB | 129492 |
| load_once | t0471 | 0.191 s | 1.02 | 134.0 MiB | 129497 |
| parse_then_build | heap | 0.969 s | 1.00 | 211.6 MiB | 139889 |
| parse_then_build | stack | 0.684 s | 0.71 | 213.5 MiB | 115873 |
| parse_then_build | v040 | 0.662 s | 0.68 | 325.4 MiB | 131956 |
| parse_then_build | t0471 | 0.666 s | 0.69 | 325.4 MiB | 132169 |

Median of 5 runs after one untimed run, alternating; peak is the largest. `heap` is the
first build's `dz` (`stack`) with `DZ_REGIONS=0`.

## frame_systems, every frame (`bench_frame_systems.py --each`)

| Compiler | Build | Frame p50 | Frame p99 | Slowest frame | Run | Peak | Page faults |
|---|---|---:|---:|---:|---:|---:|---:|
| cl | heap | 12.27 ms | 70.23 ms | 73.76 ms | 13.459 s | 20.0 MiB | 1,629,904 |
| cl | stack | 9.84 ms | 61.52 ms | 66.89 ms | 11.454 s | 23.7 MiB | 12,694 |
| cl | v040 | 12.12 ms | 71.67 ms | 78.47 ms | 13.569 s | 19.4 MiB | 1,571,103 |
| cl | t0471 | 11.36 ms | 68.16 ms | 77.64 ms | 12.883 s | 19.4 MiB | 1,106,744 |

| Compiler | Build | Frames | How many a run | p50 ms | p90 ms | p99 ms | Slowest ms | Runs' own p99, ms |
|---|---|---|---:|---:|---:|---:|---:|---|
| cl | heap | spike | 175 | 46.43 | 65.83 | 73.12 | 82.54 | 63.22–76.29 |
| cl | heap | quiet | 425 | 11.03 | 14.22 | 19.46 | 24.99 | 16.72–20.12 |
| cl | stack | spike | 175 | 40.75 | 57.47 | 64.62 | 72.38 | 57.12–67.28 |
| cl | stack | quiet | 425 | 8.93 | 11.65 | 15.70 | 19.50 | 14.22–15.96 |
| cl | v040 | spike | 175 | 46.84 | 67.26 | 80.72 | 120.40 | 63.21–90.68 |
| cl | v040 | quiet | 425 | 10.99 | 14.60 | 19.83 | 47.00 | 16.40–22.00 |
| cl | t0471 | spike | 175 | 45.34 | 64.05 | 72.28 | 82.15 | 64.21–74.22 |
| cl | t0471 | quiet | 425 | 10.15 | 13.48 | 18.57 | 23.09 | 16.25–20.05 |

600 frames. In the first table each figure is the median of 7 runs, alternating, except
peak memory, which is the largest. `heap` is `stack`'s `dz` with `DZ_REGIONS=0`. The second
table pools every run's frames of each kind.

## A server's memory over time (`bench_server.py`)

| Build | Time | Peak | After the big requests |
|---|---:|---:|---:|
| heap | 10.131 s | 26.2 MiB | 8.2 MiB |
| stack | 7.563 s | 26.8 MiB | 14.1 MiB |
| v040 | 7.314 s | 29.2 MiB | 19.3 MiB |
| t0471 | 7.179 s | 24.9 MiB | 20.1 MiB |
| rust | 11.870 s | 20.6 MiB | 6.4 MiB |

Median of 3 runs, alternating, after one untimed run; the peak is the largest. "After" is
the average working set over the last 40% of the run, read every 5 ms.

## How `stack` compares

- **Run time:** `stack` is faster than the heap on every program but one. It is 0.33 of the
  heap on `frame_temps` (the same as `t0471`), 0.68 on `expr` (0.72 for `v040` and `t0471`),
  0.86 on `frame_systems` (0.96 for `t0471`) and 0.90 on `astar` (1.00 for the others). It
  is slower than `v040` and `t0471` on `json` (0.83 against 0.78–0.79) and on the server
  (7.56 s against 7.31 s and 7.18 s, though the heap takes 10.13 s and Rust 11.87 s).
- **Frame p50 and p99:** `frame_systems`' median frame is 9.84 ms, 20% below the heap, 19%
  below `v040` and 13% below `t0471`. Its p99 is 61.5 ms, 12%, 14% and 10% below them. Its
  quiet frames' p99 (15.7 ms) is below every other build's range of per-run p99s. Its spike
  frames' p99 (64.6 ms) is 11–20% below the others' pooled p99, but it sits inside
  `t0471`'s per-run range (64.2–74.2 ms) and `v040`'s.
- **Peak memory:** `stack` is higher than the heap where a region's memory recurs:
  `frame_systems` 23.6–23.7 MiB against 19.8–20.0 (+19%; `t0471` 18.8–19.4), `astar` 12.5
  against 10.4 (+20%), `words` 39.5 against 32.7 (+21%) and `generics` +6%. It is lower on
  `expr` (88.5 against 109.9 MiB, −19%) and on `parse_then_build`, where it stays at the
  heap's 212–214 MiB while `v040` and `t0471` reach 325.4 MiB. On `frame_temps` it is 6%
  below the heap, and on `json` and `load_once` within 2% above it.
- **Page faults:** `stack` takes far fewer on every program. `frame_systems` has 12.7
  thousand against 1.1 million for `t0471` and 1.6 million for the heap (−99%),
  `frame_temps` 3.3 thousand against 890 thousand, and `astar` 6.3 thousand against 40
  thousand. The rest are 17–68% fewer.
- **The server after its big requests:** `stack` holds 14.1 MiB, 27% less than `v040`
  (19.3 MiB) and 30% less than `t0471` (20.1 MiB). That is still 1.7 times the heap's
  8.2 MiB and 2.2 times Rust's 6.4 MiB. Its peak, 26.8 MiB, is the heap's (26.2 MiB), and
  Rust's is 20.6 MiB.

## foreign_thread_regions

`DZ_CC=cl C:/dz/stack/dz.exe run tests/run/foreign_thread_regions`: stdout equals
`tests/run/foreign_thread_regions/expected.txt`. Its stderr was:

    compiling threads (1 file)
    held while running 65537 MiB

## Warnings

`C:/dz/stack/dz.exe build --release --cc cl tests/bench_programs/server` printed only
`built tests/bench_programs/server\build\c\bin\server.exe`. `cl` gave no warning: `dz build`
prints the C compiler's warnings even when the build succeeds (`crates/dz/src/cbuild.rs`).
The three benchmark tools show `dz build`'s output only when a build fails, so this file
does not say whether their builds had warnings.
