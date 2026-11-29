| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 326 ms | 414 ms | 0.79× | 7.6 MiB / 12.7 MiB | 0.55 s / 0.44 s |
| astar | g++ | 341 ms | 397 ms | 0.86× | 7.6 MiB / 12.7 MiB | 0.70 s / 0.39 s |
| ecs | clang++ | 131 ms | 186 ms | 0.71× | 1.5 MiB / 3.8 MiB | 1.17 s / 0.73 s |
| ecs | g++ | 132 ms | 124 ms | 1.06× | 1.5 MiB / 3.8 MiB | 1.30 s / 0.77 s |
| expr | clang++ | 117 ms | 134 ms | 0.88× | 109.2 MiB / 150.6 MiB | 0.53 s / 0.56 s |
| expr | g++ | 112 ms | 146 ms | 0.77× | 109.1 MiB / 150.6 MiB | 0.76 s / 0.50 s |
| frame | clang++ | 209 ms | 275 ms | 0.76× | 2.7 MiB / 4.6 MiB | 0.45 s / 0.34 s |
| frame | g++ | 259 ms | 275 ms | 0.94× | 2.6 MiB / 4.7 MiB | 0.59 s / 0.33 s |
| generics | clang++ | 473 ms | 544 ms | 0.87× | 20.9 MiB / 25.3 MiB | 1.26 s / 0.88 s |
| generics | g++ | 506 ms | 541 ms | 0.93× | 21.5 MiB / 25.6 MiB | 1.29 s / 0.91 s |
| json | clang++ | 198 ms | 218 ms | 0.91× | 164.7 MiB / 179.7 MiB | 1.06 s / 0.71 s |
| json | g++ | 207 ms | 206 ms | 1.01× | 165.2 MiB / 180.9 MiB | 1.22 s / 0.70 s |
| nbody | clang++ | 289 ms | 269 ms | 1.07× | 2.1 MiB / 3.6 MiB | 0.38 s / 0.35 s |
| nbody | g++ | 341 ms | 312 ms | 1.09× | 2.1 MiB / 3.7 MiB | 0.46 s / 0.29 s |
| raytrace | clang++ | 478 ms | 454 ms | 1.05× | 3.4 MiB / 5.0 MiB | 0.36 s / 0.33 s |
| raytrace | g++ | 591 ms | 623 ms | 0.95× | 3.2 MiB / 5.0 MiB | 0.48 s / 0.30 s |
| words | clang++ | 132 ms | 154 ms | 0.86× | 30.9 MiB / 32.2 MiB | 0.48 s / 0.42 s |
| words | g++ | 135 ms | 166 ms | 0.81× | 31.0 MiB / 32.1 MiB | 0.69 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.30 s / 0.31 s / 0.16 s | 0.18 s / 0.31 s / 0.08 s | 0.55 s / 0.44 s / 1.49 s | 0.38 s / 0.44 s / 1.47 s |
| astar | g++ | 0.33 s / 0.32 s / 0.16 s | 0.17 s / 0.32 s / 0.08 s | 0.70 s / 0.39 s / 1.49 s | 0.59 s / 0.39 s / 1.47 s |
| ecs | clang++ | 0.59 s / 0.50 s / 0.24 s | 0.28 s / 0.50 s / 0.08 s | 1.17 s / 0.73 s / 1.66 s | 0.76 s / 0.73 s / 1.55 s |
| ecs | g++ | 0.71 s / 0.59 s / 0.24 s | 0.27 s / 0.60 s / 0.08 s | 1.30 s / 0.77 s / 1.66 s | 1.04 s / 0.78 s / 1.55 s |
| expr | clang++ | 0.23 s / 0.42 s / 0.17 s | 0.21 s / 0.42 s / 0.08 s | 0.53 s / 0.56 s / 1.50 s | 0.50 s / 0.56 s / 1.48 s |
| expr | g++ | 0.25 s / 0.47 s / 0.17 s | 0.22 s / 0.47 s / 0.08 s | 0.76 s / 0.50 s / 1.50 s | 0.73 s / 0.50 s / 1.48 s |
| frame | clang++ | 0.23 s / 0.22 s / 0.13 s | 0.18 s / 0.22 s / 0.08 s | 0.45 s / 0.34 s / 1.38 s | 0.37 s / 0.34 s / 1.35 s |
| frame | g++ | 0.25 s / 0.21 s / 0.13 s | 0.18 s / 0.21 s / 0.08 s | 0.59 s / 0.33 s / 1.38 s | 0.54 s / 0.32 s / 1.35 s |
| generics | clang++ | 0.58 s / 0.37 s / 0.17 s | 0.21 s / 0.38 s / 0.08 s | 1.26 s / 0.88 s / 1.68 s | 0.64 s / 0.88 s / 1.66 s |
| generics | g++ | 0.73 s / 0.47 s / 0.17 s | 0.20 s / 0.47 s / 0.08 s | 1.29 s / 0.91 s / 1.68 s | 0.90 s / 0.91 s / 1.66 s |
| json | clang++ | 0.32 s / 0.40 s / 0.15 s | 0.30 s / 0.40 s / 0.08 s | 1.06 s / 0.71 s / 1.65 s | 1.04 s / 0.71 s / 1.62 s |
| json | g++ | 0.38 s / 0.47 s / 0.15 s | 0.35 s / 0.47 s / 0.08 s | 1.22 s / 0.70 s / 1.65 s | 1.20 s / 0.70 s / 1.62 s |
| nbody | clang++ | 0.21 s / 0.28 s / 0.15 s | 0.17 s / 0.28 s / 0.08 s | 0.38 s / 0.35 s / 1.59 s | 0.31 s / 0.35 s / 1.55 s |
| nbody | g++ | 0.21 s / 0.25 s / 0.15 s | 0.15 s / 0.25 s / 0.08 s | 0.46 s / 0.29 s / 1.59 s | 0.42 s / 0.29 s / 1.55 s |
| raytrace | clang++ | 0.20 s / 0.27 s / 0.13 s | 0.18 s / 0.27 s / 0.08 s | 0.36 s / 0.33 s / 1.37 s | 0.34 s / 0.34 s / 1.34 s |
| raytrace | g++ | 0.20 s / 0.25 s / 0.13 s | 0.17 s / 0.25 s / 0.08 s | 0.48 s / 0.30 s / 1.37 s | 0.45 s / 0.30 s / 1.34 s |
| words | clang++ | 0.23 s / 0.28 s / 0.17 s | 0.17 s / 0.28 s / 0.08 s | 0.48 s / 0.42 s / 1.51 s | 0.40 s / 0.42 s / 1.49 s |
| words | g++ | 0.24 s / 0.27 s / 0.17 s | 0.17 s / 0.27 s / 0.08 s | 0.69 s / 0.42 s / 1.51 s | 0.64 s / 0.42 s / 1.49 s |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C++ compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 82 ms | 2 ms | 209 ms | 10 ms |
| astar | clang++ | debug, one-line change | 58 ms | 1 ms | 109 ms | 10 ms |
| astar | clang++ | release, from clean | 78 ms | 2 ms | 460 ms | 8 ms |
| astar | clang++ | release, one-line change | 60 ms | 1 ms | 309 ms | 9 ms |
| astar | g++ | debug, from clean | 78 ms | 2 ms | 242 ms | 11 ms |
| astar | g++ | debug, one-line change | 58 ms | 1 ms | 103 ms | 11 ms |
| astar | g++ | release, from clean | 80 ms | 2 ms | 607 ms | 12 ms |
| astar | g++ | release, one-line change | 58 ms | 2 ms | 517 ms | 9 ms |
| ecs | clang++ | debug, from clean | 151 ms | 2 ms | 423 ms | 12 ms |
| ecs | clang++ | debug, one-line change | 151 ms | 2 ms | 113 ms | 13 ms |
| ecs | clang++ | release, from clean | 151 ms | 2 ms | 1011 ms | 9 ms |
| ecs | clang++ | release, one-line change | 150 ms | 2 ms | 601 ms | 11 ms |
| ecs | g++ | debug, from clean | 152 ms | 2 ms | 549 ms | 11 ms |
| ecs | g++ | debug, one-line change | 149 ms | 1 ms | 107 ms | 13 ms |
| ecs | g++ | release, from clean | 152 ms | 2 ms | 1137 ms | 9 ms |
| ecs | g++ | release, one-line change | 150 ms | 2 ms | 872 ms | 13 ms |
| expr | clang++ | debug, from clean | 76 ms | 2 ms | 148 ms | 8 ms |
| expr | clang++ | debug, one-line change | 56 ms | 2 ms | 145 ms | 9 ms |
| expr | clang++ | release, from clean | 76 ms | 2 ms | 445 ms | 8 ms |
| expr | clang++ | release, one-line change | 55 ms | 1 ms | 438 ms | 9 ms |
| expr | g++ | debug, from clean | 75 ms | 2 ms | 160 ms | 10 ms |
| expr | g++ | debug, one-line change | 55 ms | 2 ms | 154 ms | 9 ms |
| expr | g++ | release, from clean | 76 ms | 2 ms | 670 ms | 11 ms |
| expr | g++ | release, one-line change | 55 ms | 2 ms | 663 ms | 11 ms |
| frame | clang++ | debug, from clean | 77 ms | 2 ms | 146 ms | 9 ms |
| frame | clang++ | debug, one-line change | 57 ms | 2 ms | 111 ms | 9 ms |
| frame | clang++ | release, from clean | 78 ms | 2 ms | 358 ms | 8 ms |
| frame | clang++ | release, one-line change | 58 ms | 1 ms | 295 ms | 11 ms |
| frame | g++ | debug, from clean | 77 ms | 2 ms | 168 ms | 8 ms |
| frame | g++ | debug, one-line change | 56 ms | 2 ms | 110 ms | 10 ms |
| frame | g++ | release, from clean | 78 ms | 2 ms | 506 ms | 9 ms |
| frame | g++ | release, one-line change | 57 ms | 1 ms | 473 ms | 10 ms |
| generics | clang++ | debug, from clean | 112 ms | 2 ms | 456 ms | 9 ms |
| generics | clang++ | debug, one-line change | 91 ms | 1 ms | 105 ms | 11 ms |
| generics | clang++ | release, from clean | 113 ms | 2 ms | 1138 ms | 8 ms |
| generics | clang++ | release, one-line change | 92 ms | 2 ms | 538 ms | 8 ms |
| generics | g++ | debug, from clean | 112 ms | 2 ms | 606 ms | 9 ms |
| generics | g++ | debug, one-line change | 91 ms | 1 ms | 97 ms | 11 ms |
| generics | g++ | release, from clean | 111 ms | 2 ms | 1162 ms | 12 ms |
| generics | g++ | release, one-line change | 93 ms | 2 ms | 793 ms | 10 ms |
| json | clang++ | debug, from clean | 85 ms | 2 ms | 228 ms | 9 ms |
| json | clang++ | debug, one-line change | 85 ms | 1 ms | 206 ms | 12 ms |
| json | clang++ | release, from clean | 86 ms | 2 ms | 962 ms | 9 ms |
| json | clang++ | release, one-line change | 85 ms | 2 ms | 945 ms | 9 ms |
| json | g++ | debug, from clean | 86 ms | 2 ms | 287 ms | 10 ms |
| json | g++ | debug, one-line change | 85 ms | 1 ms | 249 ms | 10 ms |
| json | g++ | release, from clean | 86 ms | 2 ms | 1121 ms | 11 ms |
| json | g++ | release, one-line change | 85 ms | 2 ms | 1102 ms | 12 ms |
| nbody | clang++ | debug, from clean | 76 ms | 2 ms | 128 ms | 8 ms |
| nbody | clang++ | debug, one-line change | 54 ms | 1 ms | 104 ms | 11 ms |
| nbody | clang++ | release, from clean | 76 ms | 2 ms | 293 ms | 7 ms |
| nbody | clang++ | release, one-line change | 55 ms | 1 ms | 248 ms | 10 ms |
| nbody | g++ | debug, from clean | 75 ms | 2 ms | 130 ms | 8 ms |
| nbody | g++ | debug, one-line change | 54 ms | 2 ms | 90 ms | 8 ms |
| nbody | g++ | release, from clean | 76 ms | 2 ms | 377 ms | 8 ms |
| nbody | g++ | release, one-line change | 54 ms | 1 ms | 358 ms | 9 ms |
| raytrace | clang++ | debug, from clean | 72 ms | 2 ms | 118 ms | 9 ms |
| raytrace | clang++ | debug, one-line change | 52 ms | 2 ms | 116 ms | 9 ms |
| raytrace | clang++ | release, from clean | 75 ms | 2 ms | 276 ms | 10 ms |
| raytrace | clang++ | release, one-line change | 53 ms | 1 ms | 273 ms | 8 ms |
| raytrace | g++ | debug, from clean | 72 ms | 2 ms | 111 ms | 10 ms |
| raytrace | g++ | debug, one-line change | 52 ms | 2 ms | 109 ms | 9 ms |
| raytrace | g++ | release, from clean | 72 ms | 2 ms | 396 ms | 9 ms |
| raytrace | g++ | release, one-line change | 54 ms | 1 ms | 391 ms | 8 ms |
| words | clang++ | debug, from clean | 75 ms | 2 ms | 142 ms | 10 ms |
| words | clang++ | debug, one-line change | 54 ms | 2 ms | 108 ms | 9 ms |
| words | clang++ | release, from clean | 75 ms | 2 ms | 392 ms | 8 ms |
| words | clang++ | release, one-line change | 55 ms | 1 ms | 332 ms | 9 ms |
| words | g++ | debug, from clean | 74 ms | 2 ms | 157 ms | 9 ms |
| words | g++ | debug, one-line change | 54 ms | 2 ms | 104 ms | 10 ms |
| words | g++ | release, from clean | 75 ms | 2 ms | 601 ms | 9 ms |
| words | g++ | release, one-line change | 54 ms | 2 ms | 570 ms | 10 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 323 ms | 9.0 MiB | 1.49 s | 1.01× | 1.06× |
| ecs | collect | 242 ms | 2.1 MiB | 1.66 s | 0.54× | 0.54× |
| ecs | disjoint | 112 ms | 2.0 MiB | 1.66 s | 1.17× | 1.17× |
| ecs | cell | 240 ms | 2.0 MiB | 1.66 s | 0.55× | 0.55× |
| expr | idiomatic | 121 ms | 84.0 MiB | 1.50 s | 0.97× | 0.93× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.38 s | 0.74× | 0.92× |
| generics | idiomatic | 533 ms | 22.1 MiB | 1.68 s | 0.89× | 0.95× |
| json | idiomatic | 198 ms | 195.5 MiB | 1.65 s | 1.00× | 1.04× |
| nbody | idiomatic | 310 ms | 2.5 MiB | 1.59 s | 0.93× | 1.10× |
| raytrace | idiomatic | 505 ms | 3.8 MiB | 1.37 s | 0.95× | 1.17× |
| words | idiomatic | 148 ms | 36.5 MiB | 1.51 s | 0.89× | 0.91× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C++ again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C++. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fwrapv -fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190) and `--param inline-unit-growth=100` (T-0234). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Dazzle: commit cebc50a plus uncommitted changes to the compiler or the programs
- Load average before / after: 0.6 / 1.92
