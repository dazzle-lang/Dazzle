| Program | Compiler | Dazzle | C++ | Dazzle / C++ | Peak memory (Dazzle / C++) | Build from clean: Dazzle / C++ |
|---|---|---:|---:|---:|---:|---:|
| astar | clang++ | 301 ms | 410 ms | 0.74× | 9.8 MiB / 12.7 MiB | 0.41 s / 0.45 s |
| astar | g++ | 325 ms | 396 ms | 0.82× | 9.4 MiB / 12.7 MiB | 0.73 s / 0.38 s |
| double_buffer | clang++ | 724 ms | 1080 ms | 0.67× | 10.8 MiB / 15.2 MiB | 0.39 s / 0.31 s |
| double_buffer | g++ | 799 ms | 935 ms | 0.85× | 10.6 MiB / 14.6 MiB | 0.63 s / 0.28 s |
| ecs | clang++ | 121 ms | 184 ms | 0.66× | 2.2 MiB / 3.8 MiB | 0.89 s / 0.74 s |
| ecs | g++ | 91 ms | 125 ms | 0.73× | 1.6 MiB / 3.8 MiB | 1.07 s / 0.78 s |
| ecs_frames | clang++ | 226 ms | 327 ms | 0.69× | 11.1 MiB / 12.3 MiB | 1.15 s / 1.06 s |
| ecs_frames | g++ | 206 ms | 271 ms | 0.76× | 10.8 MiB / 12.3 MiB | 1.12 s / 1.06 s |
| expr | clang++ | 92 ms | 126 ms | 0.73× | 87.7 MiB / 121.2 MiB | 0.44 s / 0.62 s |
| expr | g++ | 96 ms | 131 ms | 0.73× | 88.0 MiB / 122.1 MiB | 0.79 s / 0.53 s |
| frame | clang++ | 185 ms | 277 ms | 0.67× | 2.9 MiB / 4.6 MiB | 0.41 s / 0.35 s |
| frame | g++ | 206 ms | 274 ms | 0.75× | 2.5 MiB / 4.7 MiB | 0.69 s / 0.33 s |
| frame_systems | clang++ | 3129 ms | 6705 ms | 0.47× | 21.2 MiB / 23.5 MiB | 0.49 s / 0.79 s |
| frame_systems | g++ | 3091 ms | 6666 ms | 0.46× | 20.8 MiB / 23.5 MiB | 0.80 s / 0.71 s |
| frame_temps | clang++ | 223 ms | 1082 ms | 0.21× | 5.6 MiB / 11.1 MiB | 0.38 s / 0.28 s |
| frame_temps | g++ | 258 ms | 1104 ms | 0.23× | 5.3 MiB / 11.1 MiB | 0.59 s / 0.26 s |
| generics | clang++ | 477 ms | 544 ms | 0.88× | 15.6 MiB / 24.6 MiB | 0.91 s / 0.89 s |
| generics | g++ | 499 ms | 538 ms | 0.93× | 15.3 MiB / 24.8 MiB | 1.00 s / 0.92 s |
| json | clang++ | 126 ms | 219 ms | 0.57× | 151.2 MiB / 181.1 MiB | 0.76 s / 0.72 s |
| json | g++ | 135 ms | 204 ms | 0.66× | 151.2 MiB / 179.2 MiB | 0.88 s / 0.70 s |
| load_once | clang++ | 72 ms | 89 ms | 0.80× | 125.8 MiB / 133.2 MiB | 0.35 s / 0.18 s |
| load_once | g++ | 67 ms | 90 ms | 0.75× | 125.5 MiB / 133.2 MiB | 0.50 s / 0.16 s |
| nbody | clang++ | 258 ms | 267 ms | 0.97× | 2.3 MiB / 3.7 MiB | 0.37 s / 0.35 s |
| nbody | g++ | 302 ms | 311 ms | 0.97× | 1.9 MiB / 3.7 MiB | 0.59 s / 0.30 s |
| parse_then_build | clang++ | 172 ms | 213 ms | 0.81× | 172.0 MiB / 188.3 MiB | 0.35 s / 0.24 s |
| parse_then_build | g++ | 161 ms | 210 ms | 0.77× | 172.1 MiB / 188.3 MiB | 0.52 s / 0.21 s |
| raytrace | clang++ | 467 ms | 455 ms | 1.03× | 3.3 MiB / 5.0 MiB | 0.39 s / 0.34 s |
| raytrace | g++ | 615 ms | 630 ms | 0.98× | 3.3 MiB / 5.0 MiB | 0.63 s / 0.30 s |
| short_threads | clang++ | 369 ms | 352 ms | 1.05× | 2.0 MiB / 3.8 MiB | 0.34 s / 0.23 s |
| short_threads | g++ | 371 ms | 355 ms | 1.05× | 1.9 MiB / 3.8 MiB | 0.50 s / 0.20 s |
| words | clang++ | 114 ms | 155 ms | 0.74× | 27.8 MiB / 32.1 MiB | 0.42 s / 0.42 s |
| words | g++ | 120 ms | 164 ms | 0.73× | 27.5 MiB / 32.2 MiB | 0.81 s / 0.42 s |

