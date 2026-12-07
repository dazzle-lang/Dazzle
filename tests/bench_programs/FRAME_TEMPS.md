# `frame_temps`: per-frame temporaries, fresh lists against kept ones

The latest published run of `python tools/bench_frame_temps.py --base-dz <the dz before T-0471>` (2026-12-07, T-0471). `regions before` is the `dz` of 87a878f4, whose regions `malloc`ed and `free`d every large block on every frame; `regions` keeps them for the next frame. See `README.md` for what the program does.

| Compiler | Build | Lists | Per frame (median) | Per frame (fastest) | Peak |
|---|---|---|---:|---:|---:|
| clang | heap | fresh | 2.232 ms | 2.188 ms | 10.8 MiB |
| clang | heap | reuse | 0.528 ms | 0.506 ms | 10.8 MiB |
| clang | regions before | fresh | 2.115 ms | 2.058 ms | 10.8 MiB |
| clang | regions before | reuse | 0.526 ms | 0.503 ms | 10.8 MiB |
| clang | regions | fresh | 0.530 ms | 0.518 ms | 10.8 MiB |
| clang | regions | reuse | 0.524 ms | 0.501 ms | 10.8 MiB |
| gcc | heap | fresh | 2.336 ms | 2.217 ms | 10.8 MiB |
| gcc | heap | reuse | 0.547 ms | 0.526 ms | 10.2 MiB |
| gcc | regions before | fresh | 2.372 ms | 2.278 ms | 10.3 MiB |
| gcc | regions before | reuse | 0.565 ms | 0.538 ms | 10.3 MiB |
| gcc | regions | fresh | 0.591 ms | 0.569 ms | 10.3 MiB |
| gcc | regions | reuse | 0.553 ms | 0.529 ms | 10.5 MiB |

500 frames; the median and fastest of 10 runs of each, alternating, whole process included. `fresh` builds both lists in the loop's body every frame; `reuse` keeps them outside the loop and clears them. `heap` is `DZ_REGIONS=0`. Peak memory is the largest of any run.

- CPU: Intel64 Family 6 Model 191 Stepping 2, GenuineIntel (20 threads)
- OS: Windows-10-10.0.26100-SP0
- `clang`: clang version 21.1.0
- `gcc`: gcc (Rev2, Built by MSYS2 project) 14.2.0
- Dazzle: commit 96a76e58 plus T-0471
