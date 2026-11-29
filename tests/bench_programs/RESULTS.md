| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 329 ms | 413 ms | 0.80× | 9.5 MiB / 12.7 MiB | 0.56 s / 0.45 s |
| astar | g++ | 337 ms | 395 ms | 0.85× | 9.5 MiB / 12.7 MiB | 0.71 s / 0.39 s |
| ecs | clang++ | 132 ms | 186 ms | 0.71× | 3.6 MiB / 3.9 MiB | 1.19 s / 0.74 s |
| ecs | g++ | 135 ms | 124 ms | 1.09× | 3.7 MiB / 3.9 MiB | 1.35 s / 0.78 s |
| expr | clang++ | 127 ms | 133 ms | 0.95× | 141.0 MiB / 150.7 MiB | 0.54 s / 0.57 s |
| expr | g++ | 127 ms | 146 ms | 0.87× | 141.2 MiB / 150.2 MiB | 0.76 s / 0.51 s |
| frame | clang++ | 209 ms | 277 ms | 0.75× | 4.6 MiB / 4.7 MiB | 0.46 s / 0.35 s |
| frame | g++ | 265 ms | 277 ms | 0.96× | 4.6 MiB / 4.7 MiB | 0.59 s / 0.33 s |
| generics | clang++ | 466 ms | 546 ms | 0.85× | 25.2 MiB / 25.0 MiB | 1.28 s / 0.89 s |
| generics | g++ | 497 ms | 543 ms | 0.92× | 24.5 MiB / 25.2 MiB | 1.33 s / 0.92 s |
| json | clang++ | 204 ms | 222 ms | 0.92× | 187.6 MiB / 179.4 MiB | 1.07 s / 0.72 s |
| json | g++ | 210 ms | 210 ms | 1.00× | 186.9 MiB / 181.0 MiB | 1.14 s / 0.70 s |
| raytrace | clang++ | 479 ms | 454 ms | 1.05× | 4.8 MiB / 5.0 MiB | 0.37 s / 0.34 s |
| raytrace | g++ | 593 ms | 623 ms | 0.95× | 4.8 MiB / 5.0 MiB | 0.48 s / 0.30 s |
| words | clang++ | 133 ms | 154 ms | 0.87× | 34.0 MiB / 32.3 MiB | 0.49 s / 0.42 s |
| words | g++ | 144 ms | 166 ms | 0.87× | 33.9 MiB / 32.4 MiB | 0.67 s / 0.42 s |

Build time, Dazzle / C++:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.30 s / 0.31 s | 0.19 s / 0.31 s | 0.56 s / 0.45 s | 0.39 s / 0.45 s |
| astar | g++ | 0.33 s / 0.32 s | 0.17 s / 0.32 s | 0.71 s / 0.39 s | 0.60 s / 0.38 s |
| ecs | clang++ | 0.59 s / 0.51 s | 0.28 s / 0.51 s | 1.19 s / 0.74 s | 0.78 s / 0.74 s |
| ecs | g++ | 0.71 s / 0.59 s | 0.27 s / 0.59 s | 1.35 s / 0.78 s | 1.08 s / 0.78 s |
| expr | clang++ | 0.24 s / 0.42 s | 0.21 s / 0.42 s | 0.54 s / 0.57 s | 0.52 s / 0.57 s |
| expr | g++ | 0.25 s / 0.47 s | 0.22 s / 0.47 s | 0.76 s / 0.51 s | 0.73 s / 0.50 s |
| frame | clang++ | 0.24 s / 0.22 s | 0.18 s / 0.22 s | 0.46 s / 0.35 s | 0.37 s / 0.35 s |
| frame | g++ | 0.26 s / 0.21 s | 0.18 s / 0.21 s | 0.59 s / 0.33 s | 0.54 s / 0.33 s |
| generics | clang++ | 0.59 s / 0.38 s | 0.22 s / 0.38 s | 1.28 s / 0.89 s | 0.66 s / 0.89 s |
| generics | g++ | 0.73 s / 0.47 s | 0.20 s / 0.47 s | 1.33 s / 0.92 s | 0.95 s / 0.92 s |
| json | clang++ | 0.33 s / 0.40 s | 0.31 s / 0.41 s | 1.07 s / 0.72 s | 1.04 s / 0.72 s |
| json | g++ | 0.39 s / 0.47 s | 0.35 s / 0.47 s | 1.14 s / 0.70 s | 1.12 s / 0.70 s |
| raytrace | clang++ | 0.21 s / 0.28 s | 0.19 s / 0.28 s | 0.37 s / 0.34 s | 0.35 s / 0.34 s |
| raytrace | g++ | 0.20 s / 0.25 s | 0.17 s / 0.25 s | 0.48 s / 0.30 s | 0.46 s / 0.30 s |
| words | clang++ | 0.24 s / 0.28 s | 0.18 s / 0.28 s | 0.49 s / 0.42 s | 0.41 s / 0.42 s |
| words | g++ | 0.25 s / 0.27 s | 0.17 s / 0.27 s | 0.67 s / 0.42 s | 0.62 s / 0.42 s |

