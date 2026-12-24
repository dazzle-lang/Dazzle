---
id: T-1060
title: Cranelift backend: a whole program on Windows x64, from dz to an executable
milestone: none
status: done
kind: feature
area: codegen
---

The first stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md): `dz run --backend
cranelift` on Windows x64, for a program that calls no C library.

**Done.** A new crate, `dz_clif`, reads the pieces `dz_c` lowers a program to (D-0220, open),
compiles what `main` reaches with Cranelift 0.125.4 and writes one object, which the TCC shipped
with `dz` links with the runtime. No compiler is run on the program and none need be installed. It is
a feature of the crate `dz`, off by default (D-0221, open), and no C the other backend writes
changes: `dz_c` gained accessors alone, and `dz c` writes the same bytes before and after for all 307
programs of `tests/run` and `tests/bench_programs` (2133 files).

- **All of the language is in**, since the pieces are the program: structs, unions, arrays, slices,
  drops, regions, generics, trait objects, closures, threads, `parallel`, statics, `#[thread_local]`,
  reflection, checks and panics with their stacks, and a program with no console.
- **What it cannot build it refuses by name**, and says the function it is in: anything of a C
  library, a library, a profiled build, the web, and any system but Windows on x86-64.
- **Struct by value** as Windows' C has it (`abi.rs`), since the runtime is compiled by TCC.
- **A stack overflow** is reported as in C (T-0393): frames are touched a page at a time, and each
  function has its `.pdata`, without which Windows never got to the runtime's handler.

## Tests

`crates/dz/tests/cranelift.rs`, with the feature: every program of `tests/run` builds and prints its
`expected.txt`, or is refused and listed in `REFUSED`. Of 288, 261 build and 27 are
refused, each of which imports a C or C++ header. Compared by hand with the C backend's build, exit code,
output and standard error: the same 261 in a debug build, and in a release build too, as do the
19 programs of `tests/bench_programs` (the times three of them print apart).

`tools/fuzz_mix.py --on=tcc,clif` runs the random programs of T-0984 on both backends. 300 programs
(seeds 5000 to 5299), 3126 functions, a debug and a release build each: the same as TCC's in 297. The
other three (5016, 5198, 5243) crash through TCC too: T-1068.

## What it measures

In ms, the least of five builds and of three runs, on Windows 11 with other work running on the
machine, so a row's difference of a tenth says little. "Build" is `dz build` with no `build/`, "edit"
the same after a change to `main`; the front end is in both, and is most of what is left.

| Program | | TCC, debug | clang, debug | Cranelift, debug | Cranelift, release | clang, release |
|---|---|---|---|---|---|---|
| `features` | build | 433 | 620 | 216 | 243 | 758 |
|  | edit | 303 | 517 | 243 | 233 | 498 |
|  | run | 42 | 45 | 10 | 31 | 38 |
| `roguelike_sim` | build | 1473 | 2230 | 1468 | 1374 | 14241 |
|  | edit | 1377 | 1632 | 1371 | 1246 | 3331 |
|  | run | 28095 | 20239 | 16884 | 7646 | 1324 |
| `json` | build | 434 | 841 | 323 | 306 | 1897 |
|  | edit | 511 | 708 | 385 | 315 | 990 |
|  | run | 2558 | 1644 | 1238 | 786 | 271 |
| `raytrace` | build | 452 | 741 | 302 | 305 | 1136 |
|  | edit | 372 | 552 | 314 | 331 | 741 |
|  | run | 21299 | 5731 | 5661 | 3293 | 800 |
| `astar` | build | 440 | 1564 | 490 | 385 | 1706 |
|  | edit | 462 | 1478 | 447 | 444 | 1171 |
|  | run | 6006 | 4979 | 5334 | 2261 | 789 |

- **A debug build** took 0.5 to 1.1 of TCC's time and 0.3 to 0.85 of clang's, and its program ran in
  0.25 to 0.9 of the time TCC's did. Against clang's debug build it ran faster in `roguelike_sim` and
  `json`, the same in `raytrace` and 7% slower in `astar`. In release it runs three to six times
  slower than clang's.
- **Where it goes**, `roguelike_sim` (1278 ms): the front end 853, lowering to C's text 239, Cranelift 147,
  the link 37. TCC's compile of the same C took 138, and putting the files together and stamping them the
  rest. What Cranelift itself can still save there is little; an edit that lowers only its module
  (T-1062) is what would.
- `features` alone runs too short to compare.

## Not done

- Everything in the plan's later stages: C libraries, reuse of what an edit did not change, debug
  information, other systems, a JIT.
- `dz test` and `dz bench` with it: they say it is for `dz build` and `dz run`.
- Types aligned past 16 bytes come only from C headers today, so the code for them is not reached by
  any test.
- CI does not build the feature.

**Where the code is**

| What | Where |
|---|---|
| The C the pieces are written in, read | `crates/dz_clif/src/token.rs`, `pp.rs` (macros), `read.rs` (declarations, expressions, statements) |
| What was read | `ast.rs`, `types.rs`; `program.rs` finds a name's piece when it is first asked for |
| Constants and initialisers | `data.rs` |
| The calling convention | `abi.rs` |
| Statements and expressions to Cranelift's form | `lower.rs` |
| Which functions and data, the threads that compile, the object | `emit.rs` |
| What the runtime has for it | `rt.c` |
| The build, the runtime's objects, the link | `crates/dz/src/clif.rs` |

`DZ_CLIF_DUMP=1` prints each function in Cranelift's form, and `DZ_CLIF_FLAGS="opt_level=speed"` sets
Cranelift's flags for one build.
