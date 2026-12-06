# Build time at scale (T-0012)

Written by `python tools/bench_scale.py --markdown tests/bench_programs/SCALE.md`, which generates a project of N modules and the same program in C++ and Rust (`target/scale/<N>/`).

## Emitting C in half the time, and builds timed unwatched (2026-12-06, clang)

After T-0403, which made emitting C about twice as fast without changing a byte of it. Dazzle
alone, on the 100-module project generated before: the user asked for no Rust or C++ builds
this time. Debug three builds a scenario, release one, the median, each timed with nothing
watching it, and its memory from one more build, watched.

**Timing was skewed before this run.** `build_memory.py` sampled every 10 ms during the timed
builds, and reading a process's `smaps_rollup` walks its page tables under its memory map's
lock: it made `dz`'s `emit C` 50% slower at 100 modules, and the whole TCC build 2.55 s where
it is 2.07 s. Every time on this page before this section was taken that way, Rust's and
C++'s too, by however much each was slowed. Builds are now timed unwatched (T-0403).

| 100 modules, Dazzle | from clean | nothing changed | leaf module changed | root module changed |
|---|---:|---:|---:|---:|
| debug, its TCC | 2.07 s | 0.01 s | 0.84 s | 0.84 s |
| debug, clang | 3.27 s | 0.01 s | 0.91 s | 0.90 s |
| release, clang | 8.34 s | 0.01 s | 1.41 s | 1.43 s |
| memory, debug, its TCC | 826 MiB | 14 MiB | 398 MiB | 398 MiB |
| memory, debug, clang | 2037 MiB | 14 MiB | 443 MiB | 443 MiB |
| memory, release, clang | 1576 MiB | 14 MiB | 523 MiB | 524 MiB |

Dazzle's own phases are 1.72 s from clean and 0.72 s after an edit, in every mode; `emit C` is
590 ms of the first and 165 ms of the second (T-0424 is what is left of it).

- `dz`: commit 288ba746; AMD Ryzen 7 H 255 (16 threads), Linux 6.12, clang 19.1.7.

## C output, the bundled TCC, and build memory (2026-12-05, clang)

The first run since Dazzle compiles to C (D-0145). In debug, Dazzle is built twice: with
clang, and as `dz build` builds when no compiler is named, by the TCC a release ships
(T-0347). Every build's memory is measured, every process it ran summed (`tools/build_memory.py`).
Debug at 50 and 100 modules, three builds a scenario; release at 100 modules, one build each.

With the TCC, a build from clean at 100 modules is 3.2 s, from 7.8 s through C++ on
2026-11-29, and 4.5 s with clang. But Dazzle's own phases have grown: 2.94 s from clean, from
1.87 s, and 1.08 s after a leaf edit, from 0.56 s, so an edit takes 1.20 s where it took 0.81.
Emitting the C is most of it: 1,562 ms from clean, where the C++ emitter took 690 ms, and
458 ms after a leaf edit (T-0403). Release from clean is 9.7 s, from 18.0 s.

Later the same day, T-0403's first round, measured like for like on one copy of the project
rather than by this script: `emit C` from clean 1,104 to 996 ms, after a leaf edit 385 to
225 ms, with the TCC. The tables below are from before it.

**Debug:**

| Modules | Lines | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---:|---|---:|---:|---:|---:|
| 50 | 25552 | Dazzle, its TCC | 1.54 s | 0.00 s | 0.60 s | 0.60 s |
| 50 | 25552 | Dazzle, clang | 2.17 s | 0.01 s | 0.67 s | 0.67 s |
| 50 | 17200 | C++, clang++ | 2.72 s | 0.01 s | 0.72 s | 0.66 s |
| 50 | 24902 | Rust, a crate per module | 2.43 s | 0.03 s | 0.16 s | 1.43 s |
| 50 | 24952 | Rust, one crate | 1.46 s | 0.01 s | 0.33 s | 0.34 s |
| 100 | 51102 | Dazzle, its TCC | 3.22 s | 0.01 s | 1.20 s | 1.20 s |
| 100 | 51102 | Dazzle, clang | 4.51 s | 0.01 s | 1.27 s | 1.25 s |
| 100 | 34400 | C++, clang++ | 5.46 s | 0.05 s | 1.14 s | 1.03 s |
| 100 | 49802 | Rust, a crate per module | 4.96 s | 0.07 s | 0.23 s | 2.95 s |
| 100 | 49902 | Rust, one crate | 2.84 s | 0.01 s | 0.60 s | 0.61 s |