Build time, Dazzle / C++ / Rust:

| Program | Compiler | debug, from clean | debug, one-line change | release, from clean | release, one-line change |
|---|---|---:|---:|---:|---:|
| astar | clang++ | 0.20 s / 0.31 s / 0.17 s | 0.18 s / 0.31 s / 0.08 s | 0.41 s / 0.45 s / 1.49 s | 0.14 s / 0.45 s / 1.46 s |
| astar | g++ | 0.19 s / 0.31 s / 0.17 s | 0.17 s / 0.32 s / 0.08 s | 0.73 s / 0.38 s / 1.49 s | 0.66 s / 0.38 s / 1.46 s |
| double_buffer | clang++ | 0.17 s / 0.21 s / 0.12 s | 0.16 s / 0.21 s / 0.08 s | 0.39 s / 0.31 s / 1.38 s | 0.14 s / 0.30 s / 1.35 s |
| double_buffer | g++ | 0.16 s / 0.19 s / 0.12 s | 0.15 s / 0.20 s / 0.08 s | 0.63 s / 0.28 s / 1.38 s | 0.57 s / 0.28 s / 1.35 s |
| ecs | clang++ | 0.32 s / 0.50 s / 0.24 s | 0.28 s / 0.50 s / 0.08 s | 0.89 s / 0.74 s / 1.66 s | 0.21 s / 0.74 s / 1.55 s |
| ecs | g++ | 0.34 s / 0.59 s / 0.24 s | 0.28 s / 0.59 s / 0.08 s | 1.07 s / 0.78 s / 1.66 s | 0.86 s / 0.78 s / 1.55 s |
| ecs_frames | clang++ | 0.42 s / 0.72 s / 0.27 s | 0.26 s / 0.72 s / 0.09 s | 1.15 s / 1.06 s / 1.89 s | 0.23 s / 1.06 s / 1.81 s |
| ecs_frames | g++ | 0.47 s / 0.85 s / 0.27 s | 0.25 s / 0.86 s / 0.09 s | 1.12 s / 1.06 s / 1.89 s | 0.91 s / 1.06 s / 1.81 s |
| expr | clang++ | 0.20 s / 0.46 s / 0.17 s | 0.19 s / 0.47 s / 0.09 s | 0.44 s / 0.62 s / 1.51 s | 0.14 s / 0.62 s / 1.48 s |
| expr | g++ | 0.20 s / 0.52 s / 0.17 s | 0.18 s / 0.52 s / 0.09 s | 0.79 s / 0.53 s / 1.51 s | 0.70 s / 0.54 s / 1.48 s |
| frame | clang++ | 0.18 s / 0.22 s / 0.13 s | 0.17 s / 0.22 s / 0.08 s | 0.41 s / 0.35 s / 1.39 s | 0.14 s / 0.35 s / 1.36 s |
| frame | g++ | 0.17 s / 0.21 s / 0.13 s | 0.15 s / 0.21 s / 0.08 s | 0.69 s / 0.33 s / 1.39 s | 0.63 s / 0.33 s / 1.36 s |
| frame_systems | clang++ | 0.24 s / 0.48 s / 0.20 s | 0.20 s / 0.48 s / 0.09 s | 0.49 s / 0.79 s / 1.68 s | 0.16 s / 0.80 s / 1.65 s |
| frame_systems | g++ | 0.24 s / 0.54 s / 0.20 s | 0.19 s / 0.54 s / 0.09 s | 0.80 s / 0.71 s / 1.68 s | 0.71 s / 0.71 s / 1.65 s |
| frame_temps | clang++ | 0.17 s / 0.21 s / 0.12 s | 0.16 s / 0.20 s / 0.07 s | 0.38 s / 0.28 s / 1.37 s | 0.14 s / 0.28 s / 1.34 s |
| frame_temps | g++ | 0.16 s / 0.19 s / 0.12 s | 0.14 s / 0.19 s / 0.07 s | 0.59 s / 0.26 s / 1.37 s | 0.53 s / 0.26 s / 1.34 s |
| generics | clang++ | 0.32 s / 0.38 s / 0.17 s | 0.19 s / 0.38 s / 0.08 s | 0.91 s / 0.89 s / 1.68 s | 0.17 s / 0.89 s / 1.65 s |
| generics | g++ | 0.34 s / 0.47 s / 0.17 s | 0.18 s / 0.47 s / 0.08 s | 1.00 s / 0.92 s / 1.68 s | 0.79 s / 0.91 s / 1.65 s |
| json | clang++ | 0.23 s / 0.40 s / 0.15 s | 0.23 s / 0.40 s / 0.08 s | 0.76 s / 0.72 s / 1.65 s | 0.17 s / 0.72 s / 1.62 s |
| json | g++ | 0.24 s / 0.47 s / 0.15 s | 0.24 s / 0.47 s / 0.08 s | 0.88 s / 0.70 s / 1.65 s | 0.73 s / 0.70 s / 1.62 s |
| load_once | clang++ | 0.16 s / 0.14 s / 0.12 s | 0.15 s / 0.14 s / 0.07 s | 0.35 s / 0.18 s / 1.35 s | 0.14 s / 0.18 s / 1.34 s |
| load_once | g++ | 0.15 s / 0.12 s / 0.12 s | 0.13 s / 0.12 s / 0.07 s | 0.50 s / 0.16 s / 1.35 s | 0.45 s / 0.16 s / 1.34 s |
| nbody | clang++ | 0.18 s / 0.28 s / 0.15 s | 0.16 s / 0.28 s / 0.08 s | 0.37 s / 0.35 s / 1.59 s | 0.14 s / 0.35 s / 1.56 s |
| nbody | g++ | 0.17 s / 0.25 s / 0.15 s | 0.15 s / 0.25 s / 0.08 s | 0.59 s / 0.30 s / 1.59 s | 0.54 s / 0.30 s / 1.56 s |
| parse_then_build | clang++ | 0.17 s / 0.19 s / 0.12 s | 0.15 s / 0.19 s / 0.07 s | 0.35 s / 0.24 s / 1.35 s | 0.14 s / 0.24 s / 1.32 s |
| parse_then_build | g++ | 0.15 s / 0.16 s / 0.12 s | 0.14 s / 0.17 s / 0.07 s | 0.52 s / 0.21 s / 1.35 s | 0.47 s / 0.21 s / 1.32 s |
| raytrace | clang++ | 0.19 s / 0.28 s / 0.13 s | 0.17 s / 0.28 s / 0.07 s | 0.39 s / 0.34 s / 1.37 s | 0.14 s / 0.34 s / 1.34 s |
| raytrace | g++ | 0.17 s / 0.25 s / 0.13 s | 0.16 s / 0.25 s / 0.07 s | 0.63 s / 0.30 s / 1.37 s | 0.57 s / 0.30 s / 1.34 s |
| short_threads | clang++ | 0.16 s / 0.21 s / 0.14 s | 0.15 s / 0.21 s / 0.08 s | 0.34 s / 0.23 s / 1.45 s | 0.13 s / 0.23 s / 1.42 s |
| short_threads | g++ | 0.15 s / 0.18 s / 0.14 s | 0.13 s / 0.18 s / 0.08 s | 0.50 s / 0.20 s / 1.45 s | 0.45 s / 0.20 s / 1.42 s |
| words | clang++ | 0.20 s / 0.28 s / 0.17 s | 0.17 s / 0.28 s / 0.08 s | 0.42 s / 0.42 s / 1.52 s | 0.15 s / 0.42 s / 1.49 s |
| words | g++ | 0.20 s / 0.28 s / 0.17 s | 0.16 s / 0.27 s / 0.08 s | 0.81 s / 0.42 s / 1.52 s | 0.73 s / 0.42 s / 1.49 s |

