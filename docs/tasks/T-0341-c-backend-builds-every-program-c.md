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

**What it would take.** T-0338's "The prototype's limits" is the list, as of 2026-12-02
(`tests/run` under C: 51 pass, 61 refused, 9 wrong, 8 do not compile). In order of how many
programs each blocks:
- what it refuses: a `for` over a type's own `Iterate`, a `Nullable` handle in `or` and
  `if let`, `dyn_sizeof`/`dyn_alignof`, threads (atomics, mutexes, the pool of workers behind
  `parallel`, `#[thread_local]` statics as `_Thread_local`), the clocks, `Rc`'s counts,
  `defer`, reflection and packs, `CStr` to `str`, non-literal default arguments, a C
  header's constants, `Enum::variants` and `name`, the directory natives;
- the C compile errors: a view behind a reference, a tuple behind a pointer, a C header's
  include path;
- the wrong outputs that are bugs (`branch_temporaries`, `relocate`), and the run-time checks
  C++ makes that C does not yet (T-0053's stale `Error`, a tie's kill check);
- Windows: the file natives are POSIX's, and MSVC compiles C too (M21's driver).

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

Until the branch `c-backend` lands on `master` (right after `v0.3.0` is tagged), the code
is on that branch.