The most memory each build held at once, every process it ran summed.

| Modules | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 50 | Dazzle, its TCC | 504 MiB | 17 MiB | 223 MiB | 223 MiB |
| 50 | Dazzle, clang | 1297 MiB | 17 MiB | 327 MiB | 295 MiB |
| 50 | C++, clang++ | 743 MiB | 0 MiB | 145 MiB | 145 MiB |
| 50 | Rust, a crate per module | 234 MiB | 20 MiB | 203 MiB | 220 MiB |
| 50 | Rust, one crate | 447 MiB | 18 MiB | 342 MiB | 361 MiB |
| 100 | Dazzle, its TCC | 964 MiB | 17 MiB | 381 MiB | 381 MiB |
| 100 | Dazzle, clang | 1901 MiB | 17 MiB | 426 MiB | 468 MiB |
| 100 | C++, clang++ | 797 MiB | 0 MiB | 216 MiB | 213 MiB |
| 100 | Rust, a crate per module | 269 MiB | 22 MiB | 254 MiB | 259 MiB |
| 100 | Rust, one crate | 683 MiB | 18 MiB | 496 MiB | 498 MiB |

Where Dazzle's time goes: its own phases / the C compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 50 | clang | 1.34 s / 0.78 s | 0.00 s / 0.00 s | 0.52 s / 0.12 s | 0.53 s / 0.12 s |
| 100 | clang | 2.94 s / 1.50 s | 0.00 s / 0.00 s | 1.08 s / 0.14 s | 1.06 s / 0.14 s |