Dazzle in debug with the TCC a release ships, which builds when no compiler is named:

| Program | From clean | One-line change | Memory, from clean |
|---|---:|---:|---:|
| astar | 0.12 s | 0.11 s | 72.5 MiB |
| double_buffer | 0.12 s | 0.10 s | 70.1 MiB |
| ecs | 0.17 s | 0.18 s | 91.5 MiB |
| ecs_frames | 0.19 s | 0.19 s | 99.2 MiB |
| expr | 0.12 s | 0.11 s | 72.9 MiB |
| frame | 0.12 s | 0.10 s | 69.6 MiB |
| frame_systems | 0.13 s | 0.12 s | 75.9 MiB |
| frame_temps | 0.11 s | 0.10 s | 68.8 MiB |
| generics | 0.15 s | 0.13 s | 84.5 MiB |
| json | 0.13 s | 0.13 s | 74.7 MiB |
| load_once | 0.11 s | 0.09 s | 70.1 MiB |
| nbody | 0.12 s | 0.10 s | 69.8 MiB |
| parse_then_build | 0.11 s | 0.09 s | 69.8 MiB |
| raytrace | 0.11 s | 0.10 s | 69.9 MiB |
| short_threads | 0.11 s | 0.09 s | 68.6 MiB |
| words | 0.12 s | 0.10 s | 72.8 MiB |

