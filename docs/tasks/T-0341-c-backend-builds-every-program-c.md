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

**Where it stands (2026-12-02).** `tests/run` through TCC: 128 of 129 print their
`expected.txt` (`C_BACKEND_PROGRAMS`), against 51 when this task was opened; the run test
passes through TCC, clang and gcc, about 13 s each, 9.5 of them `roguelike_sim`'s own run
(as long under C++). The one left out, `cppinterop`, imports a C++ header's classes,
overloads and templates, which D-0145 removes with the C++ backend
([T-0342](T-0342-c-only-output-c-backend-c.md)). Done since T-0338: a `for`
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
the one that prints, prints what C++ prints); `sdl3` needs ImGui, which is C++.

Then threads: a `parallel { … }` block's calls run on a pool of worker threads in the
runtime, each call a job whose arguments are a struct of their own; mutexes (a futex on
Linux), `spawn`'s natives, and `#[thread_local]` statics as `_Thread_local`, dropped as their
thread ends; `Rc`'s counts and the atomics are atomic in a program that runs anything at
once, as the C++ shim's are. Reflection: `typeof` and the type table, filled once, each row
laid out by `offsetof` and `_Alignof`. Packs, expanded where they are used, a pack's tuple
taken apart; a function with a pack parameter as a value is a wrapper that takes its
elements. A moved-from value is reset as D-0116 says, a constant default back to its value
(`field_init`), and a constructor's opening assignments build their fields, with no default
first (T-0263). A temporary a branch makes, as `x or &String("none")` does, lives to the
end of the block and is dropped only if its branch ran (`branch_temporaries`). The checks
a debug build makes: a tie a `kills` clause leaves out, and with `check_trusted` the
elements' blocks (`tie_guard`, `elements_guard`); reading an `Error` whose slot a newer one
took (T-0053, `error_ring`). And the smaller pieces: `Enum::variants` and a variant's
`name`; a method as a value; a call through a reference to a trait object (a trait with
generic methods, `for &w in ws`); a variadic function as a value, given an array; an array
literal of trait objects; a `for` over, and an index into, a pointer to an array; a
temporary array viewed as a slice, dropped as the statement ends.

**What it would take.** What is left:
- `cppinterop` and `tests/bench`'s C++ library, which T-0342 removes or rewrites with the
  C++ backend (D-0145);
- speed: an optimised C build is not yet as fast as the C++ one's on most of
  `tests/bench_programs` (below);
