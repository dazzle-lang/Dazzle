---
id: T-0348
title: Each module's C is a pure function of its own inputs
milestone: none
status: done
kind: feature
area: codegen
---

**What it is.** The first of three steps to give the C build the C++ build's reuse
(`reuse.rs`, T-0197, and `shared.rs`), part of T-0342's parity; the user chose the full
redesign over a lighter port (2026-12-03). The next two are T-0349 (lower only the modules an
edit can affect) and T-0350 (compile `std` once per user).

**Why it was needed.** `dz_c` was written whole-program. It emitted what `main` reaches, one
header held every type, an instance went in its generic's module's `.inst.c` whoever called
it, a function was made `static` when no other file named it, and `parallel` jobs were
numbered across the program. So a module's C depended on every other module, and no
module's files could be kept from one build to the next.

**What was done** (2026-12-03):

- **Types per file.** Each file defines the types it names, closed over what their
  definitions name: forward `typedef`s first, then definitions in by-value order with ties
  by name, then trait tables (`Types::section`). `dz_program.h` is gone.
- **`std` whole**: every non-generic `std` function, not what `main` reaches, so `std.c`
  and `std.inst.c` depend on nothing in the program.
- **An instance lives in the first module, in a fixed order (`std`, the program's modules
  each after those it uses, the glue), whose code needs it** (`module_order`).
- **A module's own functions are external.** Every optimised build is link-time optimised,
  which makes `static` what nothing else calls: the benchmarks kept their speed (below).
- **`parallel` jobs are named after their function.**
- `build/c` loses the files of a module deleted or renamed, with their objects.

**Measured.** On the 100-module project (`tools/bench_scale.py`), a body edit to the leaf,
the root or a middle module changes that module's `.c` and no other file, and a debug
rebuild compiles one file (87 ms, from about 1.5 s). The benchmarks through g++ against the
build before (`bench_programs.py --backend c`, 7 runs): every program within noise
(astar 409 against 401 ms, expr 133 against 142, raytrace 966 against 968). The C run
corpus passes warning-clean under clang, `cl` and gcc; a project taken through files and
modules added, deleted and renamed builds and runs right at every step, debug and release.

## Where the code is

| What | Where |
|---|---|
| The C emitter, putting files together | `crates/dz_c/src/lib.rs` (`emit`, `module_order`, `split_helpers`) |
| Types per file | `crates/dz_c/src/types.rs` (`define`, `Types::section`) |
| Trait and `virtual` tables' types | `crates/dz_c/src/dyns.rs`, `crates/dz_c/src/poly.rs` |
| `parallel` jobs | `crates/dz_c/src/lower.rs` (`parallel`) |
| Stale files taken away | `crates/dz/src/cbuild.rs` (`build`) |
