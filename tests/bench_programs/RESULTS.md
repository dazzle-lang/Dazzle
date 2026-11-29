| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 325 ms | 412 ms | 0.79× | 7.7 MiB / 12.7 MiB | 0.56 s / 0.45 s |
| astar | g++ | 337 ms | 395 ms | 0.85× | 7.7 MiB / 12.7 MiB | 0.70 s / 0.38 s |
| ecs | clang++ | 145 ms | 189 ms | 0.77× | 3.6 MiB / 3.9 MiB | 1.20 s / 0.74 s |
| ecs | g++ | 142 ms | 126 ms | 1.13× | 3.6 MiB / 3.9 MiB | 1.34 s / 0.78 s |
| expr | clang++ | 118 ms | 134 ms | 0.88× | 108.7 MiB / 150.7 MiB | 0.54 s / 0.57 s |
| expr | g++ | 113 ms | 146 ms | 0.77× | 109.3 MiB / 150.6 MiB | 0.76 s / 0.51 s |
| frame | clang++ | 207 ms | 275 ms | 0.75× | 4.5 MiB / 4.7 MiB | 0.47 s / 0.35 s |
| frame | g++ | 259 ms | 275 ms | 0.94× | 2.6 MiB / 4.7 MiB | 0.60 s / 0.33 s |
| generics | clang++ | 469 ms | 547 ms | 0.86× | 22.4 MiB / 25.1 MiB | 1.29 s / 0.89 s |
| generics | g++ | 507 ms | 544 ms | 0.93× | 20.4 MiB / 25.2 MiB | 1.29 s / 0.92 s |
| json | clang++ | 203 ms | 223 ms | 0.91× | 165.4 MiB / 179.8 MiB | 1.08 s / 0.72 s |
| json | g++ | 210 ms | 209 ms | 1.00× | 165.3 MiB / 180.2 MiB | 1.22 s / 0.70 s |
| nbody | clang++ | 292 ms | 272 ms | 1.07× | 2.2 MiB / 3.6 MiB | 0.38 s / 0.35 s |
| nbody | g++ | 344 ms | 317 ms | 1.08× | 2.2 MiB / 3.7 MiB | 0.47 s / 0.29 s |
| raytrace | clang++ | 479 ms | 454 ms | 1.06× | 3.3 MiB / 5.0 MiB | 0.37 s / 0.34 s |
| raytrace | g++ | 592 ms | 622 ms | 0.95× | 3.2 MiB / 5.1 MiB | 0.48 s / 0.30 s |
| words | clang++ | 133 ms | 154 ms | 0.87× | 33.0 MiB / 32.2 MiB | 0.50 s / 0.42 s |
| words | g++ | 135 ms | 166 ms | 0.81× | 30.8 MiB / 32.5 MiB | 0.70 s / 0.42 s |

Build time, Dazzle / C++:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.30 s / 0.31 s | 0.18 s / 0.31 s | 0.56 s / 0.45 s | 0.39 s / 0.45 s |
| astar | g++ | 0.33 s / 0.32 s | 0.17 s / 0.31 s | 0.70 s / 0.38 s | 0.59 s / 0.39 s |
| ecs | clang++ | 0.60 s / 0.51 s | 0.28 s / 0.51 s | 1.20 s / 0.74 s | 0.79 s / 0.74 s |
| ecs | g++ | 0.71 s / 0.59 s | 0.27 s / 0.59 s | 1.34 s / 0.78 s | 1.07 s / 0.78 s |
| expr | clang++ | 0.24 s / 0.42 s | 0.22 s / 0.42 s | 0.54 s / 0.57 s | 0.51 s / 0.57 s |
| expr | g++ | 0.25 s / 0.47 s | 0.22 s / 0.47 s | 0.76 s / 0.51 s | 0.73 s / 0.51 s |
| frame | clang++ | 0.24 s / 0.22 s | 0.19 s / 0.22 s | 0.47 s / 0.35 s | 0.39 s / 0.35 s |
| frame | g++ | 0.26 s / 0.21 s | 0.18 s / 0.21 s | 0.60 s / 0.33 s | 0.55 s / 0.33 s |
| generics | clang++ | 0.59 s / 0.38 s | 0.22 s / 0.38 s | 1.29 s / 0.89 s | 0.67 s / 0.89 s |
| generics | g++ | 0.74 s / 0.47 s | 0.20 s / 0.47 s | 1.29 s / 0.92 s | 0.91 s / 0.91 s |
| json | clang++ | 0.33 s / 0.40 s | 0.31 s / 0.40 s | 1.08 s / 0.72 s | 1.06 s / 0.72 s |
| json | g++ | 0.39 s / 0.47 s | 0.35 s / 0.47 s | 1.22 s / 0.70 s | 1.21 s / 0.70 s |
| nbody | clang++ | 0.22 s / 0.28 s | 0.17 s / 0.28 s | 0.38 s / 0.35 s | 0.32 s / 0.35 s |
| nbody | g++ | 0.22 s / 0.26 s | 0.16 s / 0.25 s | 0.47 s / 0.29 s | 0.43 s / 0.29 s |
| raytrace | clang++ | 0.21 s / 0.28 s | 0.19 s / 0.28 s | 0.37 s / 0.34 s | 0.34 s / 0.34 s |
| raytrace | g++ | 0.20 s / 0.25 s | 0.17 s / 0.25 s | 0.48 s / 0.30 s | 0.46 s / 0.30 s |
| words | clang++ | 0.24 s / 0.28 s | 0.18 s / 0.28 s | 0.50 s / 0.42 s | 0.42 s / 0.42 s |
| words | g++ | 0.25 s / 0.28 s | 0.17 s / 0.27 s | 0.70 s / 0.42 s | 0.65 s / 0.42 s |