- outside `tests/run`: `examples/ecs` stops at a C compile error (`query.dz:114`, an
  optional `Key<Entity>` where an integer is wanted); `tests/bench_programs/ecs` at a call of
  `remove_from_storage` whose body is not found; `tests/bench_programs/json` at a C compile
  error (`main.dz:477`, a tuple's field `v0` on something that is not one);
- every program warns about unused parameters under `-Wall -Wextra`, where the C++ output
  marks them unused (the C build does not pass those flags yet); and `cinterop`'s C draws
  one warning about a pointer's signedness, where a macro renames the function
  (`mini_shout`) and the parameter's C spelling is not found;
- seen only in `tests/workspace/typed` (which has no `main`, so is only lowered, never run):
  `or` on a `&T?` and on a `RawCStr`;
- Windows: the file natives, clocks, threads and futex are POSIX's and Linux's, and MSVC
  compiles C too (M21's driver).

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

Four run programs printed more drops through C++ than through C: the C++ output passes a
moved value through temporaries of its own (a by-value parameter's ABI copy, an optional
kept full with its payload emptied), each dropped at its defaults. The C output drops what
§6.5 and D-0143 name, each moved-from binding once, so its output is now each program's
`expected.txt`, the same through TCC, gcc and clang; the C++ output's is
`expected.cpp.txt`, which the C++ backend's tests read and T-0342 deletes with it
(`discarded_move`, `optionals`, `generic_methods`, `default_bodies`). The worker libraries of
`atomics`, `mutex` and `thread_statics` are C now, threads by `pthread` or `CreateThread`,
built by both backends.

**Speed.** An optimised C build is optimised across files as the C++ build is (ThinLTO
through clang, GCC's own LTO). `parallel for` runs on the pool: the body is a function of
its own, `(context, lo, hi)`, reaching the locals it names through pointers in the context,
and `dz_parallel_range` cuts the passes into one range per core as the C++ shim's
`parallel_range` does. A function no other file names is `static`, as the C++ output's
module-private ones are, so the compiler can inline it into its one caller and drop it.
`none` writes only the flag, through a `dz_none__` function per optional type (a compound
literal zeroed the payload too, as T-0222 found in the C++ output), and `best = hit` into a
`Hit?` writes the payload in place. Each file has `static inline` copies of what it calls
that the C++ output defines in headers (in an optimised build: `#[inline]` bodies, forced
as the C++ output's `DZ_INLINE`, generic instances, functions with a parameter's default,
constructors that only store their parameters) and of the per-type glue (drop, default,
copy, a trait table's entry), so a moved-from value's reset and drop fold away. The run test
builds every program both ways.

`tests/bench_programs`, C time over C++ time, 2026-12-02 (7 runs each, interleaved; the C++
build places memory in regions, the C build does not yet):

| | astar | expr | frame | generics | nbody | raytrace | words |
|---|---|---|---|---|---|---|---|
| gcc, before | 1.23 | 1.73 | 2.19 | 1.17 | 6.82 | 1.14 | 1.31 |
| gcc, now | 1.05 | 1.66 | 1.89 | 1.06 | 1.00 | 1.19 | 1.20 |
| clang, before | 1.25 | 1.29 | 1.65 | 1.08 | 6.87 | 1.14 | 1.45 |
| clang, now | 1.15 | 1.17 | 1.52 | 1.17 | 0.99 | 1.01 | 1.67 |

What is left of the gap: memory placement (spec §14.6) is the C++ build's and not the C
build's (`#placement` is always the heap fallback in `lower.rs`): with `DZ_REGIONS=0` on the
C++ side, clang's `words` was 0.98 and `expr` 1.12, and `frame`'s, `expr`'s and
`generics`'s labels and keys are built where C++ builds them in an arena. Porting it, from
`dz_flow::placement` as `dz_cpp` uses it, is the next step. Then: gcc's `raytrace` runs
the same instructions as C++ (4% more, with fewer branches) and 19% slower, which a profile
with hardware counters should explain; forcing `#[inline]` bodies costs clang's `generics`
7% (1.10 without), with the same bodies forced as the C++ output's; and the ideas the C
backend allows beyond C++, such as not resetting a moved-from value whose drop does nothing
at its defaults.

**What comes after:** D-0145 is decided (2026-12-02, option 1): C is the only output and C++
header import goes. [T-0342](T-0342-c-only-output-c-backend-c.md) makes `dz_c` the default
and removes `dz_cpp` and C++ import once this task is done.

## Where the code is

| Piece | Where |
|---|---|
| The emitter | `crates/dz_c`: `lib.rs`, `lower.rs`, `glue.rs`, `types.rs`, `dyns.rs`, `num.rs`, `runtime.rs` (T-0338's table has what each holds); `poly.rs`, a polymorphic struct's table |
| A C header's struct by its own name | `Gen::foreign_c_name` in `crates/dz_c/src/types.rs`; `Header::typedef_named` in `crates/dz_cppimport/src/lib.rs`, filled in `clang.rs` |
| The build | `crates/dz/src/cbuild.rs` |
| What passes today | `C_BACKEND_PROGRAMS` in `crates/dz/tests/run.rs` |
| Threads: the pool, mutexes, thread starts, thread-local statics' drops | `runtime.rs` (`dz_native_parallel_run`, `dz_pool_*`, `dz_native_mutex_*`); a `parallel` block's jobs in `Lower::parallel`, `lower.rs` |
| `parallel for` | `Lower::parallel_for` in `lower.rs` (the pass function, in `Lower::lifted`); `dz_parallel_range` in `runtime.rs`; `Gen::parallel_iterate_fns` in `glue.rs` |
| Which functions are `static`, and the copies each file has | `internal_linkage`, `copied_body`, `forced_inline`, `split_helpers` and `with_inline` in `emit`, `crates/dz_c/src/lib.rs` |
| Optimisation flags, LTO | `crates/dz/src/cbuild.rs`; `toolchain::lto` |
| Reflection: `typeof`, the type table | `crates/dz_c/src/reflect.rs`; the table's lookup, `dz_reflect_entry`, in the glue |
| A moved-from value's reset (D-0116), a constructor's opening assignments (T-0263) | `Gen::reset_fn`, `Gen::default_except` in `glue.rs`; `Lower::reset`, `Lower::ctor_opening` in `lower.rs` |
| A branch's temporary that lives to the block's end | `Lower::held` in `lower.rs` |
| A debug build's tie guards, the stale-`Error` check | `Lower::tie_guards`, `dz_tie_killed`; `dz_checked_error` in `runtime.rs`, called from `Lower::field` |
| `Enum`'s functions on an enum | `Gen::enum_fn` in `glue.rs` |
| The model for each missing piece | `crates/dz_cpp/src/lib.rs` and `runtime.rs`; `std`'s natives in `dz_native.cpp`, emitted beside the C++ |