Each cell is the median of the builds asked for. Debug is `-O0 -g` and `cargo build`'s dev profile; release is `-O2 -flto=auto` and `cargo build --release`, with Rust twice: with LTO set to match (`opt-level = 2`, fat LTO, one codegen unit, `panic = "abort"`), and as cargo's default profile has it (`-O3`, no LTO). Dazzle is `dz build --cc` with the C compiler of the C++ one's family; in debug it is also built as `dz build` builds unasked, by the TCC a release ships. Memory is every process a build ran, summed (proportional set sizes, sampled every 10 ms). C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. Rust is `cargo build`, with a crate for each module and the dependencies Dazzle's have, or one crate with a `mod` for each; it links with its own `lld`. From clean deletes every `build/` and `target/` folder (Dazzle's per-user cache stays, as the C++ and Rust standard libraries stay built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- `dz`: commit fec3498b
- Load average before / after: 2.62 / 8.24

**Release:**

| Modules | Lines | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---:|---|---:|---:|---:|---:|
| 100 | 51102 | Dazzle, clang | 9.73 s | 0.01 s | 1.84 s | 1.84 s |
| 100 | 34400 | C++, clang++ | 113.30 s | 0.05 s | 105.66 s | 107.54 s |
| 100 | 49802 | Rust, a crate per module, LTO | 43.09 s | 0.07 s | 38.42 s | 42.92 s |
| 100 | 49902 | Rust, one crate, LTO | 66.30 s | 0.01 s | 65.62 s | 65.98 s |
| 100 | 49802 | Rust, a crate per module, cargo's default | 5.76 s | 0.06 s | 0.35 s | 5.74 s |
| 100 | 49902 | Rust, one crate, cargo's default | 4.01 s | 0.01 s | 4.04 s | 4.03 s |

The most memory each build held at once, every process it ran summed.

| Modules | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 100 | Dazzle, clang | 1585 MiB | 17 MiB | 507 MiB | 507 MiB |
| 100 | C++, clang++ | 976 MiB | 0 MiB | 977 MiB | 973 MiB |
| 100 | Rust, a crate per module, LTO | 1096 MiB | 22 MiB | 1098 MiB | 1108 MiB |
| 100 | Rust, one crate, LTO | 1102 MiB | 19 MiB | 1152 MiB | 1129 MiB |
| 100 | Rust, a crate per module, cargo's default | 373 MiB | 22 MiB | 170 MiB | 395 MiB |
| 100 | Rust, one crate, cargo's default | 685 MiB | 18 MiB | 708 MiB | 691 MiB |

Where Dazzle's time goes: its own phases / the C compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 100 | clang | 2.85 s / 6.80 s | 0.00 s / 0.00 s | 1.12 s / 0.66 s | 1.11 s / 0.68 s |

Each cell is the median of the builds asked for. Debug is `-O0 -g` and `cargo build`'s dev profile; release is `-O2 -flto=auto` and `cargo build --release`, with Rust twice: with LTO set to match (`opt-level = 2`, fat LTO, one codegen unit, `panic = "abort"`), and as cargo's default profile has it (`-O3`, no LTO). Dazzle is `dz build --cc` with the C compiler of the C++ one's family; in debug it is also built as `dz build` builds unasked, by the TCC a release ships. Memory is every process a build ran, summed (proportional set sizes, sampled every 10 ms). C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. Rust is `cargo build`, with a crate for each module and the dependencies Dazzle's have, or one crate with a `mod` for each; it links with its own `lld`. From clean deletes every `build/` and `target/` folder (Dazzle's per-user cache stays, as the C++ and Rust standard libraries stay built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- `dz`: commit fec3498b
- Load average before / after: 8.24 / 1.71

## Release, and a faster front end (2026-11-29, clang++)

Release had not been measured at scale. One build of each, not a median:

| 100 modules, release, clang++ | From clean | One module changed |
|---|---:|---:|
| Dazzle, as `dz build --release` is | 37.8 s | 27.2 s |
| Dazzle, ThinLTO with `mold` (tried, not built in) | 17.9 s | 1.4 s |
| Rust, one crate, cargo's default | 3.9 s | 3.9 s |
| Rust, a crate per module, cargo's default | 5.6 s | 0.3 s |
| Rust, one crate, fat LTO | 64.6 s | 64.6 s |
| Rust, a crate per module, fat LTO | 41.8 s | 36.9 s |

`dz build --release` gives clang `-flto=auto`, which for clang is full LTO: the link
optimises the whole program on one core, 25 of the 38 seconds, and again after any edit.
ThinLTO takes the link apart, and with `mold` and its cache only what an edit reaches is done
again; a run-time cost of up to 9% (`astar`, `frame`) comes with it, with the ray tracer and
the ECS 3-4% faster. Rust builds release far faster than Dazzle unless it is asked for the
same LTO. The release run with medians was stopped: four Rust variants, four scenarios and
four builds of each took over half an hour a size.

**Since the same day** `--release` with clang is ThinLTO (T-0292): 18.0 s from clean, and
1.4 s after a one-module change, 6.1 s when the module is the one everything imports.

Debug, after the front end kept answers it was working out again (placement 317 to 218 ms,
ownership 478 to 332, C++ emission 920 to 690):

| Modules | Lines | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---:|---|---:|---:|---:|---:|
| 50 | 25552 | Dazzle, clang++ | 3.29 s | 0.01 s | 0.49 s | 0.49 s |
| 50 | 17200 | C++, clang++ | 2.58 s | 0.01 s | 0.69 s | 0.64 s |
| 50 | 24902 | Rust, a crate per module | 2.37 s | 0.03 s | 0.16 s | 1.37 s |
| 50 | 24952 | Rust, one crate | 1.45 s | 0.01 s | 0.33 s | 0.33 s |
| 50 | 25552 | Dazzle, g++ | 3.76 s | 0.00 s | 0.56 s | 0.51 s |
| 50 | 17200 | C++, g++ | 2.89 s | 0.01 s | 0.73 s | 0.69 s |
| 100 | 51102 | Dazzle, clang++ | 7.80 s | 0.01 s | 0.81 s | 0.80 s |
| 100 | 34400 | C++, clang++ | 5.20 s | 0.05 s | 1.10 s | 1.00 s |
| 100 | 49802 | Rust, a crate per module | 4.87 s | 0.07 s | 0.23 s | 2.90 s |
| 100 | 49902 | Rust, one crate | 2.81 s | 0.01 s | 0.59 s | 0.60 s |
| 100 | 51102 | Dazzle, g++ | 8.34 s | 0.01 s | 0.91 s | 0.82 s |
| 100 | 34400 | C++, g++ | 5.68 s | 0.05 s | 1.14 s | 1.07 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 50 | clang++ | 0.94 s / 2.31 s | 0.00 s / 0.00 s | 0.30 s / 0.17 s | 0.30 s / 0.16 s |
| 50 | g++ | 0.94 s / 2.78 s | 0.00 s / 0.00 s | 0.30 s / 0.23 s | 0.30 s / 0.18 s |
| 100 | clang++ | 1.87 s / 5.85 s | 0.01 s / 0.00 s | 0.56 s / 0.21 s | 0.56 s / 0.20 s |
| 100 | g++ | 1.85 s / 6.42 s | 0.01 s / 0.00 s | 0.55 s / 0.31 s | 0.56 s / 0.22 s |

Each cell is the median of the builds asked for, in debug (`-O0 -g`, and `cargo build`'s dev profile). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. Rust is `cargo build`, with a crate for each module and the dependencies Dazzle's have, or one crate with a `mod` for each; it links with its own `lld`. From clean deletes every `build/` and `target/` folder (Dazzle's per-user cache stays, as the C++ and Rust standard libraries stay built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- `dz`: commit 7ace0e3 with the front end's caches
- Load average before / after: 8.83 / 6.99

## With Rust (2026-11-29, clang++ and g++)

The same program twice in Rust: a crate for each module, as Dazzle's modules are each their
own, and one crate with a `mod` for each. In debug, Rust builds faster from clean and after an
edit to a module nobody depends on. Dazzle is fastest with nothing changed, and after an edit
to the module everything depends on it is well ahead of a crate per module, which compiles
every dependent again. After a one-line change at 100 modules, 0.65 s of Dazzle's 0.90 s is
its own front end, and placement alone is 316 ms: it is redone for the whole program, where
ownership (18 ms) is not.

| Modules | Lines | Build | from clean | nothing changed | leaf module changed | root module changed |
|---:|---:|---|---:|---:|---:|---:|
| 50 | 25552 | Dazzle, clang++ | 3.45 s | 0.01 s | 0.53 s | 0.53 s |
| 50 | 17200 | C++, clang++ | 2.58 s | 0.01 s | 0.68 s | 0.63 s |
| 50 | 24902 | Rust, a crate per module | 2.36 s | 0.03 s | 0.16 s | 1.37 s |
| 50 | 24952 | Rust, one crate | 1.45 s | 0.01 s | 0.32 s | 0.33 s |
| 50 | 25552 | Dazzle, g++ | 3.92 s | 0.01 s | 0.60 s | 0.56 s |
| 50 | 17200 | C++, g++ | 2.86 s | 0.02 s | 0.73 s | 0.69 s |
| 100 | 51102 | Dazzle, clang++ | 8.19 s | 0.01 s | 0.90 s | 0.89 s |
| 100 | 34400 | C++, clang++ | 5.16 s | 0.05 s | 1.09 s | 0.98 s |
| 100 | 49802 | Rust, a crate per module | 4.83 s | 0.06 s | 0.22 s | 2.86 s |
| 100 | 49902 | Rust, one crate | 2.79 s | 0.01 s | 0.59 s | 0.60 s |
| 100 | 51102 | Dazzle, g++ | 8.81 s | 0.01 s | 1.01 s | 0.91 s |
| 100 | 34400 | C++, g++ | 5.67 s | 0.05 s | 1.13 s | 1.06 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 50 | clang++ | 1.14 s / 2.27 s | 0.00 s / 0.00 s | 0.35 s / 0.16 s | 0.35 s / 0.16 s |
| 50 | g++ | 1.12 s / 2.76 s | 0.00 s / 0.00 s | 0.35 s / 0.23 s | 0.35 s / 0.18 s |
| 100 | clang++ | 2.34 s / 5.79 s | 0.01 s / 0.00 s | 0.65 s / 0.21 s | 0.66 s / 0.19 s |
| 100 | g++ | 2.35 s / 6.41 s | 0.01 s / 0.00 s | 0.66 s / 0.31 s | 0.66 s / 0.22 s |

Each cell is the median of the builds asked for, in debug (`-O0 -g`, and `cargo build`'s dev profile). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. Rust is `cargo build`, with a crate for each module and the dependencies Dazzle's have, or one crate with a `mod` for each; it links with its own `lld`. From clean deletes every `build/` and `target/` folder (Dazzle's per-user cache stays, as the C++ and Rust standard libraries stay built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.118+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `rustc`: rustc 1.99.1 (58cf8f9c3 2026-10-13)
- `dz`: commit cebc50a plus the changes of 2026-11-29
- Load average before / after: 1.52 / 7.14

## After T-0214's regression was undone (2026-11-14, clang++)

Measured again for the website, a build from clean at 100 modules took 12.0 s: T-0214 put `std`'s `#[inline]` `List` accessors in every module's header, and every module above parsed them again. A debug build now defines them once, out of line, and the build from clean is 8.18 s; 7.7 s with the project as the generator writes it since r119 was the best before (this run's program differs from the 11 November runs below: its containers say `sends`). An edit is 0.88 s at 100 modules, from 1.00 s, by keeping `std`'s C++ between builds and asking the compiler's version once. Dazzle is ahead of `make` after an edit at every size. Three builds per scenario, GNU `ld`.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 0.73 s / 0.59 s | 0.01 s / 0.00 s | 0.25 s / 0.39 s | 0.25 s / 0.39 s |
| 25 | 12777 / 8600 | clang++ | 1.66 s / 1.29 s | 0.00 s / 0.00 s | 0.35 s / 0.50 s | 0.35 s / 0.47 s |
| 50 | 25552 / 17200 | clang++ | 3.48 s / 2.58 s | 0.00 s / 0.01 s | 0.52 s / 0.69 s | 0.51 s / 0.64 s |
| 100 | 51102 / 34400 | clang++ | 8.18 s / 5.20 s | 0.01 s / 0.05 s | 0.88 s / 1.10 s | 0.86 s / 0.99 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.25 s / 0.46 s | 0.01 s / 0.00 s | 0.10 s / 0.14 s | 0.10 s / 0.14 s |
| 25 | clang++ | 0.57 s / 1.07 s | 0.00 s / 0.00 s | 0.18 s / 0.15 s | 0.18 s / 0.14 s |
| 50 | clang++ | 1.11 s / 2.33 s | 0.00 s / 0.00 s | 0.33 s / 0.16 s | 0.33 s / 0.16 s |
| 100 | clang++ | 2.26 s / 5.86 s | 0.00 s / 0.00 s | 0.63 s / 0.21 s | 0.63 s / 0.19 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.116+deb13-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit 7e45dee with T-0025's rebuild work and T-0214's regression undone
- Load average before / after: 6.40 / 6.24

## After T-0199's second fix (2026-11-11, clang++)

An instance outside `std` declares and defines only the methods the program calls: a `List<PartN>` here keeps 18 of its 36 methods, those `std` and the program call on any `List`. From clean at 100 modules: 8.99 s to 7.22 s, the C++ compiler 7.11 s to 5.64 s, and Dazzle's own phases 1.81 s to 1.51 s, as fewer instances are made. Edits are as they were. Three builds per scenario, GNU `ld`; the machine was busy when it started (load 20).

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 0.69 s / 0.59 s | 0.02 s / 0.00 s | 0.30 s / 0.39 s | 0.30 s / 0.39 s |
| 25 | 12777 / 8600 | clang++ | 1.46 s / 1.31 s | 0.03 s / 0.01 s | 0.45 s / 0.50 s | 0.45 s / 0.48 s |
| 50 | 25552 / 17200 | clang++ | 3.02 s / 2.61 s | 0.00 s / 0.01 s | 0.73 s / 0.69 s | 0.73 s / 0.64 s |
| 100 | 51102 / 34400 | clang++ | 7.22 s / 5.24 s | 0.01 s / 0.05 s | 1.00 s / 1.10 s | 0.99 s / 1.00 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.20 s / 0.48 s | 0.01 s / 0.00 s | 0.10 s / 0.19 s | 0.10 s / 0.19 s |
| 25 | clang++ | 0.40 s / 1.03 s | 0.02 s / 0.00 s | 0.17 s / 0.26 s | 0.17 s / 0.27 s |
| 50 | clang++ | 0.76 s / 2.23 s | 0.00 s / 0.00 s | 0.29 s / 0.41 s | 0.29 s / 0.41 s |
| 100 | clang++ | 1.51 s / 5.64 s | 0.00 s / 0.00 s | 0.56 s / 0.40 s | 0.56 s / 0.39 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`), as in the sections below.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit f1b8100 with T-0199's second fix
- Load average before / after: 20.57 / 9.90

## After T-0199's first fix (2026-11-11, clang++)

When more files need compiling than there are cores, a module's `.cpp` and `.inst.cpp` are compiled as one file, so the module headers they both include are parsed once. From clean at 100 modules: 13.19 s to 8.99 s, the C++ compiler 11.28 s to 7.11 s. Edits are as they were. Three builds per scenario, GNU `ld`. The machine was still busy from a test run when it started (load 17), which if anything slows the first sizes.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 0.86 s / 0.59 s | 0.02 s / 0.00 s | 0.31 s / 0.39 s | 0.31 s / 0.38 s |
| 25 | 12777 / 8600 | clang++ | 1.85 s / 1.29 s | 0.03 s / 0.00 s | 0.46 s / 0.50 s | 0.46 s / 0.48 s |
| 50 | 25552 / 17200 | clang++ | 3.83 s / 2.60 s | 0.00 s / 0.01 s | 0.66 s / 0.69 s | 0.66 s / 0.64 s |
| 100 | 51102 / 34400 | clang++ | 8.99 s / 5.22 s | 0.01 s / 0.05 s | 0.99 s / 1.10 s | 0.98 s / 0.99 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.23 s / 0.62 s | 0.02 s / 0.00 s | 0.10 s / 0.20 s | 0.10 s / 0.20 s |
| 25 | clang++ | 0.47 s / 1.35 s | 0.03 s / 0.00 s | 0.17 s / 0.28 s | 0.17 s / 0.28 s |
| 50 | clang++ | 0.91 s / 2.89 s | 0.00 s / 0.00 s | 0.29 s / 0.34 s | 0.29 s / 0.34 s |
| 100 | clang++ | 1.81 s / 7.11 s | 0.01 s / 0.00 s | 0.56 s / 0.40 s | 0.56 s / 0.39 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`), as in the sections below.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit bc83e1d with T-0199's first fix
- Load average before / after: 17.13 / 7.54

## After T-0198 (2026-11-11, clang++)

A body-only edit to a module others depend on leaves them as they were: the root module's edit is now as cheap as the leaf's. Three builds per scenario, GNU `ld`.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 1.05 s / 0.59 s | 0.02 s / 0.00 s | 0.34 s / 0.39 s | 0.34 s / 0.38 s |
| 25 | 12777 / 8600 | clang++ | 2.37 s / 1.28 s | 0.03 s / 0.00 s | 0.56 s / 0.50 s | 0.57 s / 0.47 s |
| 50 | 25552 / 17200 | clang++ | 5.10 s / 2.60 s | 0.00 s / 0.01 s | 0.72 s / 0.69 s | 0.73 s / 0.64 s |
| 100 | 51102 / 34400 | clang++ | 13.19 s / 5.24 s | 0.01 s / 0.05 s | 1.08 s / 1.10 s | 1.08 s / 1.00 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.22 s / 0.81 s | 0.02 s / 0.00 s | 0.10 s / 0.22 s | 0.10 s / 0.23 s |
| 25 | clang++ | 0.47 s / 1.88 s | 0.03 s / 0.00 s | 0.17 s / 0.38 s | 0.17 s / 0.38 s |
| 50 | clang++ | 0.92 s / 4.15 s | 0.00 s / 0.00 s | 0.30 s / 0.41 s | 0.30 s / 0.40 s |
| 100 | clang++ | 1.84 s / 11.28 s | 0.01 s / 0.00 s | 0.56 s / 0.48 s | 0.57 s / 0.47 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit 613593c with T-0198
- Load average before / after: 8.80 / 8.18

## After the incremental build (T-0191 to T-0197; 2026-11-11, clang++)

A build with nothing changed checks a stamp (T-0192); a module's instance bodies are a file of their own (T-0191); the module being edited compiles from its own header, precompiled (T-0195); and an edit finishes only the modules it can affect (T-0197). Each scenario is three builds, so an edited module's header is precompiled from the second on. No `mold` or `lld` was installed, so the link is GNU `ld`'s.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 1.10 s / 0.59 s | 0.02 s / 0.00 s | 0.34 s / 0.39 s | 0.46 s / 0.39 s |
| 25 | 12777 / 8600 | clang++ | 2.35 s / 1.29 s | 0.03 s / 0.00 s | 0.56 s / 0.50 s | 0.86 s / 0.48 s |
| 50 | 25552 / 17200 | clang++ | 5.09 s / 2.60 s | 0.00 s / 0.02 s | 0.72 s / 0.69 s | 1.32 s / 0.63 s |
| 100 | 51102 / 34400 | clang++ | 13.01 s / 5.24 s | 0.01 s / 0.05 s | 1.07 s / 1.10 s | 2.32 s / 1.00 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.23 s / 0.86 s | 0.02 s / 0.00 s | 0.10 s / 0.23 s | 0.22 s / 0.22 s |
| 25 | clang++ | 0.47 s / 1.86 s | 0.03 s / 0.00 s | 0.17 s / 0.38 s | 0.46 s / 0.38 s |
| 50 | clang++ | 0.89 s / 4.17 s | 0.00 s / 0.00 s | 0.29 s / 0.40 s | 0.88 s / 0.40 s |
| 100 | clang++ | 1.80 s / 11.15 s | 0.01 s / 0.00 s | 0.56 s / 0.48 s | 1.79 s / 0.48 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit 48f6c3a with T-0197
- Load average before / after: 5.63 / 7.72

## After T-0187 (2026-11-11, clang++)

Implementations found by their type's head, instance bodies emitted once, and the analysis not freed at exit: Dazzle's own phases now grow with the program.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 0.92 s / 0.59 s | 0.31 s / 0.00 s | 0.72 s / 0.41 s | 0.76 s / 0.39 s |
| 25 | 12777 / 8600 | clang++ | 1.99 s / 1.31 s | 0.66 s / 0.00 s | 1.18 s / 0.52 s | 1.16 s / 0.49 s |
| 50 | 25552 / 17200 | clang++ | 4.10 s / 2.65 s | 1.16 s / 0.02 s | 1.89 s / 0.71 s | 1.75 s / 0.66 s |
| 100 | 51102 / 34400 | clang++ | 9.54 s / 5.33 s | 2.14 s / 0.05 s | 3.29 s / 1.13 s | 2.92 s / 1.02 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.25 s / 0.67 s | 0.24 s / 0.06 s | 0.24 s / 0.48 s | 0.24 s / 0.50 s |
| 25 | clang++ | 0.51 s / 1.46 s | 0.50 s / 0.14 s | 0.50 s / 0.66 s | 0.51 s / 0.63 s |
| 50 | clang++ | 0.96 s / 3.10 s | 0.96 s / 0.18 s | 0.95 s / 0.90 s | 0.95 s / 0.77 s |
| 100 | clang++ | 1.90 s / 7.59 s | 1.89 s / 0.20 s | 1.88 s / 1.37 s | 1.88 s / 0.99 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit 7758a9c with T-0187
- Load average before / after: 3.44 / 5.60

## After T-0185 and T-0186 (2026-11-09, clang++)

Instance bodies out of headers, objects judged by size and time, and no link when nothing changed.

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 0.95 s / 0.59 s | 0.38 s / 0.00 s | 0.80 s / 0.40 s | 0.82 s / 0.39 s |
| 25 | 12777 / 8600 | clang++ | 2.24 s / 1.29 s | 0.93 s / 0.01 s | 1.44 s / 0.50 s | 1.41 s / 0.48 s |
| 50 | 25552 / 17200 | clang++ | 4.85 s / 2.60 s | 1.97 s / 0.02 s | 2.66 s / 0.70 s | 2.54 s / 0.64 s |
| 100 | 51102 / 34400 | clang++ | 12.22 s / 5.22 s | 4.81 s / 0.05 s | 5.96 s / 1.10 s | 5.57 s / 1.00 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.31 s / 0.62 s | 0.31 s / 0.06 s | 0.31 s / 0.46 s | 0.31 s / 0.49 s |
| 25 | clang++ | 0.75 s / 1.44 s | 0.75 s / 0.14 s | 0.75 s / 0.65 s | 0.75 s / 0.62 s |
| 50 | clang++ | 1.71 s / 3.07 s | 1.72 s / 0.18 s | 1.71 s / 0.89 s | 1.71 s / 0.76 s |
| 100 | clang++ | 4.55 s / 7.52 s | 4.49 s / 0.20 s | 4.49 s / 1.34 s | 4.47 s / 0.97 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `dz`: commit 098d45a
- Load average before / after: 2.84 / 3.60

## At T-0012 (commit 74b259a, clang++ and g++)

| Modules | Lines (Dazzle / C++) | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---|---:|---:|---:|---:|
| 10 | 5112 / 3440 | clang++ | 1.57 s / 0.59 s | 0.50 s / 0.00 s | 1.33 s / 0.40 s | 0.73 s / 0.39 s |
| 10 | 5112 / 3440 | g++ | 1.53 s / 0.67 s | 0.59 s / 0.00 s | 1.90 s / 0.73 s | 1.13 s / 0.72 s |
| 25 | 12777 / 8600 | clang++ | 6.81 s / 1.58 s | 1.34 s / 0.01 s | 3.46 s / 0.59 s | 1.64 s / 0.59 s |
| 25 | 12777 / 8600 | g++ | 5.92 s / 1.48 s | 1.16 s / 0.00 s | 3.01 s / 0.54 s | 1.43 s / 0.53 s |
| 50 | 25552 / 17200 | clang++ | 18.22 s / 2.61 s | 2.89 s / 0.02 s | 6.43 s / 0.69 s | 3.10 s / 0.64 s |
| 50 | 25552 / 17200 | g++ | 18.36 s / 2.89 s | 2.78 s / 0.02 s | 6.56 s / 0.73 s | 3.06 s / 0.70 s |
| 100 | 51102 / 34400 | clang++ | 60.01 s / 5.26 s | 8.80 s / 0.05 s | 15.16 s / 1.10 s | 8.28 s / 0.99 s |
| 100 | 51102 / 34400 | g++ | 66.75 s / 6.63 s | 8.68 s / 0.05 s | 19.55 s / 1.40 s | 9.26 s / 1.33 s |

Where Dazzle's time goes: its own phases / the C++ compiler and link.

| Modules | Compiler | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | clang++ | 0.32 s / 1.24 s | 0.32 s / 0.16 s | 0.32 s / 0.99 s | 0.32 s / 0.39 s |
| 10 | g++ | 0.32 s / 1.20 s | 0.39 s / 0.16 s | 0.45 s / 1.41 s | 0.46 s / 0.62 s |
| 25 | clang++ | 0.85 s / 5.91 s | 0.85 s / 0.45 s | 0.85 s / 2.57 s | 0.87 s / 0.72 s |
| 25 | g++ | 0.77 s / 5.11 s | 0.78 s / 0.34 s | 0.76 s / 2.20 s | 0.76 s / 0.62 s |
| 50 | clang++ | 1.75 s / 16.39 s | 1.74 s / 1.06 s | 1.73 s / 4.62 s | 1.73 s / 1.29 s |
| 50 | g++ | 1.77 s / 16.53 s | 1.74 s / 0.97 s | 1.74 s / 4.74 s | 1.74 s / 1.25 s |
| 100 | clang++ | 4.65 s / 55.24 s | 4.98 s / 3.65 s | 4.54 s / 10.49 s | 4.53 s / 3.61 s |
| 100 | g++ | 4.69 s / 59.77 s | 5.02 s / 3.52 s | 5.19 s / 13.92 s | 5.15 s / 3.95 s |

Each cell is Dazzle / C++, the median of the builds asked for, in debug (`-O0 -g`). Dazzle is `dz build`. C++ is the same program as one header and one source per module, built as `make -j` builds a plain project: each source compiled on its own when it or a header it includes is newer than its object, one per core at once, with no precompiled headers, then linked. From clean deletes both `build/` folders (Dazzle's per-user cache stays, as C++'s standard library stays built). A changed module has one function's body changed, which changes no header: the leaf is the last module, which no other calls, and the root is module 0, which every other depends on. Dazzle's own phases are everything `--timings` reports but the headers, the libraries, the C++ compiler and the link.

- CPU: AMD Ryzen 7 H 255 w/ Radeon 780M Graphics (16 threads)
- OS: Linux-6.12.115+deb13.1-amd64-x86_64-with-glibc2.41
- `clang++`: Debian clang version 19.1.7 (3+b1)
- `g++`: g++ (Debian 14.2.0-19) 14.2.0
- `dz`: commit 1490e44
- Load average before / after: 0.17 / 4.19

## Before and after the 0.2 build-time work

clang++, one build per scenario, Dazzle / C++. `f6b62d5` is before T-0102 (every build compiled all the generated C++ in one command); `f398a8b` is after T-0102 and T-0181; `1490e44` is after T-0182, T-0183 and T-0101.

| Modules | dz | from clean | nothing changed | leaf module changed | root module changed |
|---:|---|---:|---:|---:|---:|
| 10 | f6b62d5 | 9.74 s / 0.63 s | 9.66 s / 0.00 s | 9.64 s / 0.40 s | 9.65 s / 0.39 s |
| 10 | f398a8b | 1.86 s / 0.58 s | 0.59 s / 0.00 s | 1.42 s / 0.40 s | 0.82 s / 0.39 s |
| 10 | 1490e44 | 1.57 s / 0.59 s | 0.50 s / 0.00 s | 1.33 s / 0.40 s | 0.73 s / 0.39 s |
| 25 | f398a8b | 6.28 s / 1.29 s | 1.32 s / 0.00 s | 3.16 s / 0.50 s | 1.55 s / 0.48 s |
| 25 | 1490e44 | 6.81 s / 1.58 s | 1.34 s / 0.01 s | 3.46 s / 0.59 s | 1.64 s / 0.59 s |
| 50 | f398a8b | 18.64 s / 2.60 s | 3.07 s / 0.01 s | 6.63 s / 0.71 s | 3.30 s / 0.65 s |
| 50 | 1490e44 | 18.22 s / 2.61 s | 2.89 s / 0.02 s | 6.43 s / 0.69 s | 3.10 s / 0.64 s |
