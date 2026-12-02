---
id: T-0341
title: The C backend builds every program the C++ one does
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** [T-0338](T-0338-c-backend-measured-against-c.md)'s prototype, `crates/dz_c`
(`dz build --backend c --cc clang|gcc|tcc`), compiles Dazzle to C11 and builds `nbody`, `astar`
and `roguelike_frames` with the C++ build's output. It refuses part of the language and gets
some programs wrong. This task makes it build everything `dz_cpp` builds: every `tests/run`
program, every example, `dz test` and `dz bench`, with the same output.

**Why it matters.** The user's direction of 2026-12-02 ([D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md)):
development builds through TCC, release builds C through clang. A one-function edit of
`roguelike_frames` takes 263 ms through TCC and 511 ms through clang, against 883 ms through
C++ today, and TCC compiles in a twelfth of clang++'s memory. None of it is usable until C
builds what a user writes.

**Where it stands (2026-12-02).** `tests/run` through TCC: 72 of 129 print their
`expected.txt` (`C_BACKEND_PROGRAMS`), against 51 when this task was opened, and the run test
builds and runs all 72 in 2.5 s through TCC, 3.9 s through clang. Done since T-0338: a `for`
over an `Iterate` in every shape (a tuple taken apart, `indexed()`, a consuming loop over an
array, a range held in a variable), with a pass's bindings dropped on `break` and `continue`;
`or` and `if let` on a `Nullable` handle, its guard dropped where the `if let` ends; `Rc`'s
counts, the clocks and the atomics (C11's `<stdatomic.h>`, which TCC, GCC and Clang share);
`dyn_sizeof`/`dyn_alignof` of a trait object, from its table; `let x: T` running `T()`; a
constructor's early `return`, which now drops what it holds; an `if let` binding that owns
its value dropping it, and one on a place referring into the place, not a copy; `+=` through
a reference field; `null` of a handle; `T` into `T?` where `T` is itself optional.

**What it would take.** What is left, in order of how many programs each blocks (the
refusals as `dz build --backend c` lists them):
- threads: `parallel { … }` (7), mutexes, `spawn`'s natives, `#[thread_local]` statics as
  `_Thread_local`; then the `Rc` counts and atomics go atomic in a program that runs anything
  at once, as the C++ shim's do;
- reflection, `typeof` (6), and packs (5);
- virtual methods: a base's methods are refused, and with them the size of a struct with
  `virtual` methods (5);
- `CStr` to `str` (4), non-literal default arguments (4), a call leaving an argument to its
  default (3), `defer` (3), `uniform` on numbers, `dz_type_row`, `Enum::variants` and
  `name`, `#line`/`#module`/`#expr_text`, a method used as a value, a C header's constants,
  the directory natives, `process_env`/`process_exit`, `text_parse_f64`;
- the C compile errors: `roguelike_sim`, `shared_types`, `thread_statics`, a C header's
  include path (`cinterop_header`), and `atomics`, which includes a C++ header (D-0145's
  question);
- the wrong outputs: a moved-from value's drop, which C skips and C++ runs at the value's
  defaults (`optionals`, `default_bodies`, `discarded_move`, `field_init`), `branch_temporaries`,
  `relocate`, `generic_methods`, `error_ring`, and the run-time checks C++ makes that C does
  not yet (T-0053's stale `Error`, a tie's kill check: `tie_guard`);
- Windows: the file natives and clocks are POSIX's, and MSVC compiles C too (M21's driver).

Measure with a script that runs `dz run --backend c --cc tcc` on every `tests/run` program and
sorts the outcomes; `C_BACKEND_PROGRAMS` takes each one that passes.

The run tests then run under both backends (`C_BACKEND_PROGRAMS` becomes every program but
those whose output is a C++ artifact the spec leaves open, listed with the reason), and CI
runs them through TCC as well as clang and gcc.

**The user's calls, not this task's:** which backend `dz build` uses by default, and what
happens to `import cpp` of C++ headers (D-0145's options 1 and 2). Both wait for this task to
be done or nearly.

## Where the code is

| Piece | Where |
|---|---|
| The emitter | `crates/dz_c`: `lib.rs`, `lower.rs`, `glue.rs`, `types.rs`, `dyns.rs`, `num.rs`, `runtime.rs` (T-0338's table has what each holds) |
| The build | `crates/dz/src/cbuild.rs` |
| What passes today | `C_BACKEND_PROGRAMS` in `crates/dz/tests/run.rs` |
| The model for each missing piece | `crates/dz_cpp/src/lib.rs` and `runtime.rs`; `std`'s natives in `dz_native.cpp`, emitted beside the C++ |