Build memory from clean, Dazzle / C++ / Rust: the most the build's processes held at once.

| Program | Compiler | debug, from clean | release, from clean |
|---|---|---:|---:|
| astar | clang++ | 157.9 MiB / 131.0 MiB / 207.6 MiB | 163.1 MiB / 127.3 MiB / 219.9 MiB |
| astar | g++ | 120.3 MiB / 97.2 MiB / 207.6 MiB | 137.3 MiB / 82.8 MiB / 219.9 MiB |
| double_buffer | clang++ | 164.8 MiB / 116.9 MiB / 192.7 MiB | 183.2 MiB / 117.3 MiB / 222.9 MiB |
| double_buffer | g++ | 105.5 MiB / 72.7 MiB / 192.7 MiB | 131.2 MiB / 64.7 MiB / 222.9 MiB |
| ecs | clang++ | 219.4 MiB / 141.6 MiB / 201.9 MiB | 199.0 MiB / 132.4 MiB / 226.8 MiB |
| ecs | g++ | 151.4 MiB / 140.5 MiB / 201.9 MiB | 191.9 MiB / 114.7 MiB / 226.8 MiB |
| ecs_frames | clang++ | 214.1 MiB / 162.1 MiB / 208.4 MiB | 209.1 MiB / 148.4 MiB / 240.4 MiB |
| ecs_frames | g++ | 158.2 MiB / 185.8 MiB / 208.4 MiB | 205.5 MiB / 149.2 MiB / 240.4 MiB |
| expr | clang++ | 182.7 MiB / 137.5 MiB / 211.4 MiB | 169.6 MiB / 131.9 MiB / 230.8 MiB |
| expr | g++ | 121.6 MiB / 139.6 MiB / 211.4 MiB | 147.0 MiB / 111.7 MiB / 230.8 MiB |
| frame | clang++ | 157.7 MiB / 119.1 MiB / 189.1 MiB | 160.1 MiB / 118.6 MiB / 219.7 MiB |
| frame | g++ | 105.8 MiB / 75.7 MiB / 189.1 MiB | 133.0 MiB / 67.5 MiB / 219.7 MiB |
| frame_systems | clang++ | 170.0 MiB / 140.6 MiB / 218.4 MiB | 170.5 MiB / 134.6 MiB / 227.4 MiB |
| frame_systems | g++ | 123.9 MiB / 139.6 MiB / 218.4 MiB | 141.2 MiB / 116.5 MiB / 227.4 MiB |
| frame_temps | clang++ | 150.9 MiB / 117.1 MiB / 190.7 MiB | 169.0 MiB / 117.2 MiB / 235.5 MiB |
| frame_temps | g++ | 104.7 MiB / 73.1 MiB / 190.7 MiB | 127.6 MiB / 62.6 MiB / 235.5 MiB |
| generics | clang++ | 168.7 MiB / 134.5 MiB / 210.4 MiB | 197.6 MiB / 129.0 MiB / 221.8 MiB |
| generics | g++ | 128.3 MiB / 116.1 MiB / 210.4 MiB | 194.3 MiB / 94.5 MiB / 221.8 MiB |
| json | clang++ | 161.6 MiB / 133.1 MiB / 196.7 MiB | 183.1 MiB / 129.3 MiB / 230.3 MiB |
| json | g++ | 133.1 MiB / 120.9 MiB / 196.7 MiB | 198.2 MiB / 97.0 MiB / 230.3 MiB |
| load_once | clang++ | 154.1 MiB / 109.4 MiB / 191.5 MiB | 156.2 MiB / 111.3 MiB / 221.9 MiB |
| load_once | g++ | 112.3 MiB / 51.1 MiB / 191.5 MiB | 121.8 MiB / 44.4 MiB / 221.9 MiB |
| nbody | clang++ | 159.3 MiB / 131.6 MiB / 203.0 MiB | 166.0 MiB / 129.0 MiB / 218.5 MiB |
| nbody | g++ | 112.9 MiB / 88.7 MiB / 203.0 MiB | 132.6 MiB / 78.4 MiB / 218.5 MiB |
| parse_then_build | clang++ | 152.2 MiB / 115.8 MiB / 185.3 MiB | 155.1 MiB / 116.1 MiB / 227.2 MiB |
| parse_then_build | g++ | 118.5 MiB / 68.6 MiB / 185.3 MiB | 123.4 MiB / 59.8 MiB / 227.2 MiB |
| raytrace | clang++ | 170.7 MiB / 129.8 MiB / 190.0 MiB | 160.6 MiB / 127.5 MiB / 225.9 MiB |
| raytrace | g++ | 107.4 MiB / 88.6 MiB / 190.0 MiB | 133.1 MiB / 80.1 MiB / 225.9 MiB |
| short_threads | clang++ | 158.9 MiB / 119.4 MiB / 192.1 MiB | 157.3 MiB / 118.5 MiB / 235.5 MiB |
| short_threads | g++ | 119.2 MiB / 73.3 MiB / 192.1 MiB | 121.8 MiB / 62.7 MiB / 235.5 MiB |
| words | clang++ | 161.6 MiB / 127.9 MiB / 208.4 MiB | 163.9 MiB / 126.0 MiB / 224.5 MiB |
| words | g++ | 119.6 MiB / 93.3 MiB / 208.4 MiB | 141.8 MiB / 81.9 MiB / 224.5 MiB |

