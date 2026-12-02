---
id: T-0338
title: A C backend, measured against the C++ one with clang and TCC
milestone: none
status: open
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
TCC several times faster; a file per Dazzle source file, not per module, divides what an edit
recompiles by about the module's file count, whatever the language.

**The prototype, in steps:**

1. **A `dz_c` emitter beside `dz_cpp`**, from the same checked and instantiated program
   (`dz_mono`, placement), selected by `dz build --backend c`. What C++ did, it does itself:
   drops made explicit at every exit of a scope (end, `return`, `break`, `continue`, `or`
   fallbacks), copies and moves as functions, methods as functions taking `self`, unique names
   for namespaces and overloads, one struct per optional, slice and result type, function-pointer
   tables for `virtual`, closures for formatting macros as a function and a context struct,
   C11 `_Thread_local` and `<stdatomic.h>`. The runtime shim (`dz_cpp/src/runtime.rs`) and
   `std`'s native code (`dz_native`) in C. One `.c` file per Dazzle source file.
2. **A first program end to end:** `tests/bench_programs/nbody` or `astar`, the same output as
   the C++ build, then enough of `tests/run` to trust it (structs, unions, `switch`, `or`, `List`,
   `String`, `HashMap`, `format!`, drops in every exit).
3. **`roguelike_frames`**, the measurement: a clean build and a one-function edit, with clang
   `-O0 -g`, clang `-O0 -g0`, and TCC; peak memory of each compile; the C++ build beside it on the
   same day (`docs/` memory: same-day baseline, callgrind where the machine is busy). The output
   must match the C++ build's.

**Done means** the table, written into D-0145, and the prototype's limits listed (what it leaves
out, what TCC could not compile). Whether the emitter is kept is D-0145's decision.

**Where the code is**

| Piece | Where |
|---|---|
| The C++ emitter, the model for `dz_c` | `crates/dz_cpp/src/lib.rs` (about 10,700 lines), `reflect.rs` (the type table) |
| The runtime shim and `std`'s native code | `crates/dz_cpp/src/runtime.rs`; `dz_native.h`/`.cpp` emitted beside it (spec §16.4) |
| Generic instances, decided by Dazzle | `crates/dz_mono` |
| Where codegen is chosen and the compiler run | `crates/dz/src/build.rs` (`compile`), `crates/dz/src/toolchain.rs` (flags) |
| The phase timings | `dz build --timings` |
| The output contract | spec §16 |
