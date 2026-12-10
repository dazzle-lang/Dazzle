| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 304 ms | 410 ms | 0.74× | 9.7 MiB / 12.7 MiB | 0.40 s / 0.45 s |
| astar | g++ | 330 ms | 396 ms | 0.83× | 9.4 MiB / 12.7 MiB | 0.73 s / 0.38 s |
| ecs | clang++ | 125 ms | 183 ms | 0.69× | 2.1 MiB / 3.9 MiB | 0.89 s / 0.73 s |
| ecs | g++ | 92 ms | 126 ms | 0.73× | 1.6 MiB / 3.9 MiB | 1.14 s / 0.77 s |
| ecs_frames | clang++ | 226 ms | 323 ms | 0.70× | 10.0 MiB / 12.3 MiB | 1.04 s / 1.06 s |
| ecs_frames | g++ | 205 ms | 271 ms | 0.76× | 9.7 MiB / 12.3 MiB | 1.01 s / 1.05 s |
| expr | clang++ | 90 ms | 126 ms | 0.71× | 85.5 MiB / 122.7 MiB | 0.44 s / 0.62 s |
| expr | g++ | 93 ms | 132 ms | 0.70× | 85.6 MiB / 122.6 MiB | 0.79 s / 0.53 s |
| frame | clang++ | 188 ms | 276 ms | 0.68× | 2.8 MiB / 4.7 MiB | 0.40 s / 0.35 s |
| frame | g++ | 213 ms | 274 ms | 0.78× | 2.5 MiB / 4.7 MiB | 0.69 s / 0.33 s |
| frame_systems | clang++ | 3125 ms | 6708 ms | 0.47× | 21.2 MiB / 23.4 MiB | 0.48 s / 0.79 s |
| frame_systems | g++ | 3105 ms | 6642 ms | 0.47× | 20.8 MiB / 23.1 MiB | 0.80 s / 0.71 s |
| frame_temps | clang++ | 224 ms | 1076 ms | 0.21× | 5.6 MiB / 11.1 MiB | 0.37 s / 0.28 s |
| frame_temps | g++ | 260 ms | 1103 ms | 0.24× | 5.3 MiB / 11.1 MiB | 0.58 s / 0.26 s |
| generics | clang++ | 478 ms | 543 ms | 0.88× | 15.7 MiB / 25.2 MiB | 0.91 s / 0.89 s |
| generics | g++ | 502 ms | 539 ms | 0.93× | 15.3 MiB / 25.4 MiB | 1.01 s / 0.92 s |
| json | clang++ | 124 ms | 222 ms | 0.56× | 151.0 MiB / 179.0 MiB | 0.78 s / 0.72 s |
| json | g++ | 135 ms | 206 ms | 0.65× | 150.9 MiB / 180.6 MiB | 1.03 s / 0.70 s |
| load_once | clang++ | 70 ms | 90 ms | 0.78× | 125.8 MiB / 133.3 MiB | 0.34 s / 0.18 s |
| load_once | g++ | 67 ms | 89 ms | 0.75× | 125.5 MiB / 133.3 MiB | 0.48 s / 0.16 s |
| nbody | clang++ | 257 ms | 267 ms | 0.96× | 2.3 MiB / 3.6 MiB | 0.36 s / 0.35 s |
| nbody | g++ | 301 ms | 309 ms | 0.97× | 2.0 MiB / 3.7 MiB | 0.58 s / 0.29 s |
| parse_then_build | clang++ | 208 ms | 214 ms | 0.97× | 172.4 MiB / 188.3 MiB | 0.34 s / 0.23 s |
| parse_then_build | g++ | 232 ms | 211 ms | 1.10× | 172.1 MiB / 188.4 MiB | 0.51 s / 0.21 s |
| raytrace | clang++ | 466 ms | 455 ms | 1.03× | 3.3 MiB / 5.0 MiB | 0.38 s / 0.34 s |
| raytrace | g++ | 618 ms | 630 ms | 0.98× | 3.3 MiB / 5.0 MiB | 0.62 s / 0.30 s |
| short_threads | clang++ | 368 ms | 358 ms | 1.03× | 2.0 MiB / 3.8 MiB | 0.34 s / 0.23 s |
| short_threads | g++ | 374 ms | 355 ms | 1.05× | 1.8 MiB / 3.8 MiB | 0.48 s / 0.20 s |
| words | clang++ | 110 ms | 155 ms | 0.71× | 29.1 MiB / 32.1 MiB | 0.41 s / 0.42 s |
| words | g++ | 122 ms | 163 ms | 0.75× | 28.9 MiB / 32.4 MiB | 0.81 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.19 s / 0.31 s / 0.17 s | 0.17 s / 0.31 s / 0.08 s | 0.40 s / 0.45 s / 1.49 s | 0.14 s / 0.45 s / 1.46 s |
| astar | g++ | 0.18 s / 0.31 s / 0.17 s | 0.17 s / 0.32 s / 0.08 s | 0.73 s / 0.38 s / 1.49 s | 0.65 s / 0.38 s / 1.46 s |
| ecs | clang++ | 0.31 s / 0.50 s / 0.24 s | 0.27 s / 0.50 s / 0.08 s | 0.89 s / 0.73 s / 1.66 s | 0.21 s / 0.73 s / 1.56 s |
| ecs | g++ | 0.34 s / 0.59 s / 0.24 s | 0.28 s / 0.59 s / 0.08 s | 1.14 s / 0.77 s / 1.66 s | 0.93 s / 0.77 s / 1.56 s |
| ecs_frames | clang++ | 0.39 s / 0.70 s / 0.27 s | 0.23 s / 0.71 s / 0.09 s | 1.04 s / 1.06 s / 1.89 s | 0.21 s / 1.06 s / 1.81 s |
| ecs_frames | g++ | 0.45 s / 0.85 s / 0.27 s | 0.22 s / 0.86 s / 0.09 s | 1.01 s / 1.05 s / 1.89 s | 0.82 s / 1.06 s / 1.81 s |
| expr | clang++ | 0.20 s / 0.46 s / 0.17 s | 0.18 s / 0.46 s / 0.08 s | 0.44 s / 0.62 s / 1.50 s | 0.14 s / 0.62 s / 1.47 s |
| expr | g++ | 0.19 s / 0.52 s / 0.17 s | 0.18 s / 0.52 s / 0.08 s | 0.79 s / 0.53 s / 1.50 s | 0.70 s / 0.53 s / 1.47 s |
| frame | clang++ | 0.18 s / 0.22 s / 0.13 s | 0.16 s / 0.22 s / 0.08 s | 0.40 s / 0.35 s / 1.38 s | 0.14 s / 0.34 s / 1.36 s |
| frame | g++ | 0.17 s / 0.21 s / 0.13 s | 0.15 s / 0.21 s / 0.08 s | 0.69 s / 0.33 s / 1.38 s | 0.62 s / 0.33 s / 1.36 s |
| frame_systems | clang++ | 0.23 s / 0.48 s / 0.20 s | 0.19 s / 0.48 s / 0.09 s | 0.48 s / 0.79 s / 1.68 s | 0.15 s / 0.79 s / 1.65 s |
| frame_systems | g++ | 0.24 s / 0.53 s / 0.20 s | 0.19 s / 0.54 s / 0.09 s | 0.80 s / 0.71 s / 1.68 s | 0.69 s / 0.71 s / 1.65 s |
| frame_temps | clang++ | 0.17 s / 0.20 s / 0.12 s | 0.15 s / 0.20 s / 0.07 s | 0.37 s / 0.28 s / 1.37 s | 0.13 s / 0.28 s / 1.34 s |
| frame_temps | g++ | 0.15 s / 0.19 s / 0.12 s | 0.14 s / 0.19 s / 0.07 s | 0.58 s / 0.26 s / 1.37 s | 0.52 s / 0.26 s / 1.34 s |
| generics | clang++ | 0.31 s / 0.38 s / 0.17 s | 0.19 s / 0.38 s / 0.08 s | 0.91 s / 0.89 s / 1.68 s | 0.16 s / 0.89 s / 1.65 s |
| generics | g++ | 0.34 s / 0.47 s / 0.17 s | 0.17 s / 0.47 s / 0.08 s | 1.01 s / 0.92 s / 1.68 s | 0.81 s / 0.91 s / 1.65 s |
| json | clang++ | 0.22 s / 0.40 s / 0.15 s | 0.23 s / 0.40 s / 0.08 s | 0.78 s / 0.72 s / 1.65 s | 0.17 s / 0.71 s / 1.62 s |
| json | g++ | 0.23 s / 0.47 s / 0.15 s | 0.23 s / 0.47 s / 0.08 s | 1.03 s / 0.70 s / 1.65 s | 0.89 s / 0.70 s / 1.62 s |
| load_once | clang++ | 0.16 s / 0.14 s / 0.12 s | 0.15 s / 0.14 s / 0.07 s | 0.34 s / 0.18 s / 1.35 s | 0.13 s / 0.18 s / 1.34 s |
| load_once | g++ | 0.14 s / 0.12 s / 0.12 s | 0.13 s / 0.12 s / 0.07 s | 0.48 s / 0.16 s / 1.35 s | 0.44 s / 0.16 s / 1.34 s |
| nbody | clang++ | 0.17 s / 0.28 s / 0.15 s | 0.16 s / 0.28 s / 0.08 s | 0.36 s / 0.35 s / 1.59 s | 0.14 s / 0.35 s / 1.55 s |
| nbody | g++ | 0.16 s / 0.25 s / 0.15 s | 0.14 s / 0.25 s / 0.08 s | 0.58 s / 0.29 s / 1.59 s | 0.52 s / 0.30 s / 1.55 s |
| parse_then_build | clang++ | 0.16 s / 0.19 s / 0.11 s | 0.15 s / 0.19 s / 0.07 s | 0.34 s / 0.23 s / 1.35 s | 0.13 s / 0.23 s / 1.32 s |
| parse_then_build | g++ | 0.14 s / 0.16 s / 0.11 s | 0.13 s / 0.16 s / 0.07 s | 0.51 s / 0.21 s / 1.35 s | 0.46 s / 0.21 s / 1.32 s |
| raytrace | clang++ | 0.18 s / 0.28 s / 0.13 s | 0.17 s / 0.28 s / 0.08 s | 0.38 s / 0.34 s / 1.37 s | 0.14 s / 0.34 s / 1.34 s |
| raytrace | g++ | 0.17 s / 0.25 s / 0.13 s | 0.15 s / 0.25 s / 0.08 s | 0.62 s / 0.30 s / 1.37 s | 0.56 s / 0.30 s / 1.34 s |
| short_threads | clang++ | 0.16 s / 0.20 s / 0.14 s | 0.14 s / 0.20 s / 0.08 s | 0.34 s / 0.23 s / 1.45 s | 0.13 s / 0.23 s / 1.42 s |
| short_threads | g++ | 0.14 s / 0.18 s / 0.14 s | 0.13 s / 0.18 s / 0.08 s | 0.48 s / 0.20 s / 1.45 s | 0.44 s / 0.20 s / 1.42 s |
| words | clang++ | 0.20 s / 0.28 s / 0.17 s | 0.17 s / 0.28 s / 0.08 s | 0.41 s / 0.42 s / 1.51 s | 0.14 s / 0.42 s / 1.49 s |
| words | g++ | 0.19 s / 0.27 s / 0.17 s | 0.16 s / 0.27 s / 0.08 s | 0.81 s / 0.42 s / 1.51 s | 0.73 s / 0.42 s / 1.49 s |