Where Dazzle's build time goes, from `dz build --timings`:

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C++ compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 80 ms | 2 ms | 206 ms | 9 ms |
| astar | clang++ | debug, one-line change | 59 ms | 1 ms | 113 ms | 11 ms |
| astar | clang++ | release, from clean | 80 ms | 2 ms | 471 ms | 10 ms |
| astar | clang++ | release, one-line change | 59 ms | 1 ms | 316 ms | 10 ms |
| astar | g++ | debug, from clean | 78 ms | 2 ms | 245 ms | 9 ms |
| astar | g++ | debug, one-line change | 58 ms | 1 ms | 105 ms | 11 ms |
| astar | g++ | release, from clean | 79 ms | 2 ms | 610 ms | 10 ms |
| astar | g++ | release, one-line change | 59 ms | 2 ms | 518 ms | 9 ms |
| ecs | clang++ | debug, from clean | 152 ms | 2 ms | 430 ms | 11 ms |
| ecs | clang++ | debug, one-line change | 152 ms | 1 ms | 120 ms | 12 ms |
| ecs | clang++ | release, from clean | 153 ms | 2 ms | 1037 ms | 11 ms |
| ecs | clang++ | release, one-line change | 153 ms | 2 ms | 621 ms | 10 ms |
| ecs | g++ | debug, from clean | 152 ms | 2 ms | 550 ms | 11 ms |
| ecs | g++ | debug, one-line change | 151 ms | 1 ms | 109 ms | 12 ms |
| ecs | g++ | release, from clean | 154 ms | 2 ms | 1170 ms | 13 ms |
| ecs | g++ | release, one-line change | 152 ms | 2 ms | 905 ms | 10 ms |
| expr | clang++ | debug, from clean | 76 ms | 2 ms | 153 ms | 10 ms |
| expr | clang++ | debug, one-line change | 56 ms | 2 ms | 150 ms | 9 ms |
| expr | clang++ | release, from clean | 77 ms | 2 ms | 450 ms | 9 ms |
| expr | clang++ | release, one-line change | 56 ms | 1 ms | 447 ms | 9 ms |
| expr | g++ | debug, from clean | 75 ms | 2 ms | 163 ms | 9 ms |
| expr | g++ | debug, one-line change | 55 ms | 2 ms | 157 ms | 9 ms |
| expr | g++ | release, from clean | 75 ms | 2 ms | 671 ms | 8 ms |
| expr | g++ | release, one-line change | 55 ms | 2 ms | 667 ms | 9 ms |
| frame | clang++ | debug, from clean | 79 ms | 2 ms | 152 ms | 8 ms |
| frame | clang++ | debug, one-line change | 58 ms | 2 ms | 117 ms | 9 ms |
| frame | clang++ | release, from clean | 77 ms | 2 ms | 377 ms | 10 ms |
| frame | clang++ | release, one-line change | 59 ms | 1 ms | 316 ms | 11 ms |
| frame | g++ | debug, from clean | 76 ms | 2 ms | 172 ms | 9 ms |
| frame | g++ | debug, one-line change | 56 ms | 2 ms | 113 ms | 9 ms |
| frame | g++ | release, from clean | 78 ms | 2 ms | 513 ms | 8 ms |
| frame | g++ | release, one-line change | 56 ms | 2 ms | 480 ms | 11 ms |
| generics | clang++ | debug, from clean | 112 ms | 2 ms | 465 ms | 11 ms |
| generics | clang++ | debug, one-line change | 92 ms | 2 ms | 110 ms | 11 ms |
| generics | clang++ | release, from clean | 113 ms | 2 ms | 1165 ms | 10 ms |
| generics | clang++ | release, one-line change | 93 ms | 2 ms | 561 ms | 12 ms |
| generics | g++ | debug, from clean | 113 ms | 2 ms | 609 ms | 11 ms |
| generics | g++ | debug, one-line change | 91 ms | 1 ms | 99 ms | 11 ms |
| generics | g++ | release, from clean | 112 ms | 2 ms | 1167 ms | 10 ms |
| generics | g++ | release, one-line change | 92 ms | 2 ms | 798 ms | 15 ms |
| json | clang++ | debug, from clean | 86 ms | 2 ms | 236 ms | 9 ms |
| json | clang++ | debug, one-line change | 86 ms | 1 ms | 211 ms | 12 ms |
| json | clang++ | release, from clean | 87 ms | 2 ms | 984 ms | 9 ms |
| json | clang++ | release, one-line change | 86 ms | 2 ms | 957 ms | 13 ms |
| json | g++ | debug, from clean | 88 ms | 2 ms | 291 ms | 11 ms |
| json | g++ | debug, one-line change | 84 ms | 1 ms | 253 ms | 12 ms |
| json | g++ | release, from clean | 88 ms | 2 ms | 1124 ms | 8 ms |
| json | g++ | release, one-line change | 86 ms | 2 ms | 1108 ms | 11 ms |
| nbody | clang++ | debug, from clean | 76 ms | 2 ms | 129 ms | 10 ms |
| nbody | clang++ | debug, one-line change | 56 ms | 2 ms | 104 ms | 10 ms |
| nbody | clang++ | release, from clean | 76 ms | 2 ms | 299 ms | 8 ms |
| nbody | clang++ | release, one-line change | 55 ms | 1 ms | 255 ms | 11 ms |
| nbody | g++ | debug, from clean | 76 ms | 2 ms | 134 ms | 9 ms |
| nbody | g++ | debug, one-line change | 54 ms | 2 ms | 90 ms | 9 ms |
| nbody | g++ | release, from clean | 75 ms | 2 ms | 381 ms | 10 ms |
| nbody | g++ | release, one-line change | 54 ms | 1 ms | 362 ms | 10 ms |
| raytrace | clang++ | debug, from clean | 73 ms | 2 ms | 124 ms | 9 ms |
| raytrace | clang++ | debug, one-line change | 53 ms | 2 ms | 122 ms | 12 ms |
| raytrace | clang++ | release, from clean | 72 ms | 2 ms | 284 ms | 9 ms |
| raytrace | clang++ | release, one-line change | 53 ms | 1 ms | 279 ms | 11 ms |
| raytrace | g++ | debug, from clean | 72 ms | 2 ms | 114 ms | 9 ms |
| raytrace | g++ | debug, one-line change | 51 ms | 2 ms | 110 ms | 11 ms |
| raytrace | g++ | release, from clean | 72 ms | 2 ms | 398 ms | 10 ms |
| raytrace | g++ | release, one-line change | 52 ms | 1 ms | 394 ms | 11 ms |
| words | clang++ | debug, from clean | 77 ms | 2 ms | 150 ms | 11 ms |
| words | clang++ | debug, one-line change | 55 ms | 2 ms | 114 ms | 9 ms |
| words | clang++ | release, from clean | 77 ms | 2 ms | 409 ms | 8 ms |
| words | clang++ | release, one-line change | 55 ms | 1 ms | 349 ms | 10 ms |
| words | g++ | debug, from clean | 74 ms | 2 ms | 161 ms | 10 ms |
| words | g++ | debug, one-line change | 54 ms | 2 ms | 105 ms | 10 ms |
| words | g++ | release, from clean | 74 ms | 2 ms | 614 ms | 8 ms |
| words | g++ | release, one-line change | 54 ms | 2 ms | 581 ms | 10 ms |

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 321 ms | 9.1 MiB | 1.49 s | 1.01× | 1.05× |
| ecs | collect | 243 ms | 2.0 MiB | 1.81 s | 0.60× | 0.59× |
| ecs | disjoint | 113 ms | 2.0 MiB | 1.81 s | 1.28× | 1.26× |
| ecs | cell | 245 ms | 2.0 MiB | 1.81 s | 0.59× | 0.58× |
| expr | idiomatic | 122 ms | 83.9 MiB | 1.51 s | 0.97× | 0.92× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.39 s | 0.74× | 0.92× |
| generics | idiomatic | 533 ms | 22.5 MiB | 1.69 s | 0.88× | 0.95× |
| json | idiomatic | 206 ms | 195.1 MiB | 1.65 s | 0.98× | 1.02× |
| nbody | idiomatic | 302 ms | 2.4 MiB | 1.58 s | 0.97× | 1.14× |
| raytrace | idiomatic | 506 ms | 3.8 MiB | 1.37 s | 0.95× | 1.17× |
| words | idiomatic | 149 ms | 36.7 MiB | 1.51 s | 0.89× | 0.91× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C++ again and links, and C++ compiles its one file again. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C++. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fwrapv -fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190) and `--param inline-unit-growth=100` (T-0234). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Dazzle: commit 58de80e plus uncommitted changes to the compiler or the programs
- Load average before / after: 0.93 / 1.84
