| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 307 ms | 410 ms | 0.75× | 7.9 MiB / 12.7 MiB | 0.35 s / 0.46 s |
| astar | g++ | 338 ms | 397 ms | 0.85× | 7.7 MiB / 12.7 MiB | 0.60 s / 0.39 s |
| ecs | clang++ | 129 ms | 182 ms | 0.71× | 2.0 MiB / 3.8 MiB | 0.64 s / 0.74 s |
| ecs | g++ | 104 ms | 125 ms | 0.83× | 1.5 MiB / 3.8 MiB | 1.02 s / 0.78 s |
| expr | clang++ | 102 ms | 126 ms | 0.81× | 86.4 MiB / 122.6 MiB | 0.39 s / 0.62 s |
| expr | g++ | 104 ms | 132 ms | 0.79× | 86.6 MiB / 122.6 MiB | 0.87 s / 0.53 s |
| frame | clang++ | 192 ms | 276 ms | 0.69× | 3.1 MiB / 4.7 MiB | 0.32 s / 0.35 s |
| frame | g++ | 207 ms | 280 ms | 0.74× | 2.6 MiB / 4.7 MiB | 0.54 s / 0.33 s |
| generics | clang++ | 477 ms | 542 ms | 0.88× | 21.2 MiB / 24.6 MiB | 0.88 s / 0.89 s |
| generics | g++ | 505 ms | 536 ms | 0.94× | 21.2 MiB / 24.6 MiB | 0.93 s / 0.92 s |
| json | clang++ | 144 ms | 221 ms | 0.65× | 172.9 MiB / 180.9 MiB | 0.73 s / 0.72 s |
| json | g++ | 150 ms | 207 ms | 0.72× | 172.7 MiB / 179.7 MiB | 0.86 s / 0.70 s |
| nbody | clang++ | 257 ms | 268 ms | 0.96× | 2.4 MiB / 3.6 MiB | 0.29 s / 0.35 s |
| nbody | g++ | 300 ms | 310 ms | 0.97× | 2.0 MiB / 3.6 MiB | 0.46 s / 0.29 s |
| raytrace | clang++ | 467 ms | 454 ms | 1.03× | 3.3 MiB / 5.0 MiB | 0.31 s / 0.34 s |
| raytrace | g++ | 616 ms | 629 ms | 0.98× | 3.3 MiB / 5.0 MiB | 0.50 s / 0.30 s |
| words | clang++ | 125 ms | 155 ms | 0.80× | 31.2 MiB / 32.2 MiB | 0.33 s / 0.42 s |
| words | g++ | 127 ms | 164 ms | 0.78× | 31.1 MiB / 32.4 MiB | 0.70 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.17 s / 0.31 s / 0.17 s | 0.16 s / 0.31 s / 0.08 s | 0.35 s / 0.46 s / 1.49 s | 0.34 s / 0.45 s / 1.46 s |
| astar | g++ | 0.17 s / 0.32 s / 0.17 s | 0.15 s / 0.31 s / 0.08 s | 0.60 s / 0.39 s / 1.49 s | 0.59 s / 0.38 s / 1.46 s |
| ecs | clang++ | 0.30 s / 0.51 s / 0.24 s | 0.25 s / 0.51 s / 0.08 s | 0.64 s / 0.74 s / 1.66 s | 0.58 s / 0.74 s / 1.55 s |
| ecs | g++ | 0.32 s / 0.59 s / 0.24 s | 0.26 s / 0.59 s / 0.08 s | 1.02 s / 0.78 s / 1.66 s | 1.02 s / 0.77 s / 1.55 s |
| expr | clang++ | 0.18 s / 0.47 s / 0.17 s | 0.17 s / 0.46 s / 0.08 s | 0.39 s / 0.62 s / 1.50 s | 0.38 s / 0.63 s / 1.48 s |
| expr | g++ | 0.17 s / 0.52 s / 0.17 s | 0.16 s / 0.52 s / 0.08 s | 0.87 s / 0.53 s / 1.50 s | 0.86 s / 0.53 s / 1.48 s |
| frame | clang++ | 0.16 s / 0.22 s / 0.13 s | 0.15 s / 0.22 s / 0.08 s | 0.32 s / 0.35 s / 1.39 s | 0.28 s / 0.35 s / 1.36 s |
| frame | g++ | 0.15 s / 0.21 s / 0.13 s | 0.14 s / 0.21 s / 0.08 s | 0.54 s / 0.33 s / 1.39 s | 0.53 s / 0.33 s / 1.36 s |
| generics | clang++ | 0.30 s / 0.38 s / 0.17 s | 0.18 s / 0.38 s / 0.08 s | 0.88 s / 0.89 s / 1.68 s | 0.62 s / 0.89 s / 1.65 s |
| generics | g++ | 0.33 s / 0.47 s / 0.17 s | 0.16 s / 0.47 s / 0.08 s | 0.93 s / 0.92 s / 1.68 s | 0.78 s / 0.91 s / 1.65 s |
| json | clang++ | 0.21 s / 0.40 s / 0.15 s | 0.21 s / 0.40 s / 0.08 s | 0.73 s / 0.72 s / 1.65 s | 0.72 s / 0.72 s / 1.62 s |
| json | g++ | 0.22 s / 0.47 s / 0.15 s | 0.21 s / 0.47 s / 0.08 s | 0.86 s / 0.70 s / 1.65 s | 0.86 s / 0.70 s / 1.62 s |
| nbody | clang++ | 0.16 s / 0.28 s / 0.15 s | 0.15 s / 0.28 s / 0.08 s | 0.29 s / 0.35 s / 1.58 s | 0.23 s / 0.35 s / 1.55 s |
| nbody | g++ | 0.14 s / 0.25 s / 0.15 s | 0.13 s / 0.25 s / 0.08 s | 0.46 s / 0.29 s / 1.58 s | 0.45 s / 0.29 s / 1.55 s |
| raytrace | clang++ | 0.17 s / 0.28 s / 0.13 s | 0.16 s / 0.28 s / 0.08 s | 0.31 s / 0.34 s / 1.36 s | 0.28 s / 0.34 s / 1.34 s |
| raytrace | g++ | 0.15 s / 0.25 s / 0.13 s | 0.14 s / 0.25 s / 0.08 s | 0.50 s / 0.30 s / 1.36 s | 0.49 s / 0.30 s / 1.34 s |
| words | clang++ | 0.18 s / 0.29 s / 0.17 s | 0.16 s / 0.28 s / 0.08 s | 0.33 s / 0.42 s / 1.51 s | 0.32 s / 0.42 s / 1.49 s |
| words | g++ | 0.17 s / 0.27 s / 0.17 s | 0.14 s / 0.28 s / 0.08 s | 0.70 s / 0.42 s / 1.51 s | 0.69 s / 0.41 s / 1.49 s |