<details>
<summary>Where Dazzle's build time goes, from `dz build --timings`</summary>

| Program | Compiler | Build | Dazzle's own phases | C and C++ headers | C compiler and link | Other |
|---|---|---|---:|---:|---:|---:|
| astar | clang++ | debug, from clean | 100 ms | 2 ms | 87 ms | 9 ms |
| astar | clang++ | debug, one-line change | 82 ms | 2 ms | 84 ms | 10 ms |
| astar | clang++ | release, from clean | 98 ms | 2 ms | 300 ms | 9 ms |
| astar | clang++ | release, one-line change | 82 ms | 2 ms | 52 ms | 9 ms |
| astar | g++ | debug, from clean | 100 ms | 2 ms | 76 ms | 9 ms |
| astar | g++ | debug, one-line change | 82 ms | 2 ms | 73 ms | 9 ms |
| astar | g++ | release, from clean | 98 ms | 2 ms | 624 ms | 9 ms |
| astar | g++ | release, one-line change | 84 ms | 2 ms | 563 ms | 9 ms |
| double_buffer | clang++ | debug, from clean | 94 ms | 2 ms | 72 ms | 7 ms |
| double_buffer | clang++ | debug, one-line change | 79 ms | 2 ms | 73 ms | 10 ms |
| double_buffer | clang++ | release, from clean | 92 ms | 2 ms | 288 ms | 6 ms |
| double_buffer | clang++ | release, one-line change | 79 ms | 2 ms | 51 ms | 10 ms |
| double_buffer | g++ | debug, from clean | 93 ms | 2 ms | 59 ms | 8 ms |
| double_buffer | g++ | debug, one-line change | 80 ms | 2 ms | 60 ms | 8 ms |
| double_buffer | g++ | release, from clean | 93 ms | 2 ms | 529 ms | 7 ms |
| double_buffer | g++ | release, one-line change | 80 ms | 2 ms | 480 ms | 8 ms |
| ecs | clang++ | debug, from clean | 147 ms | 2 ms | 160 ms | 9 ms |
| ecs | clang++ | debug, one-line change | 147 ms | 2 ms | 117 ms | 11 ms |
| ecs | clang++ | release, from clean | 147 ms | 2 ms | 726 ms | 11 ms |
| ecs | clang++ | release, one-line change | 146 ms | 2 ms | 55 ms | 10 ms |
| ecs | g++ | debug, from clean | 150 ms | 2 ms | 179 ms | 8 ms |
| ecs | g++ | debug, one-line change | 146 ms | 2 ms | 125 ms | 11 ms |
| ecs | g++ | release, from clean | 147 ms | 2 ms | 915 ms | 10 ms |
| ecs | g++ | release, one-line change | 146 ms | 2 ms | 701 ms | 11 ms |
| ecs_frames | clang++ | debug, from clean | 160 ms | 2 ms | 246 ms | 11 ms |
| ecs_frames | clang++ | debug, one-line change | 157 ms | 2 ms | 88 ms | 12 ms |
| ecs_frames | clang++ | release, from clean | 159 ms | 2 ms | 980 ms | 10 ms |
| ecs_frames | clang++ | release, one-line change | 158 ms | 2 ms | 57 ms | 12 ms |
| ecs_frames | g++ | debug, from clean | 157 ms | 2 ms | 300 ms | 10 ms |
| ecs_frames | g++ | debug, one-line change | 156 ms | 2 ms | 82 ms | 11 ms |
| ecs_frames | g++ | release, from clean | 158 ms | 2 ms | 948 ms | 8 ms |
| ecs_frames | g++ | release, one-line change | 157 ms | 2 ms | 743 ms | 13 ms |
| expr | clang++ | debug, from clean | 96 ms | 2 ms | 93 ms | 8 ms |
| expr | clang++ | debug, one-line change | 82 ms | 2 ms | 92 ms | 10 ms |
| expr | clang++ | release, from clean | 95 ms | 2 ms | 338 ms | 6 ms |
| expr | clang++ | release, one-line change | 82 ms | 2 ms | 52 ms | 10 ms |
| expr | g++ | debug, from clean | 98 ms | 2 ms | 88 ms | 8 ms |
| expr | g++ | debug, one-line change | 83 ms | 2 ms | 86 ms | 10 ms |
| expr | g++ | release, from clean | 97 ms | 2 ms | 685 ms | 8 ms |
| expr | g++ | release, one-line change | 81 ms | 2 ms | 606 ms | 10 ms |
| frame | clang++ | debug, from clean | 96 ms | 2 ms | 76 ms | 8 ms |
| frame | clang++ | debug, one-line change | 82 ms | 2 ms | 76 ms | 8 ms |
| frame | clang++ | release, from clean | 96 ms | 2 ms | 303 ms | 8 ms |
| frame | clang++ | release, one-line change | 81 ms | 2 ms | 52 ms | 9 ms |
| frame | g++ | debug, from clean | 97 ms | 2 ms | 64 ms | 7 ms |
| frame | g++ | debug, one-line change | 79 ms | 2 ms | 64 ms | 9 ms |
| frame | g++ | release, from clean | 95 ms | 2 ms | 587 ms | 8 ms |
| frame | g++ | release, one-line change | 81 ms | 2 ms | 536 ms | 10 ms |
| frame_systems | clang++ | debug, from clean | 107 ms | 2 ms | 119 ms | 8 ms |
| frame_systems | clang++ | debug, one-line change | 93 ms | 2 ms | 93 ms | 8 ms |
| frame_systems | clang++ | release, from clean | 107 ms | 2 ms | 370 ms | 8 ms |
| frame_systems | clang++ | release, one-line change | 92 ms | 2 ms | 55 ms | 11 ms |
| frame_systems | g++ | debug, from clean | 107 ms | 2 ms | 127 ms | 8 ms |
| frame_systems | g++ | debug, one-line change | 91 ms | 2 ms | 87 ms | 10 ms |
| frame_systems | g++ | release, from clean | 108 ms | 2 ms | 685 ms | 8 ms |
| frame_systems | g++ | release, one-line change | 93 ms | 2 ms | 598 ms | 14 ms |
| frame_temps | clang++ | debug, from clean | 90 ms | 2 ms | 70 ms | 7 ms |
| frame_temps | clang++ | debug, one-line change | 78 ms | 2 ms | 70 ms | 8 ms |
| frame_temps | clang++ | release, from clean | 91 ms | 2 ms | 279 ms | 8 ms |
| frame_temps | clang++ | release, one-line change | 77 ms | 2 ms | 51 ms | 9 ms |
| frame_temps | g++ | debug, from clean | 93 ms | 2 ms | 55 ms | 6 ms |
| frame_temps | g++ | debug, one-line change | 74 ms | 2 ms | 56 ms | 9 ms |
| frame_temps | g++ | release, from clean | 90 ms | 2 ms | 487 ms | 7 ms |
| frame_temps | g++ | release, one-line change | 77 ms | 2 ms | 446 ms | 9 ms |
| generics | clang++ | debug, from clean | 123 ms | 2 ms | 182 ms | 9 ms |
| generics | clang++ | debug, one-line change | 108 ms | 2 ms | 73 ms | 11 ms |
| generics | clang++ | release, from clean | 122 ms | 2 ms | 774 ms | 9 ms |
| generics | clang++ | release, one-line change | 107 ms | 2 ms | 53 ms | 12 ms |
| generics | g++ | debug, from clean | 123 ms | 2 ms | 210 ms | 7 ms |
| generics | g++ | debug, one-line change | 107 ms | 2 ms | 59 ms | 8 ms |
| generics | g++ | release, from clean | 123 ms | 2 ms | 864 ms | 10 ms |
| generics | g++ | release, one-line change | 108 ms | 2 ms | 673 ms | 11 ms |
| json | clang++ | debug, from clean | 110 ms | 2 ms | 115 ms | 8 ms |
| json | clang++ | debug, one-line change | 107 ms | 2 ms | 112 ms | 11 ms |
| json | clang++ | release, from clean | 108 ms | 2 ms | 648 ms | 7 ms |
| json | clang++ | release, one-line change | 106 ms | 2 ms | 53 ms | 9 ms |
| json | g++ | debug, from clean | 107 ms | 2 ms | 119 ms | 9 ms |
| json | g++ | debug, one-line change | 108 ms | 2 ms | 118 ms | 10 ms |
| json | g++ | release, from clean | 108 ms | 2 ms | 759 ms | 7 ms |
| json | g++ | release, one-line change | 109 ms | 2 ms | 612 ms | 10 ms |
| load_once | clang++ | debug, from clean | 89 ms | 2 ms | 67 ms | 7 ms |
| load_once | clang++ | debug, one-line change | 74 ms | 2 ms | 67 ms | 9 ms |
| load_once | clang++ | release, from clean | 89 ms | 2 ms | 247 ms | 9 ms |
| load_once | clang++ | release, one-line change | 74 ms | 2 ms | 52 ms | 8 ms |
| load_once | g++ | debug, from clean | 89 ms | 2 ms | 50 ms | 7 ms |
| load_once | g++ | debug, one-line change | 73 ms | 2 ms | 52 ms | 7 ms |
| load_once | g++ | release, from clean | 89 ms | 2 ms | 399 ms | 10 ms |
| load_once | g++ | release, one-line change | 74 ms | 2 ms | 369 ms | 8 ms |
| nbody | clang++ | debug, from clean | 96 ms | 2 ms | 72 ms | 8 ms |
| nbody | clang++ | debug, one-line change | 79 ms | 2 ms | 73 ms | 9 ms |
| nbody | clang++ | release, from clean | 94 ms | 2 ms | 266 ms | 10 ms |
| nbody | clang++ | release, one-line change | 80 ms | 2 ms | 51 ms | 8 ms |
| nbody | g++ | debug, from clean | 97 ms | 2 ms | 58 ms | 8 ms |
| nbody | g++ | debug, one-line change | 80 ms | 2 ms | 58 ms | 9 ms |
| nbody | g++ | release, from clean | 95 ms | 2 ms | 486 ms | 9 ms |
| nbody | g++ | release, one-line change | 80 ms | 2 ms | 451 ms | 9 ms |
| parse_then_build | clang++ | debug, from clean | 88 ms | 2 ms | 68 ms | 9 ms |
| parse_then_build | clang++ | debug, one-line change | 75 ms | 2 ms | 69 ms | 8 ms |
| parse_then_build | clang++ | release, from clean | 89 ms | 2 ms | 256 ms | 7 ms |
| parse_then_build | clang++ | release, one-line change | 76 ms | 2 ms | 53 ms | 10 ms |
| parse_then_build | g++ | debug, from clean | 88 ms | 2 ms | 54 ms | 6 ms |
| parse_then_build | g++ | debug, one-line change | 75 ms | 2 ms | 52 ms | 7 ms |
| parse_then_build | g++ | release, from clean | 89 ms | 2 ms | 424 ms | 7 ms |
| parse_then_build | g++ | release, one-line change | 73 ms | 2 ms | 389 ms | 9 ms |
| raytrace | clang++ | debug, from clean | 93 ms | 2 ms | 82 ms | 9 ms |
| raytrace | clang++ | debug, one-line change | 79 ms | 2 ms | 82 ms | 10 ms |
| raytrace | clang++ | release, from clean | 93 ms | 2 ms | 284 ms | 9 ms |
| raytrace | clang++ | release, one-line change | 79 ms | 2 ms | 51 ms | 10 ms |
| raytrace | g++ | debug, from clean | 94 ms | 2 ms | 69 ms | 9 ms |
| raytrace | g++ | debug, one-line change | 79 ms | 2 ms | 70 ms | 9 ms |
| raytrace | g++ | release, from clean | 94 ms | 2 ms | 524 ms | 9 ms |
| raytrace | g++ | release, one-line change | 79 ms | 2 ms | 478 ms | 10 ms |
| short_threads | clang++ | debug, from clean | 90 ms | 2 ms | 66 ms | 7 ms |
| short_threads | clang++ | debug, one-line change | 73 ms | 2 ms | 67 ms | 9 ms |
| short_threads | clang++ | release, from clean | 88 ms | 2 ms | 247 ms | 6 ms |
| short_threads | clang++ | release, one-line change | 73 ms | 2 ms | 51 ms | 9 ms |
| short_threads | g++ | debug, from clean | 88 ms | 2 ms | 50 ms | 9 ms |
| short_threads | g++ | debug, one-line change | 75 ms | 2 ms | 51 ms | 8 ms |
| short_threads | g++ | release, from clean | 88 ms | 2 ms | 401 ms | 8 ms |
| short_threads | g++ | release, one-line change | 74 ms | 2 ms | 369 ms | 8 ms |
| words | clang++ | debug, from clean | 96 ms | 2 ms | 93 ms | 8 ms |
| words | clang++ | debug, one-line change | 80 ms | 2 ms | 79 ms | 9 ms |
| words | clang++ | release, from clean | 95 ms | 2 ms | 314 ms | 9 ms |
| words | clang++ | release, one-line change | 82 ms | 2 ms | 52 ms | 11 ms |
| words | g++ | debug, from clean | 96 ms | 2 ms | 89 ms | 9 ms |
| words | g++ | debug, one-line change | 79 ms | 2 ms | 69 ms | 9 ms |
| words | g++ | release, from clean | 96 ms | 2 ms | 707 ms | 9 ms |
| words | g++ | release, one-line change | 81 ms | 2 ms | 641 ms | 10 ms |