Dazzle in debug with the TCC a release ships, which builds when no compiler is named:

| Program | From clean | One-line change | Memory, from clean |
|---|---:|---:|---:|
| astar | 0.12 s | 0.10 s | 70.3 MiB |
| ecs | 0.17 s | 0.17 s | 84.4 MiB |
| ecs_frames | 0.17 s | 0.17 s | 89.3 MiB |
| expr | 0.11 s | 0.10 s | 71.0 MiB |
| frame | 0.11 s | 0.10 s | 72.3 MiB |
| frame_systems | 0.12 s | 0.11 s | 75.4 MiB |
| frame_temps | 0.11 s | 0.09 s | 66.9 MiB |
| generics | 0.14 s | 0.13 s | 82.5 MiB |
| json | 0.13 s | 0.13 s | 78.1 MiB |
| load_once | 0.10 s | 0.09 s | 65.0 MiB |
| nbody | 0.11 s | 0.10 s | 67.2 MiB |
| parse_then_build | 0.10 s | 0.09 s | 67.3 MiB |
| raytrace | 0.11 s | 0.10 s | 66.9 MiB |
| short_threads | 0.10 s | 0.09 s | 67.3 MiB |
| words | 0.11 s | 0.10 s | 71.4 MiB |

Build memory from clean, Dazzle / C++ / Rust: the most the build's processes held at once.

