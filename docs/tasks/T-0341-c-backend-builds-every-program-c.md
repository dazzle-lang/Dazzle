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

**Where it stands (2026-12-02).** `tests/run` through TCC: 97 of 129 print their
`expected.txt` (`C_BACKEND_PROGRAMS`), against 51 when this task was opened; the run test
passes through TCC, clang and gcc, about 12 s each, 9.5 of them `roguelike_sim`'s own run
(as long under C++). Done since T-0338: a `for`
over an `Iterate` in every shape (a tuple taken apart, `indexed()`, a consuming loop over an
array, a range held in a variable), with a pass's bindings dropped on `break` and `continue`;
`or` and `if let` on a `Nullable` handle, its guard dropped where the `if let` ends; `Rc`'s
counts, the clocks and the atomics (C11's `<stdatomic.h>`, which TCC, GCC and Clang share);
`dyn_sizeof`/`dyn_alignof` of a trait object, from its table; `let x: T` running `T()`; a
constructor's early `return`, which now drops what it holds; an `if let` binding that owns
its value dropping it, and one on a place referring into the place, not a copy; `+=` through
a reference field; `null` of a handle; `T` into `T?` where `T` is itself optional. Then:
any default argument (one that is not a literal is a function of its own, computed as the
callee's body would), a trait's defaults where the implementation writes none, an argument
left to its default before one passed by name; `defer`, run with the scope's drops at every
exit; `#line`, `#column`, `#file`, `#function`, `#module`, `#expr_text`, and the function in a
`SourceLocation`; `{:x}`, `{:.N}`, `{:N}` and `{:0N}` in `error(...)`'s message; `CStr` to
`str`; a slice literal; the directory natives, `path_modified_nanos`, `text_parse_f64`,
`process_env`, `process_exit` and the memory tracker's lock; a `switch` with a `const` among
its cases (a chain of comparisons: C's `case` takes literals only), and a `break` inside a
C `switch` that leaves the loop; `let (a, b) = list[i]`, through the reference. Then
`virtual` methods: a polymorphic struct carries a pointer to its type's table, a call
through a reference or pointer reads its slot, a polymorphic value is dropped as the type it
was made as, `dyn_sizeof` reads the table, `Base::m(self)` calls the base's own body, and
`Rc<Derived>` converts to `Rc<Base>` (and `Weak`, `Box`). A derived struct's drop now runs
each base's `drop` after its own, as C++'s destructors do. The project's include directories,
defines and C libraries reach the C build, as they do the C++ one. Then a C header's struct
is the header's own type, by its own name (`Vector2`, a typedef, or `struct Thing`, a tag:
the importer now records which), so it passes to the library by pointer or by value; a
header's constants by their own names; a header struct's array member, its fields a literal
leaves out (zero, as C makes them); a C parameter's own spelling (`char *` for a `^mut i8`);
a `printf`-like function's text behind a `"%s"`; and `uniform` on every number, as the C++
shim computes it bit for bit. Of the examples, `box2d`, `breakout`, `miniaudio`,
`ownership`, `raylib`, `rgfw`, `roguelike`, `sokol` and `stb` build through TCC (`ownership`,
the one that prints, prints what C++ prints); `ecs` needs threads and packs, `sdl3` ImGui,
which is C++.

**What it would take.** What is left, in order of how many programs each blocks (the
refusals as `dz build --backend c` lists them):
- threads: `parallel { … }` (7), mutexes, `spawn`'s natives, `#[thread_local]` statics as
  `_Thread_local`; then the `Rc` counts and atomics go atomic in a program that runs anything
  at once, as the C++ shim's do;
- reflection, `typeof` (6), and packs (5);
- every program warns about unused parameters under `-Wall -Wextra`, where the C++ output
  marks them unused; and `cinterop`'s C (refused for its `typeof`, but written) draws one
  warning about a pointer's signedness, where a macro
  renames the function (`mini_shout`) and the parameter's C spelling is not found;
- `dz_type_row`, `Enum::variants` and `name`, a method used as a value, a `for` over a
  pointer, a trait method with generics of its own, a variadic trait method, a C++ class's
  constructor; and, seen only
  in `tests/workspace/typed` (which has no `main`, so is only lowered, never run), `or` on a
  `&T?` and on a `RawCStr`;
- the C compile errors: `thread_statics` and `atomics` include C++ headers, and
  `tests/bench` compiles a C++ library (D-0145's question);
- the wrong outputs: a moved-from value's drop, which C skips and C++ runs at the value's
  defaults (`optionals`, `default_bodies`, `discarded_move`, `field_init`), `branch_temporaries`,
  `elements_guard`, `generic_methods`, and the run-time checks C++ makes that C does not yet
  (T-0053's stale `Error`: `error_ring`; a tie's kill check: `tie_guard`);
- Windows: the file natives and clocks are POSIX's, and MSVC compiles C too (M21's driver).

Measure with a script that runs `dz run --backend c --cc tcc` on every `tests/run` program and
sorts the outcomes; `C_BACKEND_PROGRAMS` takes each one that passes.

Outside `tests/run` (2026-12-02): of `tests/bench_programs`, all but `ecs` (`typeof`, a call of `remove_from_storage` whose body is not found) and `json` (`typeof`,
`dz_type_row`) print what C++ prints; `tests/bench` stops at its C++ library;
`tests/workspace/good` prints what C++ prints. The other corpora under `tests/`
(lex, parse, fmt, expand, errors, flow) never reach a backend. `crates/dz/tests`' integration
tests (`matrix`, `deep`, `api`, `reuse`, `stamp`, `doc`) drive only the C++ pipeline.

The run tests then run under both backends (`C_BACKEND_PROGRAMS` becomes every program but
those whose output is a C++ artifact the spec leaves open, listed with the reason), and CI
runs them through TCC as well as clang and gcc.

**The user's calls, not this task's:** which backend `dz build` uses by default, and what
happens to `import cpp` of C++ headers (D-0145's options 1 and 2). Both wait for this task to
be done or nearly.

## Where the code is

| Piece | Where |
|---|---|
| The emitter | `crates/dz_c`: `lib.rs`, `lower.rs`, `glue.rs`, `types.rs`, `dyns.rs`, `num.rs`, `runtime.rs` (T-0338's table has what each holds); `poly.rs`, a polymorphic struct's table |
| A C header's struct by its own name | `Gen::foreign_c_name` in `crates/dz_c/src/types.rs`; `Header::typedef_named` in `crates/dz_cppimport/src/lib.rs`, filled in `clang.rs` |
| The build | `crates/dz/src/cbuild.rs` |
| What passes today | `C_BACKEND_PROGRAMS` in `crates/dz/tests/run.rs` |
| The model for each missing piece | `crates/dz_cpp/src/lib.rs` and `runtime.rs`; `std`'s natives in `dz_native.cpp`, emitted beside the C++ |