</details>

Rust halves, each version of a program a binary of its crate in `rust/`, built with `cargo build --release`:

| Program | Rust version | Run time | Peak memory | Build from clean | Dazzle / Rust, clang++ | Dazzle / Rust, g++ |
|---|---|---:|---:|---:|---:|---:|
| astar | idiomatic | 322 ms | 9.0 MiB | 1.49 s | 0.94× | 1.01× |
| double_buffer | idiomatic | 1209 ms | 14.2 MiB | 1.38 s | 0.60× | 0.66× |
| ecs | collect | 240 ms | 2.1 MiB | 1.66 s | 0.50× | 0.38× |
| ecs | disjoint | 111 ms | 2.0 MiB | 1.66 s | 1.09× | 0.82× |
| ecs | cell | 240 ms | 2.0 MiB | 1.66 s | 0.50× | 0.38× |
| ecs_frames | idiomatic | 254 ms | 10.0 MiB | 1.89 s | 0.89× | 0.81× |
| expr | idiomatic | 121 ms | 83.7 MiB | 1.51 s | 0.76× | 0.79× |
| frame | idiomatic | 281 ms | 3.3 MiB | 1.39 s | 0.66× | 0.73× |
| frame_systems | idiomatic | 3192 ms | 19.1 MiB | 1.68 s | 0.98× | 0.97× |
| frame_temps | idiomatic | 248 ms | 8.7 MiB | 1.37 s | 0.90× | 1.04× |
| generics | idiomatic | 531 ms | 22.7 MiB | 1.68 s | 0.90× | 0.94× |
| json | idiomatic | 201 ms | 195.1 MiB | 1.65 s | 0.63× | 0.67× |
| load_once | idiomatic | 74 ms | 125.9 MiB | 1.35 s | 0.97× | 0.91× |
| nbody | idiomatic | 306 ms | 2.5 MiB | 1.59 s | 0.84× | 0.99× |
| parse_then_build | idiomatic | 179 ms | 171.6 MiB | 1.35 s | 0.96× | 0.90× |
| raytrace | idiomatic | 507 ms | 3.8 MiB | 1.37 s | 0.92× | 1.21× |
| short_threads | idiomatic | 519 ms | 2.1 MiB | 1.45 s | 0.71× | 0.72× |
| words | idiomatic | 148 ms | 36.6 MiB | 1.52 s | 0.77× | 0.81× |

