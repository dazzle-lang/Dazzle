| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 313 ms | 413 ms | 0.76× | 7.7 MiB / 12.7 MiB | 0.49 s / 0.45 s |
| astar | g++ | 339 ms | 396 ms | 0.86× | 7.7 MiB / 12.7 MiB | 0.77 s / 0.39 s |
| ecs | clang++ | 121 ms | 186 ms | 0.65× | 1.5 MiB / 3.8 MiB | 1.07 s / 0.73 s |
| ecs | g++ | 107 ms | 123 ms | 0.87× | 1.5 MiB / 3.8 MiB | 1.35 s / 0.78 s |
| expr | clang++ | 115 ms | 127 ms | 0.91× | 86.3 MiB / 122.1 MiB | 0.53 s / 0.62 s |
| expr | g++ | 111 ms | 132 ms | 0.84× | 86.6 MiB / 122.1 MiB | 0.79 s / 0.53 s |
| frame | clang++ | 202 ms | 275 ms | 0.73× | 2.6 MiB / 4.7 MiB | 0.42 s / 0.35 s |
| frame | g++ | 249 ms | 276 ms | 0.90× | 2.6 MiB / 4.7 MiB | 0.64 s / 0.33 s |
| generics | clang++ | 472 ms | 548 ms | 0.86× | 21.0 MiB / 24.9 MiB | 1.26 s / 0.89 s |
| generics | g++ | 505 ms | 541 ms | 0.93× | 21.0 MiB / 24.8 MiB | 1.21 s / 0.92 s |
| json | clang++ | 203 ms | 221 ms | 0.92× | 165.2 MiB / 181.0 MiB | 0.94 s / 0.72 s |
| json | g++ | 206 ms | 205 ms | 1.00× | 164.7 MiB / 179.9 MiB | 1.09 s / 0.70 s |
| nbody | clang++ | 289 ms | 269 ms | 1.08× | 2.2 MiB / 3.7 MiB | 0.36 s / 0.35 s |
| nbody | g++ | 343 ms | 314 ms | 1.09× | 2.0 MiB / 3.7 MiB | 0.50 s / 0.29 s |
| raytrace | clang++ | 458 ms | 456 ms | 1.00× | 3.2 MiB / 5.0 MiB | 0.38 s / 0.34 s |
| raytrace | g++ | 593 ms | 624 ms | 0.95× | 3.4 MiB / 5.1 MiB | 0.54 s / 0.30 s |
| words | clang++ | 135 ms | 154 ms | 0.88× | 31.0 MiB / 31.9 MiB | 0.41 s / 0.42 s |
| words | g++ | 135 ms | 166 ms | 0.81× | 31.2 MiB / 32.2 MiB | 0.74 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.30 s / 0.31 s / 0.17 s | 0.19 s / 0.31 s / 0.08 s | 0.49 s / 0.45 s / 1.49 s | 0.25 s / 0.45 s / 1.47 s |
| astar | g++ | 0.34 s / 0.32 s / 0.17 s | 0.18 s / 0.32 s / 0.08 s | 0.77 s / 0.39 s / 1.49 s | 0.68 s / 0.39 s / 1.47 s |
| ecs | clang++ | 0.55 s / 0.50 s / 0.24 s | 0.25 s / 0.51 s / 0.08 s | 1.07 s / 0.73 s / 1.66 s | 0.35 s / 0.74 s / 1.55 s |
| ecs | g++ | 0.68 s / 0.59 s / 0.24 s | 0.24 s / 0.59 s / 0.08 s | 1.35 s / 0.78 s / 1.66 s | 1.07 s / 0.78 s / 1.55 s |
| expr | clang++ | 0.24 s / 0.46 s / 0.17 s | 0.22 s / 0.46 s / 0.09 s | 0.53 s / 0.62 s / 1.51 s | 0.30 s / 0.63 s / 1.48 s |
| expr | g++ | 0.26 s / 0.52 s / 0.17 s | 0.23 s / 0.52 s / 0.09 s | 0.79 s / 0.53 s / 1.51 s | 0.76 s / 0.53 s / 1.48 s |
| frame | clang++ | 0.23 s / 0.22 s / 0.13 s | 0.18 s / 0.22 s / 0.08 s | 0.42 s / 0.35 s / 1.38 s | 0.24 s / 0.35 s / 1.36 s |
| frame | g++ | 0.26 s / 0.21 s / 0.13 s | 0.18 s / 0.21 s / 0.08 s | 0.64 s / 0.33 s / 1.38 s | 0.60 s / 0.33 s / 1.36 s |
| generics | clang++ | 0.59 s / 0.38 s / 0.17 s | 0.21 s / 0.38 s / 0.08 s | 1.26 s / 0.89 s / 1.68 s | 0.25 s / 0.89 s / 1.66 s |
| generics | g++ | 0.74 s / 0.46 s / 0.17 s | 0.20 s / 0.47 s / 0.08 s | 1.21 s / 0.92 s / 1.68 s | 0.79 s / 0.92 s / 1.66 s |
| json | clang++ | 0.33 s / 0.40 s / 0.15 s | 0.31 s / 0.40 s / 0.08 s | 0.94 s / 0.72 s / 1.65 s | 0.55 s / 0.72 s / 1.62 s |
| json | g++ | 0.38 s / 0.47 s / 0.15 s | 0.35 s / 0.47 s / 0.08 s | 1.09 s / 0.70 s / 1.65 s | 1.07 s / 0.70 s / 1.62 s |
| nbody | clang++ | 0.21 s / 0.28 s / 0.15 s | 0.17 s / 0.28 s / 0.08 s | 0.36 s / 0.35 s / 1.58 s | 0.21 s / 0.35 s / 1.56 s |
| nbody | g++ | 0.22 s / 0.26 s / 0.15 s | 0.17 s / 0.25 s / 0.08 s | 0.50 s / 0.29 s / 1.58 s | 0.47 s / 0.29 s / 1.56 s |
| raytrace | clang++ | 0.21 s / 0.28 s / 0.13 s | 0.19 s / 0.28 s / 0.08 s | 0.38 s / 0.34 s / 1.37 s | 0.24 s / 0.34 s / 1.34 s |
| raytrace | g++ | 0.21 s / 0.25 s / 0.13 s | 0.18 s / 0.25 s / 0.08 s | 0.54 s / 0.30 s / 1.37 s | 0.51 s / 0.30 s / 1.34 s |
| words | clang++ | 0.23 s / 0.28 s / 0.17 s | 0.18 s / 0.28 s / 0.09 s | 0.41 s / 0.42 s / 1.52 s | 0.24 s / 0.42 s / 1.49 s |
| words | g++ | 0.25 s / 0.27 s / 0.17 s | 0.17 s / 0.28 s / 0.09 s | 0.74 s / 0.42 s / 1.52 s | 0.70 s / 0.42 s / 1.49 s |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C++ compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 77 ms | 2 ms | 209 ms | 13 ms |
| astar | clang++ | debug, one-line change | 56 ms | 1 ms | 118 ms | 10 ms |
| astar | clang++ | release, from clean | 77 ms | 2 ms | 401 ms | 8 ms |
| astar | clang++ | release, one-line change | 56 ms | 1 ms | 185 ms | 11 ms |
| astar | g++ | debug, from clean | 76 ms | 2 ms | 254 ms | 10 ms |
| astar | g++ | debug, one-line change | 55 ms | 1 ms | 116 ms | 11 ms |
| astar | g++ | release, from clean | 76 ms | 2 ms | 687 ms | 10 ms |
| astar | g++ | release, one-line change | 56 ms | 2 ms | 612 ms | 9 ms |
| ecs | clang++ | debug, from clean | 111 ms | 2 ms | 433 ms | 9 ms |
| ecs | clang++ | debug, one-line change | 110 ms | 1 ms | 122 ms | 13 ms |
| ecs | clang++ | release, from clean | 111 ms | 2 ms | 948 ms | 10 ms |
| ecs | clang++ | release, one-line change | 110 ms | 1 ms | 227 ms | 11 ms |
| ecs | g++ | debug, from clean | 111 ms | 2 ms | 558 ms | 9 ms |
| ecs | g++ | debug, one-line change | 110 ms | 1 ms | 120 ms | 13 ms |
| ecs | g++ | release, from clean | 112 ms | 2 ms | 1231 ms | 10 ms |
| ecs | g++ | release, one-line change | 112 ms | 2 ms | 944 ms | 14 ms |
| expr | clang++ | debug, from clean | 73 ms | 2 ms | 159 ms | 9 ms |
| expr | clang++ | debug, one-line change | 54 ms | 2 ms | 155 ms | 9 ms |
| expr | clang++ | release, from clean | 73 ms | 2 ms | 440 ms | 11 ms |
| expr | clang++ | release, one-line change | 54 ms | 1 ms | 236 ms | 9 ms |
| expr | g++ | debug, from clean | 72 ms | 2 ms | 172 ms | 9 ms |
| expr | g++ | debug, one-line change | 54 ms | 2 ms | 165 ms | 10 ms |
| expr | g++ | release, from clean | 73 ms | 2 ms | 702 ms | 11 ms |
| expr | g++ | release, one-line change | 54 ms | 2 ms | 696 ms | 8 ms |
| frame | clang++ | debug, from clean | 74 ms | 2 ms | 150 ms | 9 ms |
| frame | clang++ | debug, one-line change | 54 ms | 2 ms | 119 ms | 9 ms |
| frame | clang++ | release, from clean | 74 ms | 2 ms | 333 ms | 8 ms |
| frame | clang++ | release, one-line change | 54 ms | 1 ms | 177 ms | 10 ms |
| frame | g++ | debug, from clean | 74 ms | 2 ms | 172 ms | 10 ms |
| frame | g++ | debug, one-line change | 53 ms | 2 ms | 120 ms | 9 ms |
| frame | g++ | release, from clean | 75 ms | 2 ms | 554 ms | 10 ms |
| frame | g++ | release, one-line change | 53 ms | 1 ms | 536 ms | 11 ms |
| generics | clang++ | debug, from clean | 107 ms | 2 ms | 467 ms | 10 ms |
| generics | clang++ | debug, one-line change | 86 ms | 1 ms | 112 ms | 11 ms |
| generics | clang++ | release, from clean | 107 ms | 2 ms | 1144 ms | 10 ms |
| generics | clang++ | release, one-line change | 87 ms | 2 ms | 147 ms | 10 ms |
| generics | g++ | debug, from clean | 105 ms | 2 ms | 618 ms | 10 ms |
| generics | g++ | debug, one-line change | 85 ms | 1 ms | 104 ms | 12 ms |
| generics | g++ | release, from clean | 107 ms | 2 ms | 1090 ms | 9 ms |
| generics | g++ | release, one-line change | 90 ms | 2 ms | 686 ms | 12 ms |
| json | clang++ | debug, from clean | 85 ms | 2 ms | 233 ms | 10 ms |
| json | clang++ | debug, one-line change | 82 ms | 1 ms | 213 ms | 11 ms |
| json | clang++ | release, from clean | 84 ms | 2 ms | 840 ms | 12 ms |
| json | clang++ | release, one-line change | 82 ms | 1 ms | 456 ms | 10 ms |
| json | g++ | debug, from clean | 85 ms | 2 ms | 290 ms | 9 ms |
| json | g++ | debug, one-line change | 84 ms | 1 ms | 256 ms | 11 ms |
| json | g++ | release, from clean | 85 ms | 2 ms | 998 ms | 9 ms |
| json | g++ | release, one-line change | 82 ms | 2 ms | 974 ms | 11 ms |
| nbody | clang++ | debug, from clean | 72 ms | 2 ms | 128 ms | 8 ms |
| nbody | clang++ | debug, one-line change | 52 ms | 2 ms | 107 ms | 10 ms |
| nbody | clang++ | release, from clean | 73 ms | 2 ms | 274 ms | 9 ms |
| nbody | clang++ | release, one-line change | 54 ms | 1 ms | 148 ms | 9 ms |
| nbody | g++ | debug, from clean | 72 ms | 2 ms | 133 ms | 8 ms |
| nbody | g++ | debug, one-line change | 52 ms | 2 ms | 103 ms | 10 ms |
| nbody | g++ | release, from clean | 72 ms | 2 ms | 417 ms | 10 ms |
| nbody | g++ | release, one-line change | 53 ms | 2 ms | 403 ms | 8 ms |
| raytrace | clang++ | debug, from clean | 71 ms | 2 ms | 129 ms | 10 ms |
| raytrace | clang++ | debug, one-line change | 52 ms | 2 ms | 126 ms | 9 ms |
| raytrace | clang++ | release, from clean | 71 ms | 2 ms | 300 ms | 10 ms |
| raytrace | clang++ | release, one-line change | 50 ms | 1 ms | 178 ms | 11 ms |
| raytrace | g++ | debug, from clean | 71 ms | 2 ms | 124 ms | 10 ms |
| raytrace | g++ | debug, one-line change | 50 ms | 2 ms | 120 ms | 9 ms |
| raytrace | g++ | release, from clean | 71 ms | 2 ms | 455 ms | 10 ms |
| raytrace | g++ | release, one-line change | 52 ms | 2 ms | 450 ms | 9 ms |
| words | clang++ | debug, from clean | 72 ms | 2 ms | 151 ms | 8 ms |
| words | clang++ | debug, one-line change | 53 ms | 2 ms | 113 ms | 10 ms |
| words | clang++ | release, from clean | 72 ms | 2 ms | 333 ms | 9 ms |
| words | clang++ | release, one-line change | 52 ms | 1 ms | 177 ms | 9 ms |
| words | g++ | debug, from clean | 72 ms | 2 ms | 169 ms | 10 ms |
| words | g++ | debug, one-line change | 52 ms | 2 ms | 110 ms | 9 ms |
| words | g++ | release, from clean | 71 ms | 2 ms | 654 ms | 10 ms |
| words | g++ | release, one-line change | 53 ms | 2 ms | 636 ms | 8 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.1 MiB | 1.49 s | 0.97× | 1.05× |
| ecs | collect | 241 ms | 2.0 MiB | 1.66 s | 0.50× | 0.44× |
| ecs | disjoint | 113 ms | 2.0 MiB | 1.66 s | 1.07× | 0.94× |
| ecs | cell | 241 ms | 2.0 MiB | 1.66 s | 0.50× | 0.44× |
| expr | idiomatic | 122 ms | 83.9 MiB | 1.51 s | 0.95× | 0.91× |
| frame | idiomatic | 286 ms | 3.3 MiB | 1.38 s | 0.71× | 0.87× |
| generics | idiomatic | 533 ms | 22.4 MiB | 1.68 s | 0.88× | 0.95× |
| json | idiomatic | 201 ms | 195.0 MiB | 1.65 s | 1.01× | 1.03× |
| nbody | idiomatic | 312 ms | 2.5 MiB | 1.58 s | 0.93× | 1.10× |
| raytrace | idiomatic | 504 ms | 3.8 MiB | 1.37 s | 0.91× | 1.18× |
| words | idiomatic | 149 ms | 36.7 MiB | 1.52 s | 0.91× | 0.91× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C++ again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C++. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fwrapv -fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190) and `--param inline-unit-growth=100` (T-0234). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Dazzle: commit 0c9e34a
- Load average before / after: 1.08 / 1.62