Where Dazzle's build time goes, from `dz build --timings`:

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C++ compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 80 ms | 2 ms | 205 ms | 9 ms |
| astar | clang++ | debug, one-line change | 60 ms | 1 ms | 116 ms | 9 ms |
| astar | clang++ | release, from clean | 80 ms | 2 ms | 471 ms | 8 ms |
| astar | clang++ | release, one-line change | 58 ms | 1 ms | 319 ms | 11 ms |
| astar | g++ | debug, from clean | 78 ms | 2 ms | 243 ms | 10 ms |
| astar | g++ | debug, one-line change | 58 ms | 2 ms | 104 ms | 10 ms |
| astar | g++ | release, from clean | 78 ms | 2 ms | 625 ms | 8 ms |
| astar | g++ | release, one-line change | 58 ms | 2 ms | 532 ms | 11 ms |
| ecs | clang++ | debug, from clean | 153 ms | 2 ms | 428 ms | 10 ms |
| ecs | clang++ | debug, one-line change | 149 ms | 1 ms | 117 ms | 15 ms |
| ecs | clang++ | release, from clean | 152 ms | 2 ms | 1030 ms | 9 ms |
| ecs | clang++ | release, one-line change | 150 ms | 2 ms | 613 ms | 10 ms |
| ecs | g++ | debug, from clean | 152 ms | 2 ms | 549 ms | 10 ms |
| ecs | g++ | debug, one-line change | 150 ms | 2 ms | 108 ms | 12 ms |
| ecs | g++ | release, from clean | 152 ms | 2 ms | 1186 ms | 12 ms |
| ecs | g++ | release, one-line change | 150 ms | 2 ms | 920 ms | 12 ms |
| expr | clang++ | debug, from clean | 77 ms | 2 ms | 155 ms | 10 ms |
| expr | clang++ | debug, one-line change | 55 ms | 2 ms | 148 ms | 10 ms |
| expr | clang++ | release, from clean | 76 ms | 2 ms | 456 ms | 10 ms |
| expr | clang++ | release, one-line change | 56 ms | 2 ms | 453 ms | 9 ms |
| expr | g++ | debug, from clean | 75 ms | 2 ms | 162 ms | 10 ms |
| expr | g++ | debug, one-line change | 54 ms | 2 ms | 157 ms | 10 ms |
| expr | g++ | release, from clean | 76 ms | 2 ms | 676 ms | 9 ms |
| expr | g++ | release, one-line change | 56 ms | 2 ms | 668 ms | 9 ms |
| frame | clang++ | debug, from clean | 76 ms | 2 ms | 151 ms | 9 ms |
| frame | clang++ | debug, one-line change | 58 ms | 2 ms | 117 ms | 8 ms |
| frame | clang++ | release, from clean | 77 ms | 2 ms | 369 ms | 9 ms |
| frame | clang++ | release, one-line change | 57 ms | 1 ms | 308 ms | 9 ms |
| frame | g++ | debug, from clean | 76 ms | 2 ms | 171 ms | 10 ms |
| frame | g++ | debug, one-line change | 58 ms | 2 ms | 111 ms | 10 ms |
| frame | g++ | release, from clean | 78 ms | 2 ms | 504 ms | 10 ms |
| frame | g++ | release, one-line change | 56 ms | 2 ms | 474 ms | 9 ms |
| generics | clang++ | debug, from clean | 112 ms | 2 ms | 467 ms | 9 ms |
| generics | clang++ | debug, one-line change | 92 ms | 1 ms | 110 ms | 13 ms |
| generics | clang++ | release, from clean | 112 ms | 2 ms | 1156 ms | 10 ms |
| generics | clang++ | release, one-line change | 92 ms | 2 ms | 549 ms | 13 ms |
| generics | g++ | debug, from clean | 112 ms | 2 ms | 608 ms | 9 ms |
| generics | g++ | debug, one-line change | 90 ms | 1 ms | 98 ms | 12 ms |
| generics | g++ | release, from clean | 112 ms | 2 ms | 1206 ms | 11 ms |
| generics | g++ | release, one-line change | 92 ms | 2 ms | 844 ms | 10 ms |
| json | clang++ | debug, from clean | 86 ms | 2 ms | 235 ms | 10 ms |
| json | clang++ | debug, one-line change | 85 ms | 1 ms | 210 ms | 13 ms |
| json | clang++ | release, from clean | 86 ms | 2 ms | 972 ms | 9 ms |
| json | clang++ | release, one-line change | 84 ms | 2 ms | 943 ms | 9 ms |
| json | g++ | debug, from clean | 87 ms | 2 ms | 289 ms | 10 ms |
| json | g++ | debug, one-line change | 86 ms | 1 ms | 254 ms | 13 ms |
| json | g++ | release, from clean | 86 ms | 2 ms | 1043 ms | 10 ms |
| json | g++ | release, one-line change | 87 ms | 2 ms | 1023 ms | 13 ms |
| raytrace | clang++ | debug, from clean | 73 ms | 2 ms | 124 ms | 10 ms |
| raytrace | clang++ | debug, one-line change | 53 ms | 2 ms | 122 ms | 10 ms |
| raytrace | clang++ | release, from clean | 73 ms | 2 ms | 285 ms | 10 ms |
| raytrace | clang++ | release, one-line change | 53 ms | 2 ms | 283 ms | 11 ms |
| raytrace | g++ | debug, from clean | 73 ms | 2 ms | 114 ms | 7 ms |
| raytrace | g++ | debug, one-line change | 52 ms | 2 ms | 110 ms | 10 ms |
| raytrace | g++ | release, from clean | 73 ms | 2 ms | 401 ms | 9 ms |
| raytrace | g++ | release, one-line change | 53 ms | 1 ms | 397 ms | 9 ms |
| words | clang++ | debug, from clean | 76 ms | 2 ms | 150 ms | 8 ms |
| words | clang++ | debug, one-line change | 57 ms | 2 ms | 113 ms | 8 ms |
| words | clang++ | release, from clean | 76 ms | 2 ms | 403 ms | 10 ms |
| words | clang++ | release, one-line change | 55 ms | 1 ms | 342 ms | 8 ms |
| words | g++ | debug, from clean | 75 ms | 2 ms | 164 ms | 8 ms |
| words | g++ | debug, one-line change | 53 ms | 2 ms | 105 ms | 9 ms |
| words | g++ | release, from clean | 74 ms | 2 ms | 589 ms | 10 ms |
| words | g++ | release, one-line change | 53 ms | 2 ms | 559 ms | 9 ms |

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.1 MiB | 1.49 s | 1.02× | 1.05× |
| ecs | collect | 244 ms | 2.1 MiB | 1.81 s | 0.54× | 0.55× |
| ecs | disjoint | 113 ms | 2.0 MiB | 1.81 s | 1.17× | 1.20× |
| ecs | cell | 244 ms | 1.9 MiB | 1.81 s | 0.54× | 0.55× |
| expr | idiomatic | 121 ms | 83.8 MiB | 1.50 s | 1.05× | 1.04× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.39 s | 0.74× | 0.94× |
| generics | idiomatic | 533 ms | 22.7 MiB | 1.68 s | 0.87× | 0.93× |
| json | idiomatic | 204 ms | 195.3 MiB | 1.65 s | 1.00× | 1.03× |
| raytrace | idiomatic | 506 ms | 3.8 MiB | 1.37 s | 0.95× | 1.17× |
| words | idiomatic | 149 ms | 36.8 MiB | 1.51 s | 0.89× | 0.97× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C++ again and links, and C++ compiles its one file again. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C++. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fwrapv -fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190) and `--param inline-unit-growth=100` (T-0234). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Dazzle: commit 8412b14 plus uncommitted changes to the compiler or the programs
- Load average before / after: 1.04 / 0.98