| Program | Compiler | debug, from clean | release, from clean |
|---|---|---:|---:|
| astar | clang++ | 160.3 MiB / 130.9 MiB / 206.2 MiB | 160.8 MiB / 127.2 MiB / 224.6 MiB |
| astar | g++ | 112.2 MiB / 97.2 MiB / 206.2 MiB | 134.4 MiB / 82.6 MiB / 224.6 MiB |
| ecs | clang++ | 204.7 MiB / 141.4 MiB / 202.1 MiB | 194.6 MiB / 132.6 MiB / 226.1 MiB |
| ecs | g++ | 147.3 MiB / 140.7 MiB / 202.1 MiB | 186.1 MiB / 114.6 MiB / 226.1 MiB |
| ecs_frames | clang++ | 204.7 MiB / 162.6 MiB / 206.7 MiB | 205.0 MiB / 148.2 MiB / 234.8 MiB |
| ecs_frames | g++ | 154.8 MiB / 185.5 MiB / 206.7 MiB | 194.6 MiB / 149.1 MiB / 234.8 MiB |
| expr | clang++ | 181.1 MiB / 137.4 MiB / 208.8 MiB | 168.7 MiB / 132.1 MiB / 227.9 MiB |
| expr | g++ | 108.7 MiB / 139.6 MiB / 208.8 MiB | 146.3 MiB / 111.8 MiB / 227.9 MiB |
| frame | clang++ | 180.1 MiB / 119.2 MiB / 192.0 MiB | 158.9 MiB / 118.6 MiB / 226.4 MiB |
| frame | g++ | 114.1 MiB / 75.6 MiB / 192.0 MiB | 131.4 MiB / 67.3 MiB / 226.4 MiB |
| frame_systems | clang++ | 162.3 MiB / 140.4 MiB / 218.6 MiB | 169.9 MiB / 134.6 MiB / 225.6 MiB |
| frame_systems | g++ | 129.9 MiB / 139.7 MiB / 218.6 MiB | 139.2 MiB / 117.0 MiB / 225.6 MiB |
| frame_temps | clang++ | 153.6 MiB / 116.7 MiB / 185.6 MiB | 155.9 MiB / 117.6 MiB / 225.6 MiB |
| frame_temps | g++ | 102.1 MiB / 73.2 MiB / 185.6 MiB | 125.2 MiB / 62.4 MiB / 225.6 MiB |
| generics | clang++ | 170.7 MiB / 134.6 MiB / 214.3 MiB | 175.5 MiB / 129.0 MiB / 223.8 MiB |
| generics | g++ | 126.9 MiB / 116.0 MiB / 214.3 MiB | 189.5 MiB / 94.2 MiB / 223.8 MiB |
| json | clang++ | 165.8 MiB / 133.2 MiB / 194.4 MiB | 192.2 MiB / 129.5 MiB / 241.1 MiB |
| json | g++ | 130.1 MiB / 121.0 MiB / 194.4 MiB | 191.6 MiB / 96.8 MiB / 241.1 MiB |
| load_once | clang++ | 163.3 MiB / 109.4 MiB / 192.1 MiB | 153.7 MiB / 111.3 MiB / 236.4 MiB |
| load_once | g++ | 91.4 MiB / 51.2 MiB / 192.1 MiB | 118.5 MiB / 44.2 MiB / 236.4 MiB |
| nbody | clang++ | 151.9 MiB / 131.5 MiB / 198.0 MiB | 170.5 MiB / 129.2 MiB / 228.8 MiB |
| nbody | g++ | 114.6 MiB / 88.4 MiB / 198.0 MiB | 129.7 MiB / 78.5 MiB / 228.8 MiB |
| parse_then_build | clang++ | 158.6 MiB / 115.9 MiB / 170.3 MiB | 202.5 MiB / 116.3 MiB / 217.5 MiB |
| parse_then_build | g++ | 115.3 MiB / 68.7 MiB / 170.3 MiB | 119.0 MiB / 59.9 MiB / 217.5 MiB |
| raytrace | clang++ | 151.7 MiB / 129.7 MiB / 194.9 MiB | 159.3 MiB / 127.7 MiB / 228.6 MiB |
| raytrace | g++ | 105.8 MiB / 88.5 MiB / 194.9 MiB | 130.8 MiB / 79.9 MiB / 228.6 MiB |
| short_threads | clang++ | 161.2 MiB / 119.3 MiB / 186.8 MiB | 181.1 MiB / 118.5 MiB / 230.8 MiB |
| short_threads | g++ | 102.8 MiB / 73.3 MiB / 186.8 MiB | 119.2 MiB / 62.7 MiB / 230.8 MiB |
| words | clang++ | 151.4 MiB / 128.2 MiB / 205.0 MiB | 161.2 MiB / 126.0 MiB / 227.6 MiB |
| words | g++ | 110.9 MiB / 93.3 MiB / 205.0 MiB | 138.8 MiB / 81.8 MiB / 227.6 MiB |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 94 ms | 2 ms | 89 ms | 7 ms |
| astar | clang++ | debug, one-line change | 80 ms | 2 ms | 83 ms | 10 ms |
| astar | clang++ | release, from clean | 94 ms | 2 ms | 300 ms | 9 ms |
| astar | clang++ | release, one-line change | 81 ms | 2 ms | 52 ms | 8 ms |
| astar | g++ | debug, from clean | 92 ms | 2 ms | 79 ms | 8 ms |
| astar | g++ | debug, one-line change | 79 ms | 2 ms | 76 ms | 9 ms |
| astar | g++ | release, from clean | 94 ms | 2 ms | 628 ms | 7 ms |
| astar | g++ | release, one-line change | 80 ms | 2 ms | 565 ms | 8 ms |
| ecs | clang++ | debug, from clean | 143 ms | 2 ms | 160 ms | 8 ms |
| ecs | clang++ | debug, one-line change | 140 ms | 2 ms | 115 ms | 13 ms |
| ecs | clang++ | release, from clean | 140 ms | 2 ms | 737 ms | 10 ms |
| ecs | clang++ | release, one-line change | 140 ms | 2 ms | 55 ms | 12 ms |
| ecs | g++ | debug, from clean | 142 ms | 2 ms | 183 ms | 10 ms |
| ecs | g++ | debug, one-line change | 142 ms | 2 ms | 124 ms | 11 ms |
| ecs | g++ | release, from clean | 142 ms | 2 ms | 981 ms | 11 ms |
| ecs | g++ | release, one-line change | 140 ms | 2 ms | 772 ms | 12 ms |
| ecs_frames | clang++ | debug, from clean | 142 ms | 2 ms | 240 ms | 10 ms |
| ecs_frames | clang++ | debug, one-line change | 143 ms | 2 ms | 78 ms | 12 ms |
| ecs_frames | clang++ | release, from clean | 142 ms | 2 ms | 894 ms | 8 ms |
| ecs_frames | clang++ | release, one-line change | 140 ms | 2 ms | 54 ms | 11 ms |
| ecs_frames | g++ | debug, from clean | 142 ms | 2 ms | 300 ms | 9 ms |
| ecs_frames | g++ | debug, one-line change | 142 ms | 2 ms | 68 ms | 12 ms |
| ecs_frames | g++ | release, from clean | 143 ms | 2 ms | 854 ms | 10 ms |
| ecs_frames | g++ | release, one-line change | 140 ms | 2 ms | 668 ms | 11 ms |
| expr | clang++ | debug, from clean | 94 ms | 2 ms | 91 ms | 7 ms |
| expr | clang++ | debug, one-line change | 78 ms | 2 ms | 91 ms | 9 ms |
| expr | clang++ | release, from clean | 93 ms | 2 ms | 334 ms | 8 ms |
| expr | clang++ | release, one-line change | 78 ms | 2 ms | 52 ms | 10 ms |
| expr | g++ | debug, from clean | 93 ms | 2 ms | 88 ms | 8 ms |
| expr | g++ | debug, one-line change | 80 ms | 2 ms | 88 ms | 10 ms |
| expr | g++ | release, from clean | 92 ms | 2 ms | 686 ms | 8 ms |
| expr | g++ | release, one-line change | 78 ms | 2 ms | 610 ms | 9 ms |
| frame | clang++ | debug, from clean | 94 ms | 2 ms | 75 ms | 10 ms |
| frame | clang++ | debug, one-line change | 77 ms | 2 ms | 75 ms | 9 ms |
| frame | clang++ | release, from clean | 91 ms | 2 ms | 304 ms | 7 ms |
| frame | clang++ | release, one-line change | 76 ms | 2 ms | 52 ms | 11 ms |
| frame | g++ | debug, from clean | 91 ms | 2 ms | 63 ms | 9 ms |
| frame | g++ | debug, one-line change | 77 ms | 2 ms | 64 ms | 8 ms |
| frame | g++ | release, from clean | 92 ms | 2 ms | 586 ms | 8 ms |
| frame | g++ | release, one-line change | 78 ms | 2 ms | 531 ms | 9 ms |
| frame_systems | clang++ | debug, from clean | 102 ms | 2 ms | 120 ms | 8 ms |
| frame_systems | clang++ | debug, one-line change | 88 ms | 2 ms | 91 ms | 10 ms |
| frame_systems | clang++ | release, from clean | 101 ms | 2 ms | 367 ms | 8 ms |
| frame_systems | clang++ | release, one-line change | 87 ms | 2 ms | 52 ms | 11 ms |
| frame_systems | g++ | debug, from clean | 101 ms | 2 ms | 127 ms | 9 ms |
| frame_systems | g++ | debug, one-line change | 88 ms | 2 ms | 88 ms | 13 ms |
| frame_systems | g++ | release, from clean | 103 ms | 2 ms | 683 ms | 10 ms |
| frame_systems | g++ | release, one-line change | 88 ms | 2 ms | 594 ms | 10 ms |
| frame_temps | clang++ | debug, from clean | 84 ms | 2 ms | 72 ms | 7 ms |
| frame_temps | clang++ | debug, one-line change | 72 ms | 2 ms | 72 ms | 9 ms |
| frame_temps | clang++ | release, from clean | 86 ms | 2 ms | 272 ms | 7 ms |
| frame_temps | clang++ | release, one-line change | 71 ms | 2 ms | 52 ms | 9 ms |
| frame_temps | g++ | debug, from clean | 87 ms | 2 ms | 56 ms | 8 ms |
| frame_temps | g++ | debug, one-line change | 72 ms | 2 ms | 57 ms | 9 ms |
| frame_temps | g++ | release, from clean | 85 ms | 2 ms | 483 ms | 9 ms |
| frame_temps | g++ | release, one-line change | 71 ms | 2 ms | 437 ms | 8 ms |
| generics | clang++ | debug, from clean | 117 ms | 2 ms | 180 ms | 9 ms |
| generics | clang++ | debug, one-line change | 101 ms | 2 ms | 73 ms | 11 ms |
| generics | clang++ | release, from clean | 118 ms | 2 ms | 782 ms | 8 ms |
| generics | clang++ | release, one-line change | 101 ms | 2 ms | 52 ms | 9 ms |
| generics | g++ | debug, from clean | 116 ms | 2 ms | 212 ms | 9 ms |
| generics | g++ | debug, one-line change | 102 ms | 2 ms | 60 ms | 9 ms |
| generics | g++ | release, from clean | 116 ms | 2 ms | 885 ms | 8 ms |
| generics | g++ | release, one-line change | 103 ms | 2 ms | 697 ms | 12 ms |
| json | clang++ | debug, from clean | 102 ms | 2 ms | 113 ms | 7 ms |
| json | clang++ | debug, one-line change | 103 ms | 2 ms | 112 ms | 10 ms |
| json | clang++ | release, from clean | 102 ms | 2 ms | 670 ms | 8 ms |
| json | clang++ | release, one-line change | 101 ms | 2 ms | 54 ms | 9 ms |
| json | g++ | debug, from clean | 103 ms | 2 ms | 121 ms | 8 ms |
| json | g++ | debug, one-line change | 102 ms | 2 ms | 118 ms | 9 ms |
| json | g++ | release, from clean | 102 ms | 2 ms | 918 ms | 6 ms |
| json | g++ | release, one-line change | 103 ms | 2 ms | 774 ms | 9 ms |
| load_once | clang++ | debug, from clean | 82 ms | 2 ms | 67 ms | 8 ms |
| load_once | clang++ | debug, one-line change | 70 ms | 2 ms | 68 ms | 9 ms |
| load_once | clang++ | release, from clean | 84 ms | 2 ms | 245 ms | 8 ms |
| load_once | clang++ | release, one-line change | 70 ms | 2 ms | 50 ms | 9 ms |
| load_once | g++ | debug, from clean | 82 ms | 2 ms | 50 ms | 7 ms |
| load_once | g++ | debug, one-line change | 69 ms | 2 ms | 52 ms | 9 ms |
| load_once | g++ | release, from clean | 84 ms | 2 ms | 390 ms | 8 ms |
| load_once | g++ | release, one-line change | 70 ms | 2 ms | 358 ms | 6 ms |
| nbody | clang++ | debug, from clean | 88 ms | 2 ms | 71 ms | 6 ms |
| nbody | clang++ | debug, one-line change | 74 ms | 2 ms | 72 ms | 9 ms |
| nbody | clang++ | release, from clean | 89 ms | 2 ms | 261 ms | 6 ms |
| nbody | clang++ | release, one-line change | 75 ms | 2 ms | 52 ms | 8 ms |
| nbody | g++ | debug, from clean | 88 ms | 2 ms | 60 ms | 7 ms |
| nbody | g++ | debug, one-line change | 73 ms | 2 ms | 58 ms | 8 ms |
| nbody | g++ | release, from clean | 89 ms | 2 ms | 479 ms | 8 ms |
| nbody | g++ | release, one-line change | 73 ms | 2 ms | 441 ms | 8 ms |
| parse_then_build | clang++ | debug, from clean | 82 ms | 2 ms | 67 ms | 8 ms |
| parse_then_build | clang++ | debug, one-line change | 69 ms | 2 ms | 68 ms | 8 ms |
| parse_then_build | clang++ | release, from clean | 82 ms | 2 ms | 254 ms | 7 ms |
| parse_then_build | clang++ | release, one-line change | 68 ms | 2 ms | 51 ms | 8 ms |
| parse_then_build | g++ | debug, from clean | 83 ms | 2 ms | 51 ms | 7 ms |
| parse_then_build | g++ | debug, one-line change | 70 ms | 2 ms | 52 ms | 9 ms |
| parse_then_build | g++ | release, from clean | 83 ms | 2 ms | 415 ms | 8 ms |
| parse_then_build | g++ | release, one-line change | 69 ms | 2 ms | 382 ms | 9 ms |
| raytrace | clang++ | debug, from clean | 89 ms | 2 ms | 82 ms | 9 ms |
| raytrace | clang++ | debug, one-line change | 75 ms | 2 ms | 81 ms | 10 ms |
| raytrace | clang++ | release, from clean | 88 ms | 2 ms | 280 ms | 9 ms |
| raytrace | clang++ | release, one-line change | 75 ms | 2 ms | 50 ms | 10 ms |
| raytrace | g++ | debug, from clean | 90 ms | 2 ms | 71 ms | 7 ms |
| raytrace | g++ | debug, one-line change | 75 ms | 2 ms | 69 ms | 9 ms |
| raytrace | g++ | release, from clean | 90 ms | 2 ms | 516 ms | 8 ms |
| raytrace | g++ | release, one-line change | 76 ms | 2 ms | 473 ms | 9 ms |
| short_threads | clang++ | debug, from clean | 83 ms | 2 ms | 65 ms | 8 ms |
| short_threads | clang++ | debug, one-line change | 68 ms | 2 ms | 67 ms | 7 ms |
| short_threads | clang++ | release, from clean | 84 ms | 2 ms | 242 ms | 9 ms |
| short_threads | clang++ | release, one-line change | 68 ms | 2 ms | 51 ms | 10 ms |
| short_threads | g++ | debug, from clean | 82 ms | 2 ms | 51 ms | 7 ms |
| short_threads | g++ | debug, one-line change | 68 ms | 2 ms | 51 ms | 8 ms |
| short_threads | g++ | release, from clean | 83 ms | 2 ms | 388 ms | 8 ms |
| short_threads | g++ | release, one-line change | 69 ms | 2 ms | 358 ms | 7 ms |
| words | clang++ | debug, from clean | 93 ms | 2 ms | 94 ms | 7 ms |
| words | clang++ | debug, one-line change | 77 ms | 2 ms | 78 ms | 8 ms |
| words | clang++ | release, from clean | 90 ms | 2 ms | 308 ms | 10 ms |
| words | clang++ | release, one-line change | 76 ms | 2 ms | 52 ms | 8 ms |
| words | g++ | debug, from clean | 90 ms | 2 ms | 90 ms | 8 ms |
| words | g++ | debug, one-line change | 77 ms | 2 ms | 69 ms | 8 ms |
| words | g++ | release, from clean | 90 ms | 2 ms | 713 ms | 8 ms |
| words | g++ | release, one-line change | 76 ms | 2 ms | 645 ms | 9 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.0 MiB | 1.49 s | 0.94× | 1.02× |
| ecs | collect | 240 ms | 2.0 MiB | 1.66 s | 0.52× | 0.38× |
| ecs | disjoint | 112 ms | 2.0 MiB | 1.66 s | 1.12× | 0.82× |
| ecs | cell | 240 ms | 2.0 MiB | 1.66 s | 0.52× | 0.38× |
| ecs_frames | idiomatic | 253 ms | 10.0 MiB | 1.89 s | 0.89× | 0.81× |
| expr | idiomatic | 120 ms | 83.5 MiB | 1.50 s | 0.75× | 0.77× |
| frame | idiomatic | 280 ms | 3.3 MiB | 1.38 s | 0.67× | 0.76× |
| frame_systems | idiomatic | 3190 ms | 19.1 MiB | 1.68 s | 0.98× | 0.97× |
| frame_temps | idiomatic | 248 ms | 8.5 MiB | 1.37 s | 0.90× | 1.05× |
| generics | idiomatic | 529 ms | 22.6 MiB | 1.68 s | 0.90× | 0.95× |
| json | idiomatic | 200 ms | 195.2 MiB | 1.65 s | 0.62× | 0.68× |
| load_once | idiomatic | 73 ms | 125.9 MiB | 1.35 s | 0.95× | 0.91× |
| nbody | idiomatic | 301 ms | 2.5 MiB | 1.59 s | 0.85× | 1.00× |
| parse_then_build | idiomatic | 177 ms | 171.6 MiB | 1.35 s | 1.17× | 1.31× |
| raytrace | idiomatic | 504 ms | 3.8 MiB | 1.37 s | 0.93× | 1.23× |
| short_threads | idiomatic | 535 ms | 2.1 MiB | 1.45 s | 0.69× | 0.70× |
| words | idiomatic | 148 ms | 36.7 MiB | 1.51 s | 0.75× | 0.82× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.121+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190), `--param inline-unit-growth=100` (T-0234) and `-funswitch-loops` (T-0436). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Layout: every function and loop aligned to 64 bytes, in all three languages (T-0346).
- Dazzle: commit 37c9282f
- Load average before / after: 0.89 / 1.12
