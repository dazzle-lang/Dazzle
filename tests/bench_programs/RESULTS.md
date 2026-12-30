| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 302 ms | 410 ms | 0.73× | 9.7 MiB / 12.7 MiB | 0.46 s / 0.44 s |
| astar | g++ | 321 ms | 397 ms | 0.81× | 9.4 MiB / 12.7 MiB | 0.79 s / 0.38 s |
| double_buffer | clang++ | 714 ms | 1083 ms | 0.66× | 10.8 MiB / 14.5 MiB | 0.42 s / 0.30 s |
| double_buffer | g++ | 773 ms | 937 ms | 0.82× | 10.4 MiB / 14.2 MiB | 0.69 s / 0.28 s |
| ecs | clang++ | 122 ms | 182 ms | 0.67× | 2.2 MiB / 3.9 MiB | 0.99 s / 0.73 s |
| ecs | g++ | 91 ms | 126 ms | 0.72× | 1.7 MiB / 3.8 MiB | 1.15 s / 0.78 s |
| ecs_frames | clang++ | 226 ms | 326 ms | 0.69× | 11.1 MiB / 12.3 MiB | 1.28 s / 1.05 s |
| ecs_frames | g++ | 209 ms | 271 ms | 0.77× | 10.8 MiB / 12.4 MiB | 1.18 s / 1.05 s |
| expr | clang++ | 92 ms | 126 ms | 0.73× | 88.1 MiB / 122.2 MiB | 0.48 s / 0.62 s |
| expr | g++ | 96 ms | 132 ms | 0.73× | 87.9 MiB / 122.2 MiB | 0.86 s / 0.53 s |
| frame | clang++ | 183 ms | 275 ms | 0.66× | 2.9 MiB / 4.7 MiB | 0.44 s / 0.34 s |
| frame | g++ | 204 ms | 275 ms | 0.74× | 2.5 MiB / 4.6 MiB | 0.73 s / 0.33 s |
| frame_systems | clang++ | 3135 ms | 6680 ms | 0.47× | 21.3 MiB / 22.9 MiB | 0.49 s / 0.78 s |
| frame_systems | g++ | 3087 ms | 6681 ms | 0.46× | 20.9 MiB / 23.5 MiB | 0.95 s / 0.71 s |
| frame_temps | clang++ | 218 ms | 1089 ms | 0.20× | 5.7 MiB / 11.1 MiB | 0.41 s / 0.28 s |
| frame_temps | g++ | 256 ms | 1110 ms | 0.23× | 5.3 MiB / 11.1 MiB | 0.64 s / 0.26 s |
| generics | clang++ | 477 ms | 542 ms | 0.88× | 15.8 MiB / 25.0 MiB | 0.90 s / 0.88 s |
| generics | g++ | 498 ms | 537 ms | 0.93× | 15.5 MiB / 25.1 MiB | 1.01 s / 0.91 s |
| json | clang++ | 126 ms | 219 ms | 0.57× | 151.2 MiB / 181.4 MiB | 0.87 s / 0.71 s |
| json | g++ | 137 ms | 204 ms | 0.67× | 151.1 MiB / 180.2 MiB | 1.07 s / 0.70 s |
| load_once | clang++ | 71 ms | 90 ms | 0.79× | 125.8 MiB / 133.2 MiB | 0.39 s / 0.18 s |
| load_once | g++ | 67 ms | 90 ms | 0.75× | 125.4 MiB / 133.2 MiB | 0.54 s / 0.16 s |
| nbody | clang++ | 260 ms | 267 ms | 0.97× | 2.3 MiB / 3.6 MiB | 0.40 s / 0.35 s |
| nbody | g++ | 304 ms | 311 ms | 0.98× | 1.9 MiB / 3.7 MiB | 0.65 s / 0.29 s |
| parse_then_build | clang++ | 168 ms | 211 ms | 0.80× | 172.5 MiB / 188.2 MiB | 0.39 s / 0.23 s |
| parse_then_build | g++ | 161 ms | 211 ms | 0.76× | 172.1 MiB / 188.3 MiB | 0.56 s / 0.21 s |
| raytrace | clang++ | 466 ms | 454 ms | 1.03× | 3.2 MiB / 5.0 MiB | 0.43 s / 0.33 s |
| raytrace | g++ | 616 ms | 630 ms | 0.98× | 3.2 MiB / 5.0 MiB | 0.68 s / 0.30 s |
| short_threads | clang++ | 368 ms | 347 ms | 1.06× | 2.1 MiB / 3.8 MiB | 0.39 s / 0.23 s |
| short_threads | g++ | 368 ms | 348 ms | 1.06× | 1.8 MiB / 3.8 MiB | 0.56 s / 0.20 s |
| words | clang++ | 115 ms | 155 ms | 0.74× | 27.8 MiB / 32.1 MiB | 0.46 s / 0.42 s |
| words | g++ | 121 ms | 165 ms | 0.73× | 27.5 MiB / 32.3 MiB | 0.87 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.24 s / 0.31 s / 0.16 s | 0.18 s / 0.31 s / 0.08 s | 0.46 s / 0.44 s / 1.48 s | 0.14 s / 0.44 s / 1.46 s |
| astar | g++ | 0.23 s / 0.32 s / 0.16 s | 0.17 s / 0.31 s / 0.08 s | 0.79 s / 0.38 s / 1.48 s | 0.69 s / 0.39 s / 1.46 s |
| double_buffer | clang++ | 0.21 s / 0.20 s / 0.12 s | 0.16 s / 0.21 s / 0.07 s | 0.42 s / 0.30 s / 1.37 s | 0.13 s / 0.30 s / 1.35 s |
| double_buffer | g++ | 0.20 s / 0.20 s / 0.12 s | 0.15 s / 0.20 s / 0.07 s | 0.69 s / 0.28 s / 1.37 s | 0.61 s / 0.28 s / 1.35 s |
| ecs | clang++ | 0.43 s / 0.50 s / 0.24 s | 0.37 s / 0.50 s / 0.08 s | 0.99 s / 0.73 s / 1.65 s | 0.26 s / 0.73 s / 1.55 s |
| ecs | g++ | 0.44 s / 0.59 s / 0.24 s | 0.38 s / 0.59 s / 0.08 s | 1.15 s / 0.78 s / 1.65 s | 0.91 s / 0.77 s / 1.55 s |
| ecs_frames | clang++ | 0.59 s / 0.70 s / 0.27 s | 0.34 s / 0.70 s / 0.09 s | 1.28 s / 1.05 s / 1.88 s | 0.29 s / 1.05 s / 1.80 s |
| ecs_frames | g++ | 0.63 s / 0.86 s / 0.27 s | 0.34 s / 0.86 s / 0.09 s | 1.18 s / 1.05 s / 1.88 s | 0.95 s / 1.05 s / 1.80 s |
| expr | clang++ | 0.24 s / 0.46 s / 0.17 s | 0.20 s / 0.46 s / 0.08 s | 0.48 s / 0.62 s / 1.50 s | 0.14 s / 0.62 s / 1.47 s |
| expr | g++ | 0.23 s / 0.52 s / 0.17 s | 0.19 s / 0.52 s / 0.08 s | 0.86 s / 0.53 s / 1.50 s | 0.75 s / 0.53 s / 1.47 s |
| frame | clang++ | 0.21 s / 0.22 s / 0.13 s | 0.17 s / 0.22 s / 0.07 s | 0.44 s / 0.34 s / 1.38 s | 0.14 s / 0.34 s / 1.36 s |
| frame | g++ | 0.20 s / 0.21 s / 0.13 s | 0.16 s / 0.21 s / 0.07 s | 0.73 s / 0.33 s / 1.38 s | 0.64 s / 0.33 s / 1.36 s |
| frame_systems | clang++ | 0.29 s / 0.48 s / 0.20 s | 0.20 s / 0.48 s / 0.09 s | 0.49 s / 0.78 s / 1.67 s | 0.15 s / 0.78 s / 1.64 s |
| frame_systems | g++ | 0.29 s / 0.53 s / 0.20 s | 0.20 s / 0.54 s / 0.09 s | 0.95 s / 0.71 s / 1.67 s | 0.82 s / 0.71 s / 1.64 s |
| frame_temps | clang++ | 0.20 s / 0.20 s / 0.12 s | 0.16 s / 0.20 s / 0.07 s | 0.41 s / 0.28 s / 1.37 s | 0.13 s / 0.28 s / 1.35 s |
| frame_temps | g++ | 0.18 s / 0.19 s / 0.12 s | 0.14 s / 0.19 s / 0.07 s | 0.64 s / 0.26 s / 1.37 s | 0.56 s / 0.26 s / 1.35 s |
| generics | clang++ | 0.40 s / 0.38 s / 0.16 s | 0.20 s / 0.38 s / 0.08 s | 0.90 s / 0.88 s / 1.68 s | 0.16 s / 0.88 s / 1.65 s |
| generics | g++ | 0.43 s / 0.47 s / 0.16 s | 0.18 s / 0.47 s / 0.08 s | 1.01 s / 0.91 s / 1.68 s | 0.79 s / 0.91 s / 1.65 s |
| json | clang++ | 0.28 s / 0.40 s / 0.15 s | 0.28 s / 0.40 s / 0.08 s | 0.87 s / 0.71 s / 1.64 s | 0.19 s / 0.71 s / 1.61 s |
| json | g++ | 0.29 s / 0.47 s / 0.15 s | 0.29 s / 0.47 s / 0.08 s | 1.07 s / 0.70 s / 1.64 s | 0.91 s / 0.69 s / 1.61 s |
| load_once | clang++ | 0.19 s / 0.14 s / 0.12 s | 0.15 s / 0.14 s / 0.07 s | 0.39 s / 0.18 s / 1.35 s | 0.13 s / 0.18 s / 1.34 s |
| load_once | g++ | 0.18 s / 0.12 s / 0.12 s | 0.13 s / 0.12 s / 0.07 s | 0.54 s / 0.16 s / 1.35 s | 0.48 s / 0.16 s / 1.34 s |
| nbody | clang++ | 0.21 s / 0.28 s / 0.15 s | 0.16 s / 0.28 s / 0.08 s | 0.40 s / 0.35 s / 1.58 s | 0.13 s / 0.35 s / 1.55 s |
| nbody | g++ | 0.19 s / 0.25 s / 0.15 s | 0.15 s / 0.25 s / 0.08 s | 0.65 s / 0.29 s / 1.58 s | 0.57 s / 0.29 s / 1.55 s |
| parse_then_build | clang++ | 0.19 s / 0.19 s / 0.11 s | 0.15 s / 0.19 s / 0.07 s | 0.39 s / 0.23 s / 1.34 s | 0.13 s / 0.23 s / 1.32 s |
| parse_then_build | g++ | 0.18 s / 0.16 s / 0.11 s | 0.13 s / 0.17 s / 0.07 s | 0.56 s / 0.21 s / 1.34 s | 0.50 s / 0.21 s / 1.32 s |
| raytrace | clang++ | 0.22 s / 0.27 s / 0.13 s | 0.17 s / 0.27 s / 0.08 s | 0.43 s / 0.33 s / 1.36 s | 0.14 s / 0.33 s / 1.34 s |
| raytrace | g++ | 0.20 s / 0.25 s / 0.13 s | 0.16 s / 0.25 s / 0.08 s | 0.68 s / 0.30 s / 1.36 s | 0.61 s / 0.30 s / 1.34 s |
| short_threads | clang++ | 0.20 s / 0.21 s / 0.13 s | 0.15 s / 0.20 s / 0.07 s | 0.39 s / 0.23 s / 1.45 s | 0.13 s / 0.23 s / 1.42 s |
| short_threads | g++ | 0.18 s / 0.18 s / 0.13 s | 0.13 s / 0.18 s / 0.07 s | 0.56 s / 0.20 s / 1.45 s | 0.50 s / 0.20 s / 1.42 s |
| words | clang++ | 0.24 s / 0.28 s / 0.17 s | 0.17 s / 0.28 s / 0.08 s | 0.46 s / 0.42 s / 1.51 s | 0.14 s / 0.42 s / 1.48 s |
| words | g++ | 0.23 s / 0.27 s / 0.17 s | 0.16 s / 0.27 s / 0.08 s | 0.87 s / 0.42 s / 1.51 s | 0.77 s / 0.42 s / 1.48 s |