Dazzle in debug with the TCC a release ships, which builds when no compiler is named:

| Program | From clean | One-line change | Memory, from clean |
|---|---:|---:|---:|
| astar | 0.10 s | 0.09 s | 63.8 MiB |
| ecs | 0.15 s | 0.15 s | 75.7 MiB |
| expr | 0.10 s | 0.09 s | 61.5 MiB |
| frame | 0.10 s | 0.09 s | 57.2 MiB |
| generics | 0.13 s | 0.12 s | 72.1 MiB |
| json | 0.11 s | 0.11 s | 63.2 MiB |
| nbody | 0.09 s | 0.09 s | 56.3 MiB |
| raytrace | 0.09 s | 0.09 s | 57.5 MiB |
| words | 0.10 s | 0.09 s | 58.9 MiB |

Build memory from clean, Dazzle / C++ / Rust: the most the build's processes held at once.

| Program | Compiler | debug, from clean | release, from clean |
|---|---|---:|---:|
| astar | clang++ | 180.9 MiB / 138.3 MiB / 210.0 MiB | 178.5 MiB / 134.2 MiB / 229.7 MiB |
| astar | g++ | 102.5 MiB / 97.1 MiB / 210.0 MiB | 117.7 MiB / 82.8 MiB / 229.7 MiB |
| ecs | clang++ | 201.3 MiB / 150.2 MiB / 201.5 MiB | 219.2 MiB / 140.7 MiB / 236.9 MiB |
| ecs | g++ | 141.0 MiB / 140.4 MiB / 201.5 MiB | 169.1 MiB / 114.8 MiB / 236.9 MiB |
| expr | clang++ | 179.2 MiB / 146.7 MiB / 208.1 MiB | 182.8 MiB / 140.8 MiB / 230.9 MiB |
| expr | g++ | 100.3 MiB / 139.6 MiB / 208.1 MiB | 130.3 MiB / 111.7 MiB / 230.9 MiB |
| frame | clang++ | 165.5 MiB / 125.8 MiB / 193.8 MiB | 174.7 MiB / 125.8 MiB / 221.8 MiB |
| frame | g++ | 106.6 MiB / 75.3 MiB / 193.8 MiB | 114.7 MiB / 67.7 MiB / 221.8 MiB |
| generics | clang++ | 197.1 MiB / 142.7 MiB / 205.5 MiB | 191.0 MiB / 136.2 MiB / 227.1 MiB |
| generics | g++ | 129.0 MiB / 116.1 MiB / 205.5 MiB | 178.4 MiB / 94.4 MiB / 227.1 MiB |
| json | clang++ | 183.3 MiB / 141.2 MiB / 194.5 MiB | 212.2 MiB / 136.6 MiB / 232.1 MiB |
| json | g++ | 116.2 MiB / 121.1 MiB / 194.5 MiB | 180.7 MiB / 96.7 MiB / 232.1 MiB |
| nbody | clang++ | 167.4 MiB / 139.2 MiB / 197.7 MiB | 174.1 MiB / 138.2 MiB / 228.4 MiB |
| nbody | g++ | 93.7 MiB / 88.5 MiB / 197.7 MiB | 111.9 MiB / 78.3 MiB / 228.4 MiB |
| raytrace | clang++ | 210.9 MiB / 137.5 MiB / 195.1 MiB | 175.2 MiB / 134.0 MiB / 221.8 MiB |
| raytrace | g++ | 95.0 MiB / 88.6 MiB / 195.1 MiB | 115.1 MiB / 79.8 MiB / 221.8 MiB |
| words | clang++ | 166.0 MiB / 136.0 MiB / 210.5 MiB | 180.1 MiB / 133.0 MiB / 226.9 MiB |
| words | g++ | 109.2 MiB / 93.3 MiB / 210.5 MiB | 121.0 MiB / 81.9 MiB / 226.9 MiB |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 78 ms | 2 ms | 87 ms | 7 ms |
| astar | clang++ | debug, one-line change | 68 ms | 2 ms | 84 ms | 9 ms |
| astar | clang++ | release, from clean | 79 ms | 2 ms | 257 ms | 7 ms |
| astar | clang++ | release, one-line change | 70 ms | 2 ms | 256 ms | 8 ms |
| astar | g++ | debug, from clean | 80 ms | 2 ms | 78 ms | 7 ms |
| astar | g++ | debug, one-line change | 70 ms | 2 ms | 74 ms | 9 ms |
| astar | g++ | release, from clean | 79 ms | 2 ms | 515 ms | 8 ms |
| astar | g++ | release, one-line change | 69 ms | 2 ms | 514 ms | 9 ms |
| ecs | clang++ | debug, from clean | 127 ms | 2 ms | 160 ms | 7 ms |
| ecs | clang++ | debug, one-line change | 126 ms | 2 ms | 115 ms | 10 ms |
| ecs | clang++ | release, from clean | 126 ms | 2 ms | 504 ms | 8 ms |
| ecs | clang++ | release, one-line change | 125 ms | 2 ms | 441 ms | 12 ms |
| ecs | g++ | debug, from clean | 127 ms | 2 ms | 182 ms | 8 ms |
| ecs | g++ | debug, one-line change | 126 ms | 2 ms | 122 ms | 10 ms |
| ecs | g++ | release, from clean | 127 ms | 2 ms | 885 ms | 8 ms |
| ecs | g++ | release, one-line change | 126 ms | 2 ms | 877 ms | 11 ms |
| expr | clang++ | debug, from clean | 79 ms | 2 ms | 92 ms | 7 ms |
| expr | clang++ | debug, one-line change | 68 ms | 2 ms | 92 ms | 8 ms |
| expr | clang++ | release, from clean | 79 ms | 2 ms | 301 ms | 7 ms |
| expr | clang++ | release, one-line change | 68 ms | 2 ms | 301 ms | 9 ms |
| expr | g++ | debug, from clean | 78 ms | 2 ms | 85 ms | 8 ms |
| expr | g++ | debug, one-line change | 68 ms | 2 ms | 85 ms | 7 ms |
| expr | g++ | release, from clean | 80 ms | 2 ms | 781 ms | 11 ms |
| expr | g++ | release, one-line change | 69 ms | 2 ms | 780 ms | 9 ms |
| frame | clang++ | debug, from clean | 77 ms | 2 ms | 76 ms | 7 ms |
| frame | clang++ | debug, one-line change | 68 ms | 2 ms | 76 ms | 9 ms |
| frame | clang++ | release, from clean | 76 ms | 2 ms | 238 ms | 8 ms |
| frame | clang++ | release, one-line change | 67 ms | 2 ms | 202 ms | 7 ms |
| frame | g++ | debug, from clean | 78 ms | 2 ms | 60 ms | 7 ms |
| frame | g++ | debug, one-line change | 67 ms | 2 ms | 61 ms | 7 ms |
| frame | g++ | release, from clean | 77 ms | 2 ms | 450 ms | 7 ms |
| frame | g++ | release, one-line change | 67 ms | 2 ms | 450 ms | 7 ms |
| generics | clang++ | debug, from clean | 104 ms | 2 ms | 182 ms | 8 ms |
| generics | clang++ | debug, one-line change | 93 ms | 2 ms | 73 ms | 10 ms |
| generics | clang++ | release, from clean | 103 ms | 2 ms | 763 ms | 8 ms |
| generics | clang++ | release, one-line change | 92 ms | 2 ms | 521 ms | 9 ms |
| generics | g++ | debug, from clean | 104 ms | 2 ms | 212 ms | 9 ms |
| generics | g++ | debug, one-line change | 93 ms | 2 ms | 56 ms | 10 ms |
| generics | g++ | release, from clean | 105 ms | 2 ms | 819 ms | 8 ms |
| generics | g++ | release, one-line change | 92 ms | 2 ms | 674 ms | 11 ms |
| json | clang++ | debug, from clean | 89 ms | 2 ms | 114 ms | 7 ms |
| json | clang++ | debug, one-line change | 87 ms | 2 ms | 112 ms | 8 ms |
| json | clang++ | release, from clean | 88 ms | 2 ms | 630 ms | 8 ms |
| json | clang++ | release, one-line change | 86 ms | 2 ms | 626 ms | 9 ms |
| json | g++ | debug, from clean | 88 ms | 2 ms | 118 ms | 8 ms |
| json | g++ | debug, one-line change | 87 ms | 2 ms | 116 ms | 7 ms |
| json | g++ | release, from clean | 90 ms | 2 ms | 764 ms | 7 ms |
| json | g++ | release, one-line change | 87 ms | 2 ms | 766 ms | 9 ms |
| nbody | clang++ | debug, from clean | 76 ms | 2 ms | 73 ms | 6 ms |
| nbody | clang++ | debug, one-line change | 66 ms | 2 ms | 75 ms | 9 ms |
| nbody | clang++ | release, from clean | 76 ms | 2 ms | 204 ms | 7 ms |
| nbody | clang++ | release, one-line change | 66 ms | 2 ms | 155 ms | 9 ms |
| nbody | g++ | debug, from clean | 78 ms | 2 ms | 59 ms | 6 ms |
| nbody | g++ | debug, one-line change | 65 ms | 2 ms | 59 ms | 7 ms |
| nbody | g++ | release, from clean | 77 ms | 2 ms | 374 ms | 7 ms |
| nbody | g++ | release, one-line change | 66 ms | 2 ms | 374 ms | 6 ms |
| raytrace | clang++ | debug, from clean | 77 ms | 2 ms | 82 ms | 6 ms |
| raytrace | clang++ | debug, one-line change | 66 ms | 2 ms | 82 ms | 9 ms |
| raytrace | clang++ | release, from clean | 75 ms | 3 ms | 224 ms | 9 ms |
| raytrace | clang++ | release, one-line change | 66 ms | 2 ms | 201 ms | 10 ms |
| raytrace | g++ | debug, from clean | 75 ms | 2 ms | 67 ms | 6 ms |
| raytrace | g++ | debug, one-line change | 65 ms | 2 ms | 67 ms | 7 ms |
| raytrace | g++ | release, from clean | 78 ms | 2 ms | 415 ms | 7 ms |
| raytrace | g++ | release, one-line change | 66 ms | 2 ms | 416 ms | 9 ms |
| words | clang++ | debug, from clean | 77 ms | 2 ms | 91 ms | 6 ms |
| words | clang++ | debug, one-line change | 66 ms | 2 ms | 80 ms | 8 ms |
| words | clang++ | release, from clean | 75 ms | 2 ms | 245 ms | 7 ms |
| words | clang++ | release, one-line change | 66 ms | 2 ms | 241 ms | 8 ms |
| words | g++ | debug, from clean | 76 ms | 2 ms | 82 ms | 6 ms |
| words | g++ | debug, one-line change | 68 ms | 2 ms | 66 ms | 8 ms |
| words | g++ | release, from clean | 76 ms | 2 ms | 610 ms | 9 ms |
| words | g++ | release, one-line change | 66 ms | 2 ms | 613 ms | 8 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.1 MiB | 1.49 s | 0.95× | 1.05× |
| ecs | collect | 241 ms | 2.1 MiB | 1.66 s | 0.54× | 0.43× |
| ecs | disjoint | 112 ms | 2.0 MiB | 1.66 s | 1.15× | 0.93× |
| ecs | cell | 240 ms | 1.9 MiB | 1.66 s | 0.54× | 0.43× |
| expr | idiomatic | 120 ms | 83.8 MiB | 1.50 s | 0.84× | 0.87× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.39 s | 0.68× | 0.74× |
| generics | idiomatic | 530 ms | 22.4 MiB | 1.68 s | 0.90× | 0.95× |
| json | idiomatic | 203 ms | 195.2 MiB | 1.65 s | 0.71× | 0.74× |
| nbody | idiomatic | 304 ms | 2.5 MiB | 1.58 s | 0.85× | 0.99× |
| raytrace | idiomatic | 497 ms | 3.9 MiB | 1.36 s | 0.94× | 1.24× |
| words | idiomatic | 149 ms | 36.8 MiB | 1.51 s | 0.84× | 0.86× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190), `--param inline-unit-growth=100` (T-0234) and `-funswitch-loops` (T-0436). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Layout: every function and loop aligned to 64 bytes, in all three languages (T-0346).
- Dazzle: commit 8e97ffa6
- Load average before / after: 1.19 / 2.91