Run time is the median of 10 runs of each half, alternating. Build time is the median of 3 builds, in debug and in `--release`. From clean, `build/` is deleted first: for Dazzle, `dz build` then compiles the program, and finds the runtime and the standard library already compiled, and `stdlib.h` already imported, in its per-user cache, as a C++ program finds its standard library already built; for C++, one compiler invocation. After a one-line change, a function is appended to the program's source and its number changed before each build, one more build first not counted: Dazzle compiles the program's own generated C again and links, and C++ compiles its one file again. Rust is built by `cargo build`, one binary from an empty target folder, its standard library already built, and after the same change to that binary's source; a program written several ways shows the median of its versions' builds. Dazzle's own phases are reading the manifests, parsing, macros, resolving names, type checking, ownership, placement, instantiating generics and emitting the C. Other is what no phase accounts for, mostly starting `dz` and linking the vendored libraries. Peak memory is the largest resident set of any run.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.121+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- Mode: `--release`. C++ flags: `-std=c++17 -fno-exceptions -fno-rtti -Wall -Wextra -O2 -flto=auto`; Dazzle's generated code gets the same and `-fno-finite-loops -fno-strict-aliasing`, and with g++ in an optimised build `--param max-inline-insns-auto=70` (T-0190), `--param inline-unit-growth=100` (T-0234) and `-funswitch-loops` (T-0436). A program's `cxx_flags.txt` adds flags to both of its halves: `raytrace` and `ecs` have `-ffp-contract=off` (T-0174).
- Layout: every function and loop aligned to 64 bytes, in all three languages (T-0346).
- Dazzle: commit 9ca65cae
- Load average before / after: 1.13 / 1.21