Dazzle in debug with the TCC a release ships, which builds when no compiler is named:

| Program | From clean | One-line change | Memory, from clean |
|---|---:|---:|---:|
| astar | 0.15 s | 0.10 s | 173.4 MiB |
| double_buffer | 0.14 s | 0.10 s | 166.3 MiB |
| ecs | 0.24 s | 0.24 s | 194.9 MiB |
| ecs_frames | 0.27 s | 0.26 s | 204.4 MiB |
| expr | 0.15 s | 0.10 s | 159.3 MiB |
| frame | 0.14 s | 0.10 s | 164.1 MiB |
| frame_systems | 0.16 s | 0.11 s | 173.4 MiB |
| frame_temps | 0.14 s | 0.10 s | 151.5 MiB |
| generics | 0.18 s | 0.13 s | 191.8 MiB |
| json | 0.17 s | 0.16 s | 173.3 MiB |
| load_once | 0.14 s | 0.09 s | 163.6 MiB |
| nbody | 0.14 s | 0.10 s | 164.4 MiB |
| parse_then_build | 0.14 s | 0.09 s | 159.1 MiB |
| raytrace | 0.14 s | 0.10 s | 152.8 MiB |
| short_threads | 0.14 s | 0.09 s | 151.7 MiB |
| words | 0.14 s | 0.10 s | 173.7 MiB |

