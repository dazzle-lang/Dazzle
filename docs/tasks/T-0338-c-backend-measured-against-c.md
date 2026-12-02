---
id: T-0338
title: A C backend, measured against the C++ one with clang and TCC
milestone: none
status: done
kind: feature
area: codegen
---

The measurement [D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md) waits on: what
compiling to C instead of C++ does to build time and memory, with clang and with a fast C
compiler (TCC), on a real program. Compiler work: the language does not change, apart from
`import cpp` of C++ headers, which the prototype leaves out.

**What is known (2026-12-01/02, `roguelike_frames`, debug build, 3 cores).** One function edited
in the game module builds in 1.09 s: 0.31 s Dazzle's front end, 0.75 s clang recompiling the
whole module, 0.03 s the link. The module is one C++ file of 2.4 MB for ~4,200 lines of Dazzle.
In clang (`-ftime-trace` and variants of `dz`'s own command): code generation ~63% (debug info
~30% of the whole), the C++ front end ~37%, template instantiation ~8%, the `#line` directives
~4% (60% of the file's size). 919 of the 2,204 functions LLVM generates are instantiations of the
runtime's small templates (optionals, slices, results), each a real function at `-O0`. `std.h`
is already a precompiled header. Estimate, not measured: C through clang ~25–35% faster; through
TCC several times faster. A file per Dazzle source file rather than per module would shrink
what an edit recompiles whatever the language; that is
[T-0339](T-0339-module-code-compiled-file-per-dazzle.md), kept out of this prototype so its
numbers measure the language alone.

**Step 0, measured 2026-12-02** (clang 19.1.7, gcc for reference, TinyCC `mob@79ba9908` of
2026-11-28 built into `~/.local/tinycc`; one core, `taskset`, idle machine, fastest of 3–5 runs;
peak memory from `wait4`).

`rogue.cpp`, the file a one-function edit recompiles (854 KB, 11,200 lines), with `dz`'s flags:

| clang++ | wall | peak |
|---|---|---|
| `-O0 -g`, as `dz` builds it | 0.60 s | 161 MB |
| `-O0 -g0` | 0.44 s | 133 MB |
| `-g`, `#line` removed | 0.58 s | 160 MB |
| front end only (`-fsyntax-only`) | 0.25 s | 111 MB |
| of which the precompiled `std.h` and `rogue.h` | 0.07 s | 101 MB |

So the C++ front end is 41% and code generation 59%, debug info 28% of the whole.
`rogue.inst.cpp` (1.1 MB) is the same within 5%. Of the object's 891 functions, 449 are the
runtime's templates or lambdas, but they are small: most of the code bytes are the module's
own functions.

The sqlite amalgamation (`sqlite3.c`, 9 MB, 2,529 functions), as C:

| compiler | wall | peak |
|---|---|---|
| clang `-O0 -g` | 1.31 s | 305 MB |
| clang `-O0 -g0` | 0.80 s | 188 MB |
| clang `-fsyntax-only` | 0.34 s | 123 MB |
| gcc `-O0 -g` | 2.11 s | 290 MB |
| TCC `-gdwarf` | 0.058 s | 15 MB |
| TCC, no debug info | 0.047 s | 12 MB |

TCC's plain `-g` writes stabs; `-gdwarf` writes DWARF for 5% more time. TCC compiles C 23
times faster than clang `-O0 -g` here, with a twentieth of the memory.

How fast that code runs: sqlite's shell, built from `shell.c` and `sqlite3.c`, running a
CPU-bound script (300,000 rows inserted, indexed, grouped and joined, in memory; the same
output from all three):

| built by | run time |
|---|---|
| clang `-O2` | 0.19 s |
| clang `-O0 -g` | 0.49 s |
| TCC `-gdwarf` | 0.50 s |

So a TCC build runs as fast as today's debug build.

**What step 0 says.**
- **Through clang, C gains little.** The C front end is 26% of sqlite's build, against 41% for
  the C++ front end on `rogue.cpp`, and code generation stays. If the same holds for Dazzle's
  output, C through clang is about 20% faster, perhaps 30% if writing the runtime's helpers
  out where they are used makes code generation cheaper. That is no more than dropping debug
  info from the C++ build saves.
- **Through TCC, the gain is large.** At sqlite's ratio, `rogue.cpp` as C would compile in
  about 0.03 s instead of 0.60 s. A one-function edit would go from 1.09 s to about 0.35 s,
  most of it then Dazzle's own front end (0.31 s), which would be the next thing to make faster.
- So the prototype is worth building, for TCC. Clang's C row is a comparison, not the goal.
  The estimate for TCC is an extrapolation from sqlite, and the prototype's table is what
  replaces it.

**How big this is.** `dz_cpp` took months to build, and C++ does much of its work for it:
- drops are destructors (`impl Drop` becomes `~T()`), so C++ runs them at every scope exit and
  at the end of each full expression;
- moves are move constructors that reset their source (`move_members`);
- the runtime is mostly templates (`Opt`, `Res`, `Slice`, `Tuple`, `Addr`, `Kept`, `NoDrop`);
- 16 places write a lambda called where it stands, and `format!` and `parallel_for` use
  closures.

The prototype is several sessions of work. Step 0 is there to say first whether it is worth it.

**The plan, in steps (planned 2026-12-02 with the user):**

0. **The upper bound, before any emitter (about an hour). Done 2026-12-02, results above.**
   - On `roguelike_frames`' `rogue.cpp`: clang++ with `-fsyntax-only`, with `-g0`, and with
     `dz`'s full flags, to split the 0.75 s into front end, debug info and code generation.
   - A large real C file (the sqlite amalgamation) through clang `-O0 -g` and through TCC on
     the same machine, for TCC's speed ratio here.

   Even with a free front end, C through clang saves at most the ~37% the C++ front end costs,
   so the case for C rests mostly on TCC. If these numbers make TCC's gain small too, stop and
   write them into D-0145 instead.
1. **`dz_c`, a fork of `dz_cpp`**, from the same checked and instantiated program (`dz_mono`,
   placement), chosen by `dz build --backend c`. A fork, not an abstraction shared with
   `dz_cpp`: if D-0145 picks C alone, the fork is the backend and `dz_cpp` goes; if it keeps
   both, what they share is factored out once it is known. What C++ did, it does itself, in
   order of size:
   - **Drops.** The emitter keeps a stack of scopes. At every exit (the end of a block,
     `return`, `break`, `continue`, an `or` fallback that leaves) it drops the live locals up
     to the target, innermost first. A moved-from value is reset (spec §6.4), so drops run
     unconditionally and no drop flags are needed. Every owning temporary gets a name and is
     dropped at the end of its statement.
   - **One struct per optional, result, slice, tuple and array type**, collected by walking the
     types the bodies use, since `dz_mono` lists only Dazzle's generics. Their operations are
     written out where they are used, not as helper functions. 919 of the 2,204 functions
     LLVM generates today are such helpers, and a `static inline` C function is still
     generated at `-O0` once it is called, so this choice moves the measurement.
   - **Standard C11, no GNU extensions** (decided with the user 2026-12-02), so the output
     compiles on MSVC too and M21 needs no rewrite. Where `dz_cpp` calls a lambda where it
     stands, `dz_c` lifts the work into statements before the expression, into the named
     temporaries the drops need anyway. The care is in what may not run: the right side of
     `and`/`or` and the branches of a conditional are lifted inside an `if`, never ahead of the
     test. `format!` and `parallel_for` closures become a function and a context struct.
   - **The rest:** copies and moves as functions; methods, constructors and operators as
     functions taking `self`; references as pointers; namespaces as name prefixes;
     `virtual` as tables of function pointers.
   - **The runtime shim** (`dz_cpp/src/runtime.rs`) and `std`'s native code (`dz_native`) in C.
   - **The C++ build's file layout**: a module's file and its instances file, so that the two
     backends compile like for like.

   Threads, atomics and `_Thread_local` only if a test on the way to `roguelike_frames` needs
   them; the game module uses none.

   **The lowering is data, then printed.** What a body's drops, named temporaries and the list
   of types come to is worked out into a structure first, and the C text is printed from it,
   rather than decided while writing strings as `dz_cpp` does. A later Cranelift backend or an
   interpreter (D-0145) needs exactly that structure, so building it now keeps them possible
   at little cost. It stays shaped like the source (blocks, loops, `if`), not a graph of basic
   blocks, so the C it prints reads like the program and steps well in a debugger.
2. **Programs in order of size:** `tests/bench_programs/nbody` first, with the same output as
   the C++ build. **As soon as it compiles, time TCC and clang on its C** against clang++ on its
   C++: the 23× of step 0 is sqlite's, and Dazzle's output (many small functions, structs
   passed by value) may differ, so this is the first check that the extrapolation holds. Then the `tests/run` programs covering what `roguelike_frames` uses
   (structs, unions, `switch`, `or`, `List`, `String`, `HashMap`, `format!`, drops at every
   exit), then `astar`. `tests/run` takes the backend as a parameter, with a list of the
   programs expected to pass under C.
3. **`roguelike_frames`, the measurement:** a clean build and a one-function edit, with:
   - the C++ build through clang (the baseline);
   - C through clang `-O0 -g`, and through clang `-O0 -g0`;
   - C through TCC.

   For each: wall time per phase (`--timings`), peak memory of each compile (from `wait4`;
   this machine has no `/usr/bin/time`), and callgrind counts, since the machine is often
   busy, all on the same day. The output must match the C++ build's.

   **How fast each build runs is not a criterion** (the user, 2026-12-02): a TCC build is for
   development and release builds are C through clang (D-0145). Run `roguelike_frames` built by TCC
   only to check that its output matches.

**Step 2 begun: `nbody` builds, measured 2026-12-02.** `dz build --backend c [--cc clang|tcc|gcc]`
builds `tests/bench_programs/nbody` and it prints the C++ build's checksum under clang, gcc
and TCC (200×5, 500×10 and the default 4000×60). Clean builds, seven each, median, same
machine and TCC as step 0:

| build | whole build | compile | link | peak |
|---|---|---|---|---|
| C++, clang++, `std` already in the user cache | 222 ms | 104 ms | 29 ms | 110 MB |
| C++, clang++, empty cache | 792 ms | 528 ms | 29 ms | 145 MB |
| C, clang `-O0 -g` | 159 ms | 66 ms | 30 ms | 103 MB |
| C, TCC `-gdwarf` | 71 ms | 5.8 ms | 2.5 ms | 55 MB |

The comparison favours C++: its "clean" build compiles only `nbody.cpp`, from the
precompiled `std.h`, while `program.c` holds every `std` function the program reaches and is
compiled whole each time. Even so, TCC compiles 18× faster than the cached C++ build (91× than
the cold one), so the extrapolation from sqlite holds on Dazzle's output. Under TCC the
analysis (~55 ms) is now most of the build. gcc and clang `-Wall -Wextra` report only unused
parameters.

**Step 2 done (2026-12-02).** `astar` and `roguelike_frames` print the C++ build's output
under clang, gcc and TCC (`roguelike_frames`: `12 1`, `2000 1`, `2000 4` and the default run,
checksum 87870088), and valgrind finds nothing in either. `tests/run` runs 51 programs under C
(`C_BACKEND_PROGRAMS`), and passes under all three compilers. The C build is laid out as the
C++ one now, so the two compile like for like: `<module>.c` holds every function the module
declares, reached or not (`request_modules`), `<module>.inst.c` the generic instances its
bodies reach, `dz_glue.c` what is made per type with the statics and `main`, and
`dz_program.h` the types and every prototype, sorted, so an edit to one body changes only
its module's file. String literals are named by a hash of their text for the same reason.

**Step 3, measured 2026-12-02** (clang 19.1.7, TCC as step 0; release `dz`, 3 cores, load
about 1, seven builds of each, median; the edit changes one string in one function of the
game module, a new text each time so no object is reused; peak is the largest process,
`dz`'s own ~103 MB included). `roguelike_frames`, whole build:

| build | clean | of it compiling | one-function edit | of it compiling | link | peak |
|---|---|---|---|---|---|---|
| C++, clang++ `-O0 -g` (`std` cached) | 983 ms | 679 ms | 883 ms | 607 ms | 31 ms | 165 MB |
| C, clang `-O0 -g` | 523 ms | 243 ms | 511 ms | 234 ms | 33 ms | 124 MB |
| C, clang `-O0 -g0` | 446 ms | 169 ms | 441 ms | 164 ms | 32 ms | 110 MB |
| C, TCC `-gdwarf` | 263 ms | 13 ms | 263 ms | 14 ms | 5 ms | 103 MB |

The file the edit recompiles, alone, on one core (`rogue.cpp` 1,169 KB against `rogue.c`
561 KB, the same 249 functions of the module; C++'s object also holds the constructor and
lambda instances it makes of them, 517 symbols):

| compile | wall | peak | instructions (callgrind) |
|---|---|---|---|
| clang++ `-O0 -g` | 609 ms | 161 MB | 4.76 G |
| clang `-O0 -g` | 233 ms | 123 MB | 1.95 G |
| clang `-O0 -g0` | 163 ms | 110 MB | 1.26 G |
| TCC `-gdwarf` | 12 ms | 13 MB | 0.11 G |

**What step 3 says.**
- **Through clang, C compiles the module 2.6 times faster than C++** (2.4× fewer
  instructions), which is more than step 0 estimated (20–30%): Dazzle's C is half the text of
  its C++, with no templates to instantiate. A one-function edit goes from 883 ms to 511 ms.
- **Through TCC, it compiles 50 times faster than C++ and 19 times faster than C through
  clang**, in 13 MB. A one-function edit takes 263 ms, of which the compile and link are 19 ms;
  the remaining 245 ms are Dazzle's own front end (ownership 66, placement 40, type check 38,
  emitting C 38, instantiation 23, parsing 14). That is the next thing to make faster.
- **The build's peak is now `dz` itself** (~103 MB) under TCC and nearly so under clang.
- `roguelike_frames` built by TCC plays: its run gives the same checksums, and its speed is
  not measured, by the user's direction above.

**Debugging.** gdb reads both C builds by Dazzle line: breakpoints at `ai.dz:173`, a backtrace
of Dazzle functions, arguments, locals, structs, unions and stepping line by line. Under TCC,
`dz` now passes `-gdwarf` to the link as well as the compiles, since TCC's linker otherwise
drops the objects' DWARF. One gap: TCC resolves a relative `#line` path against the C file's
folder (`build/c/../game/src/ai.dz`), so gdb shows the lines but not their text until told
where the sources are (`directory`); writing `#line` paths absolute under TCC would remove it.

**The prototype's limits** (2026-12-02; `tests/run` under C: 51 pass, 61 refused, 9 wrong, 8
do not compile):
- **Refused**, the build stopping with the list: a `for` over a type's own `Iterate`
  (11 programs); a `Nullable` handle in `or` or `if let` (10); `dyn_sizeof`, `dyn_alignof`;
  atomics, mutexes, `parallel { }`, `sleep_nanos`, the clocks (`monotonic_nanos`,
  `unix_nanos`); `Rc`'s counts; `defer`; `typeof` and packs; `CStr` and `RawCStr` to `str`; a
  default argument that is not a literal; a C header's constants; `Enum::variants` and
  `name`; `dir_open` and `dir_next`.
