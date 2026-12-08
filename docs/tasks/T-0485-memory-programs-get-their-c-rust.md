---
id: T-0485
title: The memory programs get their C++ and Rust halves
milestone: M22
status: done
kind: feature
area: bench
---

`frame_systems`, `frame_temps`, `load_once`, `parse_then_build` and `short_threads` were
written in Dazzle alone, to measure where regions keep their memory (T-0471, T-0476), so
`tools/bench_programs.py`, which takes a program once it has a `main.cpp`, left them out of
the comparison with C++ and Rust and out of the website's versions chart and tables. The
user asked for them there, beside C++ and Rust, and measured with 0.4 as well
(2026-12-08).

Each now has a `main.cpp` and a `rust/` crate, written as anyone writes those programs: a
fresh `std::vector` or `Vec` where the Dazzle half builds a fresh list, no arena of their
own, and nothing pre-sized that the Dazzle half grows from empty (the suite's rule:
nothing hand-tuned that the Dazzle side lacks). All four builds (Dazzle, clang++, g++,
Rust) print the same output on the quick and the full input. `parse_then_build` and
`short_threads` got a `quick_args.txt`, which the compiler's test of the pairs reads, and
`short_threads` a `cxx_flags.txt` of `-pthread`, as `nbody` has.

What they show at first measure (an agent's runs, not a recorded one): `frame_temps`' C++
half takes about 5 times Dazzle's and Rust's time, 715,000 page faults against 2,000,
since glibc gives each frame's 4 MiB arrays back to the system and a `std::vector` cannot
grow in place; kept outside the loop, it takes Dazzle's time. `frame_systems`' Rust half
takes about half the time of the other three, its hash map and sort faster than
`std::unordered_map`, `std::sort` and Dazzle's on this mix; not profiled yet.

## Where the code is

| What | Where |
|---|---|
| The halves | `tests/bench_programs/<program>/main.cpp` and `rust/` |
| What takes a program into the comparison | `tools/bench_programs.py` (a `main.cpp` beside `src/`) |
| The test that holds each pair to one checksum | `crates/dz/tests/run.rs`, `whole_program_benchmarks_agree_with_their_cpp_halves` |
| The suite's rules and its programs | `tests/bench_programs/README.md` |