Build memory from clean, Dazzle / C++ / Rust: the most the build's processes held at once.

| Program | Compiler | debug, from clean | release, from clean |
|---|---|---:|---:|
| astar | clang++ | 267.7 MiB / 131.0 MiB / 203.6 MiB | 250.8 MiB / 126.9 MiB / 227.4 MiB |
| astar | g++ | 218.1 MiB / 97.0 MiB / 203.6 MiB | 232.3 MiB / 82.7 MiB / 227.4 MiB |
| double_buffer | clang++ | 269.1 MiB / 117.1 MiB / 184.0 MiB | 244.6 MiB / 117.1 MiB / 221.0 MiB |
| double_buffer | g++ | 203.9 MiB / 72.8 MiB / 184.0 MiB | 213.8 MiB / 64.8 MiB / 221.0 MiB |
| ecs | clang++ | 330.8 MiB / 141.5 MiB / 198.3 MiB | 295.6 MiB / 132.3 MiB / 225.3 MiB |
| ecs | g++ | 264.1 MiB / 140.3 MiB / 198.3 MiB | 287.3 MiB / 114.7 MiB / 225.3 MiB |
| ecs_frames | clang++ | 347.5 MiB / 162.5 MiB / 208.7 MiB | 307.2 MiB / 148.1 MiB / 239.6 MiB |
| ecs_frames | g++ | 278.5 MiB / 185.6 MiB / 208.7 MiB | 333.6 MiB / 149.4 MiB / 239.6 MiB |
| expr | clang++ | 253.4 MiB / 137.1 MiB / 209.3 MiB | 250.4 MiB / 131.8 MiB / 230.0 MiB |
| expr | g++ | 231.3 MiB / 139.5 MiB / 209.3 MiB | 229.8 MiB / 111.5 MiB / 230.0 MiB |
| frame | clang++ | 265.8 MiB / 119.0 MiB / 191.9 MiB | 245.3 MiB / 118.2 MiB / 221.6 MiB |
| frame | g++ | 218.4 MiB / 75.4 MiB / 191.9 MiB | 222.3 MiB / 67.4 MiB / 221.6 MiB |
| frame_systems | clang++ | 267.2 MiB / 140.5 MiB / 215.6 MiB | 264.5 MiB / 134.4 MiB / 231.7 MiB |
| frame_systems | g++ | 220.2 MiB / 139.5 MiB / 215.6 MiB | 242.7 MiB / 116.5 MiB / 231.7 MiB |
| frame_temps | clang++ | 245.2 MiB / 117.0 MiB / 185.2 MiB | 261.6 MiB / 116.6 MiB / 218.1 MiB |
| frame_temps | g++ | 207.0 MiB / 73.1 MiB / 185.2 MiB | 215.5 MiB / 62.7 MiB / 218.1 MiB |
| generics | clang++ | 274.3 MiB / 134.7 MiB / 218.3 MiB | 267.6 MiB / 129.0 MiB / 227.3 MiB |
| generics | g++ | 242.6 MiB / 116.2 MiB / 218.3 MiB | 290.8 MiB / 94.4 MiB / 227.3 MiB |
| json | clang++ | 264.5 MiB / 132.9 MiB / 193.7 MiB | 279.2 MiB / 129.6 MiB / 226.6 MiB |
| json | g++ | 221.2 MiB / 120.9 MiB / 193.7 MiB | 294.0 MiB / 96.8 MiB / 226.6 MiB |
| load_once | clang++ | 244.2 MiB / 109.1 MiB / 180.4 MiB | 235.4 MiB / 111.2 MiB / 220.0 MiB |
| load_once | g++ | 215.4 MiB / 50.9 MiB / 180.4 MiB | 205.7 MiB / 44.3 MiB / 220.0 MiB |
| nbody | clang++ | 236.4 MiB / 131.5 MiB / 196.9 MiB | 241.3 MiB / 128.9 MiB / 230.6 MiB |
| nbody | g++ | 206.0 MiB / 88.6 MiB / 196.9 MiB | 300.8 MiB / 78.3 MiB / 230.6 MiB |
| parse_then_build | clang++ | 246.1 MiB / 115.7 MiB / 182.2 MiB | 239.1 MiB / 116.1 MiB / 218.8 MiB |
| parse_then_build | g++ | 215.1 MiB / 68.4 MiB / 182.2 MiB | 205.9 MiB / 59.8 MiB / 218.8 MiB |
| raytrace | clang++ | 250.6 MiB / 129.9 MiB / 193.2 MiB | 250.1 MiB / 127.5 MiB / 233.7 MiB |
| raytrace | g++ | 204.9 MiB / 88.2 MiB / 193.2 MiB | 225.9 MiB / 79.7 MiB / 233.7 MiB |
| short_threads | clang++ | 251.8 MiB / 119.3 MiB / 192.3 MiB | 247.3 MiB / 118.1 MiB / 230.4 MiB |
| short_threads | g++ | 215.2 MiB / 73.4 MiB / 192.3 MiB | 202.2 MiB / 62.6 MiB / 230.4 MiB |
| words | clang++ | 263.0 MiB / 128.3 MiB / 204.9 MiB | 258.1 MiB / 125.7 MiB / 224.9 MiB |
| words | g++ | 217.1 MiB / 93.4 MiB / 204.9 MiB | 228.4 MiB / 81.9 MiB / 224.9 MiB |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 120 ms | 2 ms | 112 ms | 5 ms |
| astar | clang++ | debug, one-line change | 75 ms | 2 ms | 98 ms | 7 ms |
| astar | clang++ | release, from clean | 112 ms | 2 ms | 337 ms | 7 ms |
| astar | clang++ | release, one-line change | 75 ms | 2 ms | 55 ms | 6 ms |
| astar | g++ | debug, from clean | 120 ms | 2 ms | 106 ms | 6 ms |
| astar | g++ | debug, one-line change | 75 ms | 2 ms | 91 ms | 6 ms |
| astar | g++ | release, from clean | 112 ms | 2 ms | 667 ms | 6 ms |
| astar | g++ | release, one-line change | 74 ms | 2 ms | 608 ms | 7 ms |
| double_buffer | clang++ | debug, from clean | 116 ms | 2 ms | 85 ms | 5 ms |
| double_buffer | clang++ | debug, one-line change | 73 ms | 2 ms | 85 ms | 6 ms |
| double_buffer | clang++ | release, from clean | 108 ms | 2 ms | 307 ms | 6 ms |
| double_buffer | clang++ | release, one-line change | 72 ms | 2 ms | 53 ms | 7 ms |
| double_buffer | g++ | debug, from clean | 116 ms | 2 ms | 73 ms | 6 ms |
| double_buffer | g++ | debug, one-line change | 72 ms | 2 ms | 72 ms | 6 ms |
| double_buffer | g++ | release, from clean | 108 ms | 2 ms | 569 ms | 6 ms |
| double_buffer | g++ | release, one-line change | 72 ms | 2 ms | 526 ms | 6 ms |
| ecs | clang++ | debug, from clean | 212 ms | 2 ms | 210 ms | 7 ms |
| ecs | clang++ | debug, one-line change | 206 ms | 2 ms | 153 ms | 8 ms |
| ecs | clang++ | release, from clean | 199 ms | 2 ms | 783 ms | 8 ms |
| ecs | clang++ | release, one-line change | 196 ms | 2 ms | 58 ms | 7 ms |
| ecs | g++ | debug, from clean | 211 ms | 2 ms | 226 ms | 6 ms |
| ecs | g++ | debug, one-line change | 208 ms | 2 ms | 162 ms | 7 ms |
| ecs | g++ | release, from clean | 200 ms | 2 ms | 937 ms | 6 ms |
| ecs | g++ | release, one-line change | 197 ms | 2 ms | 706 ms | 8 ms |
| ecs_frames | clang++ | debug, from clean | 233 ms | 2 ms | 345 ms | 7 ms |
| ecs_frames | clang++ | debug, one-line change | 227 ms | 2 ms | 105 ms | 9 ms |
| ecs_frames | clang++ | release, from clean | 224 ms | 2 ms | 1047 ms | 3 ms |
| ecs_frames | clang++ | release, one-line change | 217 ms | 2 ms | 62 ms | 7 ms |
| ecs_frames | g++ | debug, from clean | 233 ms | 2 ms | 390 ms | 8 ms |
| ecs_frames | g++ | debug, one-line change | 228 ms | 2 ms | 101 ms | 9 ms |
| ecs_frames | g++ | release, from clean | 224 ms | 2 ms | 949 ms | 6 ms |
| ecs_frames | g++ | release, one-line change | 217 ms | 2 ms | 718 ms | 10 ms |
| expr | clang++ | debug, from clean | 122 ms | 2 ms | 109 ms | 5 ms |
| expr | clang++ | debug, one-line change | 78 ms | 2 ms | 107 ms | 11 ms |
| expr | clang++ | release, from clean | 114 ms | 2 ms | 360 ms | 6 ms |
| expr | clang++ | release, one-line change | 76 ms | 2 ms | 54 ms | 6 ms |
| expr | g++ | debug, from clean | 120 ms | 2 ms | 105 ms | 6 ms |
| expr | g++ | debug, one-line change | 77 ms | 2 ms | 106 ms | 7 ms |
| expr | g++ | release, from clean | 113 ms | 2 ms | 740 ms | 5 ms |
| expr | g++ | release, one-line change | 77 ms | 2 ms | 666 ms | 8 ms |
| frame | clang++ | debug, from clean | 118 ms | 2 ms | 88 ms | 6 ms |
| frame | clang++ | debug, one-line change | 72 ms | 2 ms | 85 ms | 9 ms |
| frame | clang++ | release, from clean | 110 ms | 2 ms | 328 ms | 5 ms |
| frame | clang++ | release, one-line change | 73 ms | 2 ms | 55 ms | 6 ms |
| frame | g++ | debug, from clean | 116 ms | 2 ms | 75 ms | 6 ms |
| frame | g++ | debug, one-line change | 73 ms | 2 ms | 75 ms | 7 ms |
| frame | g++ | release, from clean | 111 ms | 2 ms | 612 ms | 5 ms |
| frame | g++ | release, one-line change | 74 ms | 2 ms | 560 ms | 5 ms |
| frame_systems | clang++ | debug, from clean | 129 ms | 2 ms | 153 ms | 5 ms |
| frame_systems | clang++ | debug, one-line change | 85 ms | 2 ms | 110 ms | 7 ms |
| frame_systems | clang++ | release, from clean | 119 ms | 2 ms | 368 ms | 6 ms |
| frame_systems | clang++ | release, one-line change | 82 ms | 2 ms | 55 ms | 7 ms |
| frame_systems | g++ | debug, from clean | 128 ms | 2 ms | 157 ms | 5 ms |
| frame_systems | g++ | debug, one-line change | 85 ms | 2 ms | 106 ms | 8 ms |
| frame_systems | g++ | release, from clean | 120 ms | 2 ms | 817 ms | 7 ms |
| frame_systems | g++ | release, one-line change | 82 ms | 2 ms | 729 ms | 7 ms |
| frame_temps | clang++ | debug, from clean | 114 ms | 2 ms | 79 ms | 5 ms |
| frame_temps | clang++ | debug, one-line change | 70 ms | 2 ms | 79 ms | 6 ms |
| frame_temps | clang++ | release, from clean | 106 ms | 2 ms | 300 ms | 6 ms |
| frame_temps | clang++ | release, one-line change | 69 ms | 2 ms | 53 ms | 6 ms |
| frame_temps | g++ | debug, from clean | 112 ms | 2 ms | 66 ms | 5 ms |
| frame_temps | g++ | debug, one-line change | 69 ms | 2 ms | 66 ms | 8 ms |
| frame_temps | g++ | release, from clean | 106 ms | 2 ms | 523 ms | 5 ms |
| frame_temps | g++ | release, one-line change | 68 ms | 2 ms | 480 ms | 7 ms |
| generics | clang++ | debug, from clean | 146 ms | 2 ms | 248 ms | 7 ms |
| generics | clang++ | debug, one-line change | 100 ms | 2 ms | 87 ms | 8 ms |
| generics | clang++ | release, from clean | 135 ms | 2 ms | 758 ms | 6 ms |
| generics | clang++ | release, one-line change | 97 ms | 2 ms | 58 ms | 7 ms |
| generics | g++ | debug, from clean | 145 ms | 2 ms | 274 ms | 5 ms |
| generics | g++ | debug, one-line change | 100 ms | 2 ms | 74 ms | 8 ms |
| generics | g++ | release, from clean | 136 ms | 2 ms | 867 ms | 8 ms |
| generics | g++ | release, one-line change | 97 ms | 2 ms | 685 ms | 11 ms |
| json | clang++ | debug, from clean | 134 ms | 2 ms | 142 ms | 7 ms |
| json | clang++ | debug, one-line change | 131 ms | 2 ms | 141 ms | 6 ms |
| json | clang++ | release, from clean | 127 ms | 2 ms | 733 ms | 6 ms |
| json | clang++ | release, one-line change | 123 ms | 2 ms | 56 ms | 6 ms |
| json | g++ | debug, from clean | 134 ms | 2 ms | 150 ms | 5 ms |
| json | g++ | debug, one-line change | 131 ms | 2 ms | 149 ms | 8 ms |
| json | g++ | release, from clean | 127 ms | 2 ms | 939 ms | 7 ms |
| json | g++ | release, one-line change | 124 ms | 2 ms | 782 ms | 6 ms |
| load_once | clang++ | debug, from clean | 111 ms | 2 ms | 75 ms | 6 ms |
| load_once | clang++ | debug, one-line change | 68 ms | 2 ms | 73 ms | 6 ms |
| load_once | clang++ | release, from clean | 103 ms | 2 ms | 277 ms | 6 ms |
| load_once | clang++ | release, one-line change | 67 ms | 2 ms | 53 ms | 7 ms |
| load_once | g++ | debug, from clean | 111 ms | 2 ms | 60 ms | 5 ms |
| load_once | g++ | debug, one-line change | 65 ms | 2 ms | 59 ms | 8 ms |
| load_once | g++ | release, from clean | 103 ms | 2 ms | 432 ms | 6 ms |
| load_once | g++ | release, one-line change | 68 ms | 2 ms | 406 ms | 6 ms |
| nbody | clang++ | debug, from clean | 115 ms | 2 ms | 83 ms | 6 ms |
| nbody | clang++ | debug, one-line change | 72 ms | 2 ms | 81 ms | 7 ms |
| nbody | clang++ | release, from clean | 108 ms | 2 ms | 288 ms | 5 ms |
| nbody | clang++ | release, one-line change | 70 ms | 2 ms | 53 ms | 7 ms |
| nbody | g++ | debug, from clean | 116 ms | 2 ms | 69 ms | 5 ms |
| nbody | g++ | debug, one-line change | 70 ms | 2 ms | 69 ms | 7 ms |
| nbody | g++ | release, from clean | 110 ms | 2 ms | 533 ms | 4 ms |
| nbody | g++ | release, one-line change | 71 ms | 2 ms | 492 ms | 6 ms |
| parse_then_build | clang++ | debug, from clean | 110 ms | 2 ms | 75 ms | 5 ms |
| parse_then_build | clang++ | debug, one-line change | 67 ms | 2 ms | 73 ms | 7 ms |
| parse_then_build | clang++ | release, from clean | 104 ms | 2 ms | 281 ms | 6 ms |
| parse_then_build | clang++ | release, one-line change | 67 ms | 2 ms | 53 ms | 6 ms |
| parse_then_build | g++ | debug, from clean | 110 ms | 2 ms | 59 ms | 5 ms |
| parse_then_build | g++ | debug, one-line change | 66 ms | 2 ms | 59 ms | 8 ms |
| parse_then_build | g++ | release, from clean | 104 ms | 2 ms | 454 ms | 5 ms |
| parse_then_build | g++ | release, one-line change | 68 ms | 2 ms | 423 ms | 6 ms |
| raytrace | clang++ | debug, from clean | 117 ms | 2 ms | 93 ms | 7 ms |
| raytrace | clang++ | debug, one-line change | 73 ms | 2 ms | 90 ms | 7 ms |
| raytrace | clang++ | release, from clean | 109 ms | 2 ms | 311 ms | 9 ms |
| raytrace | clang++ | release, one-line change | 74 ms | 2 ms | 54 ms | 7 ms |
| raytrace | g++ | debug, from clean | 116 ms | 2 ms | 80 ms | 5 ms |
| raytrace | g++ | debug, one-line change | 73 ms | 2 ms | 80 ms | 8 ms |
| raytrace | g++ | release, from clean | 110 ms | 2 ms | 568 ms | 5 ms |
| raytrace | g++ | release, one-line change | 73 ms | 2 ms | 524 ms | 12 ms |
| short_threads | clang++ | debug, from clean | 110 ms | 2 ms | 78 ms | 6 ms |
| short_threads | clang++ | debug, one-line change | 68 ms | 2 ms | 72 ms | 8 ms |
| short_threads | clang++ | release, from clean | 103 ms | 2 ms | 276 ms | 6 ms |
| short_threads | clang++ | release, one-line change | 66 ms | 2 ms | 53 ms | 7 ms |
| short_threads | g++ | debug, from clean | 110 ms | 2 ms | 65 ms | 5 ms |
| short_threads | g++ | debug, one-line change | 67 ms | 2 ms | 58 ms | 7 ms |
| short_threads | g++ | release, from clean | 103 ms | 2 ms | 455 ms | 4 ms |
| short_threads | g++ | release, one-line change | 68 ms | 2 ms | 422 ms | 10 ms |
| words | clang++ | debug, from clean | 117 ms | 2 ms | 113 ms | 7 ms |
| words | clang++ | debug, one-line change | 73 ms | 2 ms | 91 ms | 8 ms |
| words | clang++ | release, from clean | 109 ms | 2 ms | 342 ms | 5 ms |
| words | clang++ | release, one-line change | 73 ms | 2 ms | 55 ms | 6 ms |
| words | g++ | debug, from clean | 115 ms | 2 ms | 108 ms | 6 ms |
| words | g++ | debug, one-line change | 72 ms | 2 ms | 81 ms | 7 ms |
| words | g++ | release, from clean | 109 ms | 2 ms | 750 ms | 6 ms |
| words | g++ | release, one-line change | 72 ms | 2 ms | 688 ms | 8 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.1 MiB | 1.48 s | 0.94× | 1.00× |
| double_buffer | idiomatic | 1209 ms | 14.2 MiB | 1.37 s | 0.59× | 0.64× |
| ecs | collect | 240 ms | 2.1 MiB | 1.65 s | 0.51× | 0.38× |
| ecs | disjoint | 112 ms | 2.0 MiB | 1.65 s | 1.09× | 0.81× |
| ecs | cell | 239 ms | 1.9 MiB | 1.65 s | 0.51× | 0.38× |
| ecs_frames | idiomatic | 253 ms | 10.2 MiB | 1.88 s | 0.89× | 0.83× |
| expr | idiomatic | 121 ms | 83.9 MiB | 1.50 s | 0.76× | 0.79× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.38 s | 0.65× | 0.73× |
| frame_systems | idiomatic | 3178 ms | 19.2 MiB | 1.67 s | 0.99× | 0.97× |
| frame_temps | idiomatic | 249 ms | 8.6 MiB | 1.37 s | 0.88× | 1.03× |
| generics | idiomatic | 530 ms | 22.7 MiB | 1.68 s | 0.90× | 0.94× |
| json | idiomatic | 198 ms | 195.2 MiB | 1.64 s | 0.63× | 0.69× |
| load_once | idiomatic | 73 ms | 125.8 MiB | 1.35 s | 0.97× | 0.92× |
| nbody | idiomatic | 308 ms | 2.5 MiB | 1.58 s | 0.84× | 0.99× |
| parse_then_build | idiomatic | 177 ms | 171.2 MiB | 1.34 s | 0.95× | 0.91× |
| raytrace | idiomatic | 507 ms | 3.9 MiB | 1.36 s | 0.92× | 1.22× |
| short_threads | idiomatic | 522 ms | 2.1 MiB | 1.45 s | 0.70× | 0.71× |
| words | idiomatic | 147 ms | 36.5 MiB | 1.51 s | 0.78× | 0.82× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.122+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190), `--param inline-unit-growth=100` (T-0234) and `-funswitch-loops` (T-0436). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Layout: every function and loop aligned to 64 bytes, in all three languages (T-0346).
- Dazzle: commit 0fd3a876
- Load average before / after: 0.21 / 0.95