- **Compile errors in C**, all in functions emitted only since modules are emitted whole: a
  `&str` or another view behind a reference passed as a pointer (`const_str`, `hashmap`,
  `views_in_containers`, `no_heap`), a tuple behind a pointer (`roguelike_sim`); and a C
  header's include path not passed to the C compiler (`cinterop_header`, `shared_types`).
  `thread_statics` needs its C++ worker.
- **Different output, by choices the spec leaves open**, where the C++ build's comes from
  C++: C++ drops a moved-from temporary and prints its `drop 0` (`discarded_move`,
  `optionals`, `generic_methods`, `default_bodies`); T-0263's opening assignment in a
  constructor (`field_init`); a moved-from value's constant defaults reset (D-0116), where C
  zeroes it.
- **Different output that is wrong**: the stale-`Error` check of T-0053 (`error_ring`) and the
  kill check of a tie (`tie_guard`) are not made; `branch_temporaries` and `relocate` give
  wrong values.
- `error(...)` reads no format spec (`{:x}` is written as `{}`); `parallel for` runs its
  passes in order on one thread; a `#[thread_local]` static is an ordinary global; the file
  natives are POSIX's, and Windows is not tried; TCC warns once about a function every path
  of which returns through a `switch`, as it ignores `noreturn` there.

**TCC.** Debian's package is a git snapshot from August 2020, so use TinyCC's development
branch instead: `git clone https://repo.or.cz/tinycc.git`, then `./configure
--prefix=$HOME/.local/tinycc && make && make install`. Step 0 used `mob@79ba9908`, which builds
`stdatomic` into its `libtcc1.a` and writes DWARF with `-gdwarf`. Note the commit in the table.

**Done means** step 0's numbers and the table, written into D-0145, and the prototype's limits
listed (what it leaves out, what TCC could not compile, where a debugger cannot read TCC's output). Whether the
emitter is kept is D-0145's decision.

**Where the code is**

| Piece | Where |
|---|---|
| The C emitter | `crates/dz_c`: `lib.rs` (what is emitted: `request_modules` and what is reached from `main`; naming; `emit`'s file layout; `static_order`), `lower.rs` (a body into `ir.rs`'s statements: drops, temporaries, calls, `for`, argument order in `args_in_order`, builtins in `builtin`), `types.rs` (a struct per type), `glue.rs` (drops, copies, defaults, statics, constants, an enum's `from_value`), `dyns.rs` (trait objects), `num.rs` (number methods), `runtime.rs` (`dz_rt.h`/`.c`: panics, `error(...)`'s ring, UTF-8, float text, the file natives, and `native_proto`, the list of natives written) |
| `--backend c`, the C compiler run | `crates/dz/src/cbuild.rs` (a file per object, kept when its text, the headers and the command are unchanged); `--backend`, `--cc` parsed in `crates/dz/src/main.rs`; `DZ_CFLAGS` adds flags |
| The programs expected to pass under C | `C_BACKEND_PROGRAMS` and `c_backend_programs_produce_their_expected_output` in `crates/dz/tests/run.rs`; `DZ_CC` picks the C compiler |
| The C++ emitter, the model for `dz_c` | `crates/dz_cpp/src/lib.rs` (about 10,700 lines), `reflect.rs` (the type table) |
| Where C++ runs drops and moves | `struct_bodies` (`impl Drop` as `~T()`), `move_members`, `moved_out`, `skips_drop`, `moved_out_locals` in `lib.rs` |
| Lambdas called where they stand | `immediately_invoked`, `or_in_place`, `keep_owners` in `lib.rs` |
| The runtime's templates | `runtime.rs`: `Opt`, `OptStore`, `Res`, `Slice`, `Tuple`, `Array`, `Addr`, `Kept`, `NoDrop` |
| The runtime shim and `std`'s native code | `crates/dz_cpp/src/runtime.rs`; `dz_native.h`/`.cpp` emitted beside it (spec §16.4) |
| Generic instances, decided by Dazzle | `crates/dz_mono` |
| Where codegen is chosen and the compiler run | `crates/dz/src/build.rs` (`compile`), `crates/dz/src/toolchain.rs` (flags) |
| The phase timings | `dz build --timings` |
| The output contract | spec §16 |
