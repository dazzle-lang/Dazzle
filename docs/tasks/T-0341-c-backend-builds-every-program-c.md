---
id: T-0341
title: The C backend builds every program the C++ one does
milestone: none
status: done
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

**Warning-clean, and every example (2026-12-03).** The C build passes `-Wall -Wextra` to
every compiler but TCC, and the run test fails on a warning: `tests/run`, every example and
`tests/bench_programs` compile with none, through gcc and clang. A parameter or local the C
never names is `DZ_UNUSED`; `^T` is `T const*`, as the importer and the C++ output read it,
so a callback has the type its C library declares, and `box2d`, `sokol` and `miniaudio`,
which built only through TCC, build through gcc and clang too (gcc 14 makes the mismatch an
error). `examples/ecs` builds and prints what C++ prints; `or` on a `&T?` and on a `^cstr`
is lowered; and a block as a number's receiver is no longer evaluated twice.

**Closed (2026-12-03).** Done on Linux and macOS, through clang, GCC and TCC; speed is level
with the C++ output's (below). What was left went to the tasks that own it:
- `cppinterop`, `tests/bench`'s C++ library and the `sdl3` example, whose ImGui panel is
  C++, go or are rewritten with the C++ backend, and `crates/dz/tests`' integration tests
  move to the C output when it becomes the default: [T-0342](T-0342-c-only-output-c-backend-c.md)
  (D-0145);
- Windows, where the file natives, clocks, threads and futex are POSIX's and Linux's, and
  MSVC compiles C too, and TCC in CI: [T-0345](T-0345-c-output-builds-runs-on-windows.md);
- speed: what was looked into and not kept is recorded under "What is left" below, for a
  program that shows it.

Measure with a script that runs `dz run --backend c --cc tcc` on every `tests/run` program and
sorts the outcomes; `C_BACKEND_PROGRAMS` takes each one that passes.

Outside `tests/run` (2026-12-02): every program of `tests/bench_programs` prints what C++
prints, with gcc and clang. `ecs` stopped at a generic function whose type parameter only
named type arguments (`remove_component<T>` calling `w.remove_from_storage<T>()`): no value in
it had the parameter's type, so `request_modules` took its template for a concrete function
and emitted it, the parameter unresolved; it now asks the type table whether a function or
method is generic. `json` stopped at `case Null(&_)`, a binding of a variant with nothing in
it, which has no member in the C union; it is now the union's own place as the variant's
type. `tests/run/generic_methods` and `tests/run/switching` hold both; `tests/bench` stops at its C++ library;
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

Memory placement (spec §14.6) is ported, from `dz_flow::placement` as `dz_cpp` uses it:
a region is a `ScopeArena` local; a result function takes its caller's placement as a last
parameter, `dz_result`, which function types, trait tables' slots and their thunks carry
too (`Gen::passes_result`, `forwarded_args`, and `fn_value`'s adapter where a function's
placement and its type's disagree); a container's home and an owner's arena field (a
`dz_arena_<field>` slot beside it, made on first use, reset by `clear()`, unmade by the
drop) place what is built into them; a placed copy calls the type's `copy` with the
placement or copies memberwise. `DZ_REGIONS=0` or `regions = false` turns it off, as for
C++.

Three more were found with `perf`. A module's constant array of literals is one `static
const` its function gives the address of, read in place (it was copied out at each read,
`words`' keyword table). A local a function returns goes back as itself, not through a
moved temporary, where every `drop` in its type is `std`'s (D-0143 runs a program's own
`drop` on the moved-from value; `Gen::drop_is_std_only`): `frame`'s 664-byte `Formatter`.
And `std`'s `String::push` appends to a short string without reading the heap pointer:
clang had loaded it before the test, 8 bytes over the byte the last `push` stored, a
store-forwarding stall per character, in the C build only because inlining left a
different shape there (it made the C++ build 7% faster too).

Two more, for gcc's `expr` (1.48 to 1.21; clang's 1.03 to 0.95, faster than C++):

- **A `!->` function returns through pointers its caller passes** (`lower::out_kind`):
  `bool f__o(args, T* dz_out, dz_Error* dz_err)`. `let x = f() or return` passes `&x` and
  the caller's own `dz_err`, so the value is built where it goes and an error is passed on
  where it is; `return g() or return` passes its own `dz_out`. A result struct returned by
  value had been built in the callee, copied to the caller's slot, then its value copied
  out, and gcc read each copy back in wider loads than it was written in: the parser's three
  functions ran 268M cycles against C++'s 126M, and 160M after. An `or` is the only thing a
  program does with a fallible call (spec §9.7), so nearly every call takes it; a call
  through a function pointer, a trait table or a task calls `f`, a wrapper that returns the
  struct, made only where something names it. Making every `return` write one named result
  (so gcc builds it in the caller's slot) was tried first: 13% slower.
- **A moved-from local's reset and drop are left out where nothing could see them**
  (`moved.rs`): the drop when every `drop` in the type is `std`'s (which on a reset value
  frees nothing), and the reset when nothing reads the local before it is overwritten,
  returned past or out of scope. A recursive type's drop is not inlined, so `lhs =
  Expr::Binary{ lhs: Box<Expr>(lhs), … }` called it on the reset `lhs` a million times.
  `drop_is_std_only` now answers for a type that holds itself (`Expr` through `Box<Expr>`),
  which it had given up on, so such a local is also returned as itself.

Three more, for gcc's `frame` (1.26 to 0.98), where 20% of the time went into one
664-byte `Formatter` per `format!`:

- **A large value is built where it goes.** A function or method returning more than 64
  bytes (`Gen::approx_size`) is emitted as `void f__o(args, T* dz_out)`, beside a wrapper
  `f` for pointers, trait tables and tasks; `let x = f()` passes `&x`, and `return g()` its
  own `dz_out`. Where every `return` returns one local declared at the body's top, that
  local is `*dz_out` itself (`nrv_local`), never copied and never dropped there.
- **A large struct's default is built in place**: `dz_default__T__o(T*)`, used by `let x:
  T`, a constructor's `self` and a field that is itself such a struct (`Gen::in_place_defaults`).
  Built in the default function's own `v` and returned, `Formatter`'s was zeroed, filled
  in, then copied whole with `rep movsq` into the local it was for. The out form alone made
  `frame` 27% slower: the smaller `Formatter::string` changed gcc's inlining, and
  `Renderer::submit`'s copies landed in `main`; with the default in place it is 24% faster
  than before either.
- **A by-value parameter moved on is not reset or dropped** (`moved::elide_body`): the end of
  the function is where it goes out of scope, as a block's end is for a local. And
  `drop_is_std_only` no longer refuses a type holding a pointer to a trait object
  (`String`'s and `List`'s `^mut Allocator`): only an owned one is dropped, and `std`'s
  drops call the allocator only for what they hold. Until now no `String`, `List` or
  `HashMap` qualified, so none of `moved.rs`'s removals applied to them.

**Every run program, swept** (`tools/c_sweep.py`, 2026-12-02). The seven benchmarks find
only the patterns they happen to use, so the sweep builds every program in
`C_BACKEND_PROGRAMS` both ways, optimised with the same compiler family, and counts the
instructions run inside `main` under callgrind (exact, whatever else the machine is doing).
It also counts each binary's block copies and fills, and compares what the two print. Over
the 125 programs, gcc's C was 1.04 of the C++ instructions at the first sweep; it is now
0.96 over 128 (the geometric mean of the per-program ratios 0.93: 79 programs below 0.95,
10 above 1.05). What it found, each a construct no benchmark had:

- **A static's getter was a call at every read**, made in the glue, which no file could
  inline: `random`'s `RANDOM` cost as much to reach as the number did to make. The static
  and its state are now globals the header declares; the getter, in each file, checks the
  state and calls out (`DZ_COLD`) only to build it. A static that is a constant, a struct
  literal of literals included (`RandomState{}`), is a plain global with no getter at all,
  `_Thread_local` when the static is `#[thread_local]`: no drop, and each thread's copy
  starts as the constant.
- **Floats were printed with `snprintf`** at each precision until `strtod` read the value
  back: ten times `to_chars`' instructions, and one digit longer than it at a power of
  two. Now Burger and Dybvig's free-format algorithm on fixed-size integers, checked against
  `to_chars` on 100 million doubles and floats (`dz_shortest_digits` in `runtime.rs`).
  `float_text` 9.5 to 2.8; what is left is `to_chars`' tables (Ryū) against exact bignums.
- **gcc inlined less of the C than of the C++**: the C++ build's `--param
  max-inline-insns-auto=70 --param inline-unit-growth=100` (T-0190, T-0234) were never
  passed to the C build. `transfers` 1.80 to 1.12, `homes_through_calls` 1.75 to 1.12.
- **Bit counts were loops**: `count_ones`, `trailing_zeros` and `leading_zeros` are now
  the compiler's builtins (`dz_popcount64` and the rest in the runtime), a portable count
  under TCC and MSVC. `bit_set` 2.28 to 0.65.
- **Text `==` was a three-way compare**: now the lengths, then one `memcmp` (`dz_str_eq`).
- **Every drop zeroed what it dropped**: `Formatter`'s 600 bytes at each `println!`. A
  value over 64 bytes is now left raw, as `destroy` leaves it (spec §14.3) and a C++
  destructor does; the corpus under AddressSanitizer finds no second drop. A small one is
  still zeroed: left raw, `expr`'s tokens ran 8% slower by cycles, with a fifth more
  store-forwarding failures, since a few wide stores of zero are what the next wide copy
  of the token reads.
- **An `if let` on an `Rc` place took and gave back a count** for each element, two atomic
  operations; the C++ output leaves the guard out where nothing in the block can kill the
  handle (T-0002). `dz_flow::ties::unguarded` now decides it for both. `parallel_rc` 1.60
  to 0.99.
- **A failure's message was built inline**: `panic!("slot {} is out of bounds…", slot)`
  made `HashMap::checked_full` too large to inline at its calls. A message that only
  fails, naming nothing but its arguments, is now a cold function of its own that never
  returns (`Lower::cold_message`), as the C++ output's lambda is. `hash_map_churn` 1.07 to
  1.03, `iterable` 1.08 to 0.97.
- **`Number::uniform`'s pick** was four 32-bit multiplies, for TCC: now one 128-bit
  multiply where the compiler has it (`dz_mulhi64`). With the static, `random` 1.49 to 1.03.

- **`^Allocator` was two words in C, one in C++** (D-0103's thin pointer, `ThinDyn` in the
  C++ runtime), so the C `String` was 40 bytes to C++'s 32, every `List` and `HashMap` a
  word larger, and every placed call's hidden allocator two registers; `homes_through_calls`
  and `transfers` (1.09) were the arena copying a growing `List<String>` a fifth larger.
  Now an allocator struct holds its table as its first field, `dz_vt`, set wherever one is
  built (its literal, its default, a constant static's initialiser) and kept by a reset,
  and the handle is the object's address alone (`dyns.rs`, `handle_table`).
  `transfers` 1.09 to 1.01, `homes_through_calls` 1.09 to 1.04, `staying_across_modules`
  1.05 to 1.01; by cycles, gcc `expr` 3% faster, `frame` and `words` 1%, clang `frame` 2%
  and `astar` 1%, the rest within 0.4%. `large_growth` reads 1.06 to 1.08: two values
  gcc now keeps on the stack in one inlined loop.

- **A union's literal was built in a temporary and copied** where it was stored: C zeroes
  what a compound literal leaves out, so `token = (Token){ .tag = 4, .u.v4.op = c }` was
  `rep stos`, a 4-byte and a 1-byte store, then a 16-byte load across them that no store
  could forward. A literal stored to a place, or passed by value, is now one store per
  member it names (`lower::union_stores`); the rest of the union is never read. gcc's
  `expr` 13% fewer cycles, `frame` 1%, clang's `expr` 1%.
- **A mid-sized value returned from one local was copied out**: over two words a value
  comes back through memory, and gcc built `raytrace`'s `closest`'s `Hit?` in its own
  frame, then copied it out in 16-byte loads across its 1-byte `has`. A body whose every
  `return` returns one local now takes the out form over 16 bytes, not only over 64, so
  the local is the caller's place (`returned_local`): gcc `raytrace` 5% fewer cycles.
  Every value over 16 bytes in the out form was 11% worse for `raytrace` (`intersect`'s
  literal came back through memory its caller read again) and 4% for `expr`.
- **The out form's wrapper named its result `r`**, which a parameter named `r` made a
  C error: `dz_r` now. And an array's zero, `(arr10_i64){ 0 }`, was a gcc `-Wall`
  warning (`-Wmissing-braces`): `{ { 0 } }` now. `method_values` has both.
- **A source location was built on the stack at each call that takes one** (an
  allocator's, `List::push`'s): `(dz_SourceLocation){ file, function, line, column }`,
  24 bytes stored, then read back as the argument. Each is a file's `static const` now,
  `dz_l_<hash>` (`Gen::location`), copied from read-only data: clang's `frame` 12% fewer
  cycles, `expr` 3%, `astar` 2%. It moved gcc's `frame` the other way, 8% slower: gcc
  then inlined `flush` into `main`, and counts a function called once, from C's `main`,
  as run once, so it compiles what it guesses colder there for size; the commands' drop
  loop became `rep stos`. The program's `main` is now `DZ_HOT`, `hot` for gcc only:
  gcc's `frame` 1% fewer cycles than before both, `expr` 4%, `raytrace` 1%. On clang
  `hot` cost `expr` 1% and helped nothing.
- **A moved-out value was a C struct copy**, `T held = m_data[i]`: clang kept it in a
  stack slot across the stores that followed, since a C struct copy is a `memcpy` it did
  not take apart, so `List::swap` stored each element and loaded it back. The C++
  output's `move_out` is a function that returns the value, which comes back in
  registers. `move_out(x)` of an aggregate is now such a function too,
  `dz_move_out__T` (`Gen::move_out_fn`): clang's `astar` 4% fewer cycles, at 1.00 of
  the C++ output's time; the rest within 1%.
- **A `!->` function returning one local built it in its own frame**, then copied it out
  through `dz_out`: a parser's `lhs`, rebuilt as `Expr::Binary` member by member at each
  operator, was then read in 16-byte loads across those narrow stores, gcc's `expr` 7M
  store-forwarding failures. The local is now `*dz_out` there too (`nrv_local`), as it was
  for a value returned through memory. It is there before the function knows whether it
  succeeds, so a failing path drops it in its caller's place, which no caller reads after a
  failure: an `or`'s place is a fresh local or temporary, and its fallback is written there
  afterwards. `moved.rs` leaves out its reset and drop only before `*dz_out = …`, since
  past a `return` the caller reads it. gcc's `expr` 6.5% fewer cycles, clang's 2%, the
  rest within 0.5%; `tests/run/fallible_returns` fails at each depth.
- **`let x = f() or <leave>` copied the optional's value out**, `hit = t_1.value`, and
  read it from the copy: `raytrace`'s `let hit = self.closest(ray, 1000) or return …`,
  60 bytes copied in 16-byte loads across `closest`'s narrower stores. Where the value is
  a struct, union, tuple or array with nothing to drop and the clause leaves, `x` is now
  the optional's value where it is, `t_1.value` (`Lower::or_in_place`), as the C++
  output's `let` was (T-0222): gcc's `raytrace` 0.7% fewer cycles and 13% fewer
  store-forwarding failures, clang's 1.5%. A number gains nothing in place and only moved
  gcc's `frame` about. Calling `closest`'s out form straight into the temporary, not
  through its by-value wrapper, made gcc's `raytrace` 1.5% faster again but clang's 2%
  slower: not kept.

Left from the sweep:

- **`float_text` (2.5 on gcc, 3.5 on clang)**: `to_chars`' Ryū tables against exact
  bignums. Its values are the hard ones, `1.7976931348623157e308`, `5e-324`, `1.0 / 3.0`,
  which the fast paths below leave to the bignums: they moved it by under 3%.

**`ecs` and `json`** (2026-12-03; first measured on 2026-12-02, the evening they first
built, at 1.43 and 1.13 on gcc, 1.08 and 1.15 on clang):

- **`ecs`'s `Key::eq` compared two fields, one branch each**, at every probe of its maps:
  `a.index == b.index && a.generation == b.generation`. The C++ output compares such a
  struct whole (`compares_whole`); the C output now does too, as one `uint64_t` (the table
  below says why that spelling). gcc 1.45 to 1.00. clang ran the same instructions as
  before: its 1.05 is layout.
- **Against Rust** (2026-12-03, user cycles, 9 runs): through gcc the C output ran 0.98 of
  the Rust `disjoint` half's time, through clang 1.14, all of it in `separate`: 45
  instructions an inner iteration against Rust's 34.5 (callgrind). The Rust half indexes
  its storages by hand; the Dazzle half walks the library's `Query2`, whose `seek` tested
  `scan_first`, which storage it walks, at every row, a branch clang did not hoist. `seek`
  now tests it once and runs one of two loops (`tests/bench_programs/ecs/libs/ecs`): clang
  1.14 to 1.06 of Rust, gcc 0.98 to 0.96, and over the C++ output's time clang 0.96, gcc
  0.98. The C++ output itself lost 2-3% by it, against Rust clang 1.08 to 1.10. Tried and
  not kept: the two storages' rows split out as one type, `Rows`, walked and probed from
  one loop (clang 1.30: the rows chosen and the two indices picked per item, from the
  stack). What is left of clang's 6%: each item's two values bounds-checked before the
  loop's `a.index < b.index` skips half the pairs, where Rust indexes after it, and
  `-fno-strict-aliasing` (spec §10.6), which keeps clang reloading the lists' lengths
  after each store; built with strict aliasing it ran 4% fewer cycles.
- **`json` parses and prints numbers**, and every one went through `strtod` and the
  bignum algorithm. A short decimal now takes two fast paths in the runtime.
  Printing scales the value by 10^k for k up to 22, rounds, and keeps the first integer
  that divides back to the value exactly (`dz_shortest_scaled`): Clinger's fact that a
  quotient of an integer up to 2^53 and an exact power of ten up to 10^22 is correctly
  rounded. Parsing builds the integer and divides by, or multiplies by, the power where
  both are exact (`dz_parse_f64_fast`), and leaves anything longer to `strtod`. Checked
  against `to_chars` and `strtod` on 200 million values, random bit patterns, short
  decimals and their neighbours, built with gcc and with clang: no difference. Nine short
  decimals in ten take the printing path, eight in ten the parsing one. gcc 1.14 to 0.91,
  clang 1.17 to 0.93.

**A release rebuild compiled every instance again** (2026-12-03). An optimised build copied
each generic instance, `static inline`, into every file that calls it, as the C++ output's
templates are compiled in each file that uses them: `ecs`'s `battle.c` was 389 functions,
375 of them instances of `std::List` and `ecs`'s storages, so a one-line edit to `main.dz`
compiled them all again (0.34 s) and ThinLTO linked them again (0.37 s). A release build
now leaves the instances in their module's `.inst.c`, which a body edit does not change,
and link-time optimisation inlines them across files; a shipping build still copies them
(`copied_body`, `copy_instances`). One-line edit to `ecs`, then a release rebuild, with an
optimised `dz`:

| | body edit | function added |
|---|---|---|
| clang, copies | 0.82 s | 0.83 s |
| clang, no copies | 0.42 s | 0.52 s |
| clang, and each file's own declarations | 0.42 s | 0.42 s |
| clang++, the C++ output | 0.64 s | 0.44 s |
| gcc, copies | 1.01 s | 1.02 s |
| gcc, now | 0.81 s | 0.82 s |
| g++, the C++ output | 1.34 s | 1.34 s |

What a release build gives up for it, C time over C++ time: within 1% on every program but
clang `words` (0.97 to 1.01), gcc `ecs` (1.00 to 1.02) and gcc `astar` (0.99 to 1.00); clang
`frame` and `json` 1% faster. Spec §16 already has a release build trade "some percent" of
a shipping build's speed for its rebuild. The speed table below was measured with the
copies, as a shipping build still makes them.

Tried for what is left of gcc's `expr` and not kept: a `Token` copied out of its list, or
stored into it, variant by variant, as a C++ move does (1% better for the store, 20% worse
for the copy out, since gcc no longer keeps the token in registers); the tag after the
payload (5% worse); a `case` payload read in place (no change, tried twice). A union's
payload aligned to 16 bytes: gcc's `expr` 3% faster for `Token` (its 16-byte payload then
copied whole), `raytrace` 5% for `Material`, but `Expr` 7% slower and `Shape` 1%, and
clang 2% slower for each of the two that helped gcc; no rule picks the first two.

`tests/bench_programs`, C time over C++ time, 2026-12-02 (7 runs each, interleaved, both
with regions; the last run after the source locations and gcc's hot `main`, a few
hundredths noise; clang `astar` measured again after the moves out, `expr` after the
`!->` locals built in place, `raytrace` after the `let` named in place. By cycles, the sweep's fixes made gcc `frame` 13% faster,
`raytrace` and `words` 4%, clang `expr` and `words` 2%, gcc `astar` 1% slower; the
`^Allocator` gcc `expr` 3% faster and clang `frame` 2%; the union stores and one-local
returns gcc `expr` 13% and `raytrace` 7%; the source locations and the hot `main` gcc
`expr` 4%, clang `frame` 12%, `expr` 3% and `astar` 2%; the moves out clang `astar` 4%;
the `!->` locals in place gcc `expr` 6.5% and clang's 2%; the `let` in place `raytrace`
0.7% and 1.5%). "Now" is 2026-12-03, every program measured again after `compares_whole`
and the float fast paths, by user cycles under `perf stat`; `ecs` after its `seek` tested
`scan_first` once, built without the instance copies:

| | astar | expr | frame | generics | nbody | raytrace | words | ecs | json |
|---|---|---|---|---|---|---|---|---|---|
| gcc, first | 1.23 | 1.73 | 2.19 | 1.17 | 6.82 | 1.14 | 1.31 | 1.43 | 1.13 |
| gcc, now | 0.99 | 0.96 | 0.85 | 1.01 | 1.00 | 1.03 | 1.00 | 0.98 | 0.91 |
| clang, first | 1.25 | 1.29 | 1.65 | 1.08 | 6.87 | 1.14 | 1.45 | 1.08 | 1.15 |
| clang, now | 1.00 | 0.88 | 0.91 | 1.04 | 1.00 | 0.99 | 0.97 | 0.96 | 0.93 |

**What the C++ output does for speed, against the C output** (2026-12-02): each speed fix
`dz_cpp` records (its comments cite the task and the measurement), checked in the C output
and, where it was missing, ported and measured on all seven programs with both compilers:

| The C++ output's | In the C output |
|---|---|
| `[[noreturn]]` on a function that never returns (T-0240) | Was missing; now `DZ_NORETURN` (`never_returns`, `lower.rs`). `List`'s bounds failures are such functions: without it every checked index reloaded the list, `astar`'s `List::swap` ran eight times the C++ output's instructions. clang `astar` 1.10 to 1.06, `generics` 1.14 to 1.06 |
| `or unreachable` inside `unsafe` assumed in an optimised build (spec §9.4) | Was missing; now `DZ_UNREACHABLE()`, `__builtin_unreachable` or `__assume(0)`, a check under TCC. `std` uses it in `MutexGuard` |
| A static of constants is a plain static, no getter (T-0166) | Was missing; a static of number, `bool` or `char` literals (or an array of them, negatives included) with nothing to drop is a global C sets, read directly (`lower::constant_static`). None of the seven programs reads a static; a game's tables would |
| Internal linkage for a module's own functions (T-0221) | Had it |
| `#[inline]` bodies forced, generic instances in headers (T-0214) | Had it (`static inline` copies) |
| An exhaustive `switch`'s last arm is the `else` (T-0222) | Had it (the last `case` is the `default`) |
| `none` writes only the flag (T-0222) | Had it (`dz_none__`) |
| `let x = f() or return` names the value in place (T-0222) | Ported and measured: within 1% on every program at first, gcc and clang then removing the C copy. Measured again once the copies around it were gone, it made `raytrace` 0.7% faster on gcc and 1.5% on clang; kept for a struct, union, tuple or array (`Lower::or_in_place`) |
| `a.x == b.x && a.y == b.y` as one `memcmp` (`compares_whole`) | As a `memcmp`: 4% slower on `astar` (its points are in registers, and `memcmp` wants them in memory), not kept. Measured again on `ecs` (2026-12-03), whose `Key::eq` compares keys in memory at every probe: gcc 1.45 to 1.00, but `astar` still 4% slower. Kept in another spelling: the fields packed into one `uint64_t` in their order, which gcc merges into one 64-bit load where the struct is in memory and builds with a shift where it is in registers, for a struct of 8 bytes or less (`Lower::compares_whole`): `ecs` gcc 1.00, `astar` unchanged. Field by field with `^` and `\|`, one branch, gcc `ecs` was 1.12 |
| A moved-from union reset to its first variant (T-0231) | The C output resets to all zero bytes, the first variant, which its inlined drop folds away |
| A source location passed by `const&` to the runtime's checks (T-0220) | The C output's checks take no location |

`__attribute__((cold))` on the failure paths, and `#[inline]` bodies not forced, were tried
on `generics`: both within 0.5%. `noreturn` already makes gcc and clang treat a failure
path as unlikely.

What is left:

- **A type edit compiles every file again.** `dz_program.h` holds every type and is shared
  by every `.c` file, so adding or changing a struct, union or enum recompiles them all.
  The functions, trait tables and statics are no longer in it (2026-12-03): each file
  declares those it names (`declared_name`, `with_strings` in `lib.rs`), so a function
  added to `main.dz` recompiles `battle.c` alone, 0.42 s on clang (the C++ output 0.44 s),
  where every file was compiled again (0.52 s). The types could be split the same way,
  each file defining those it names and what they name, if a type edit proves slow.
- **clang `generics` (1.05)**: all of the gap was `memmove`, 5.7% of cycles against
  1.2%, stalled in store-forwarding failures. ThinLTO inlined `String::make_room` into
  `word`, and clang then read the string's heap pointer unconditionally, choosing the
  inside buffer with a `cmov`, an 8-byte load across the bytes `memcpy` had just stored;
  the next `memcpy`'s stores wait for that load, being its address. The C++ output's
  `make_room` is larger (415 bytes against 273), stays a call, and `start()` stays a
  branch. No spelling of the C decides clang's if-conversion: a `__builtin_expect` would
  keep the branch, but is wrong for every string past 15 bytes. `make_room` out of line takes the
  failures to C++'s count but only 1% of cycles, and costs clang's `frame` 2% and
  `words` 1%: not kept. What is left is spread over `run`'s instances, inlined into
  `main`, and `quicksort` of `String`s. Strict aliasing is no lever here: both outputs
  are built with `-fno-strict-aliasing`, which defines what a cast in `unsafe` reads
  (§10.6); without it gcc's `astar` was 3% faster and clang's 2% slower.
- **A large value passed by value** is copied into the argument area at each call, where
  C++ passes a reference: `submit(c: Command)` then `push(c)`. Passing it by pointer, the
  callee owning what it points to, would remove a copy per call. Not done: in `frame`,
  where it was seen, gcc and clang both inline `submit` (no symbol, no call left,
  2026-12-03), so there is no copy at a call to remove, and `frame` runs 0.85 and 0.91 of
  the C++ output's time. A program that shows the copy is where to start; the change
  touches every call, function value and trait table, and not a C function's.
- **gcc `raytrace` (1.03)**: the counters put it in `closest`, which was copying its
  `Hit?` out (above), and `trace`, which copied the `Hit` out of it again (above); what is left is the `Material` copied into the `Hit` in two
  overlapping 16-byte moves, then read back across them. gcc builds `intersect`'s `Hit`
  literal on the stack three times over, each read in widths its stores did not have (260M
  store-forwarding failures against C++'s 215M; the C++ output shuffles it through the
  stack too, less often). Tried, by hand, and not kept: the result written field by field
  into a local returned (7% worse), and `closest` copying the `Hit` straight out of the
  call's result with no `hit` local (no change); the material read in the literal with no
  temporary (1% worse); `Material` padded to 32 bytes, so its copies do not overlap (3%
  worse); an optional's flag after its payload, as the C++ output's `Opt` has it (13%
  fewer store-forwarding failures in `raytrace`, cycles within 0.2% everywhere, gcc's
  `frame` 1% worse).
- **Beyond C++**: a moved-from local's reset and drop are now left out within a block
  (`moved.rs`); across branches it would take the flow analysis's knowledge of what is
  moved. Not `restrict` on a `&mut` parameter, which this list once proposed: a `&mut` is
  not exclusive in Dazzle, `&mut xs[i]` beside `&xs[j]` is allowed (spec §6, "What stays
  allowed"), so `f(&mut a, &a)` would break `restrict`'s promise.

**What comes after:** D-0145 is decided (2026-12-02, option 1): C is the only output and C++
header import goes. [T-0342](T-0342-c-only-output-c-backend-c.md) makes `dz_c` the default
and removes `dz_cpp` and C++ import once this task is done.

## Where the code is

| Piece | Where |
|---|---|
| The emitter | `crates/dz_c`: `lib.rs`, `lower.rs`, `glue.rs`, `types.rs`, `dyns.rs`, `num.rs`, `runtime.rs` (T-0338's table has what each holds); `poly.rs`, a polymorphic struct's table; `dyns.rs`'s `handle_table` and `thin_table`, the one-word `^Allocator` (D-0103) |
| A C header's struct by its own name | `Gen::foreign_c_name` in `crates/dz_c/src/types.rs`; `Header::typedef_named` in `crates/dz_cppimport/src/lib.rs`, filled in `clang.rs` |
| The build | `crates/dz/src/cbuild.rs` |
| Which bodies each file has a copy of: instances only in a shipping build | `copied_body` and `Gen::copy_instances` in `crates/dz_c/src/lib.rs`, set by `cbuild.rs` |
| What passes today | `C_BACKEND_PROGRAMS` in `crates/dz/tests/run.rs` |
| Threads: the pool, mutexes, thread starts, thread-local statics' drops | `runtime.rs` (`dz_native_parallel_run`, `dz_pool_*`, `dz_native_mutex_*`); a `parallel` block's jobs in `Lower::parallel`, `lower.rs` |
| `parallel for` | `Lower::parallel_for` in `lower.rs` (the pass function, in `Lower::lifted`); `dz_parallel_range` in `runtime.rs`; `Gen::parallel_iterate_fns` in `glue.rs` |
| Which functions are `static`, and the copies each file has | `internal_linkage`, `copied_body`, `forced_inline`, `split_helpers` and `with_inline` in `emit`, `crates/dz_c/src/lib.rs` |
| Optimisation flags, LTO | `crates/dz/src/cbuild.rs`; `toolchain::lto` |
| Reflection: `typeof`, the type table | `crates/dz_c/src/reflect.rs`; the table's lookup, `dz_reflect_entry`, in the glue |
| A moved-from value's reset (D-0116), a constructor's opening assignments (T-0263) | `Gen::reset_fn`, `Gen::default_except` in `glue.rs`; `Lower::reset`, `Lower::ctor_opening` in `lower.rs` |
| A function that never returns, `or unreachable` in `unsafe`, a static of literals | `never_returns` and `DZ_NORETURN` in `Lower::function`; the `OrClause::Unreachable` arm of `Lower::or_expr` and `DZ_UNREACHABLE` in `runtime.rs`; `lower::constant_static`, called from `Gen::static_place` in `glue.rs` |
| A branch's temporary that lives to the block's end | `Lower::held` in `lower.rs` |
| A debug build's tie guards, the stale-`Error` check | `Lower::tie_guards`, `dz_tie_killed`; `dz_checked_error` in `runtime.rs`, called from `Lower::field` |
| `Enum`'s functions on an enum | `Gen::enum_fn` in `glue.rs` |
| Memory placement (spec §14.6): regions, result placements, homes, owner arenas, placed copies | `Lower::open_region`, `call_placement`, `home_placement`, `arena_placement`, `arena_cleared`, `skips_drop` in `lower.rs`; `Gen::takes_result`, `passes_result`, `fn_value`, `forwarded_args`, `heap_placement_text`, `arena_fields`, `arena_fns` in `lib.rs`; `Gen::placed_copy_glue` in `glue.rs`; the placements passed in by `crates/dz/src/cbuild.rs` |
| A constant array of literals read in place; a local returned as it is | `in_place_constant`, `Lower::static_constant` and `Lower::returned` in `lower.rs`; `Gen::drop_is_std_only` in `glue.rs` |
| `let x = f() or <leave>` of an aggregate named in place | `Lower::or_in_place`, called from `Lower::let_stmt` in `lower.rs`; `is_lvalue` takes its `t_1.value` |
| A `!->` function's out form, a large value's, and their wrappers; the local returned built in the caller's place | `out_kind`, `nrv_local` (`returned_local`), `Lower::function` (the prototype and the wrapper), `Lower::return_result`, `return_out_value`, `bind_local`, `Lower::or_expr`, `out_plan`, `or_failure`, the call request in `Lower::let_stmt` and `return_value`, and the end of `Lower::call` in `lower.rs`; `Gen::out_form`, `Gen::function` and `drop_unused_wrappers` in `lib.rs`; `Gen::approx_size` in `glue.rs` |
| A moved-from local's or by-value parameter's reset and drop left out | `crates/dz_c/src/moved.rs` (`elide_body`), run from `Lower::function`; `Gen::silent_drops`, filled in `make_drop_glue` in `glue.rs` |
| Every run program against the C++ output: instructions, copies, output | `tools/c_sweep.py` (`--cc gcc\|clang`, `--only a,b`); its profiles stay in `target/c_sweep/<cc>/<program>/callgrind.{c,cpp}` for `callgrind_annotate` |
| `move_out` of an aggregate | `Gen::move_out_fn` in `glue.rs`, called from `Lower::builtin` in `lower.rs` |
| A source location's constant; the program's `main` marked hot | `Gen::location` and `with_strings` in `lib.rs` (`Lower::location` in `lower.rs`); `DZ_HOT` in `runtime.rs`, put on the entry's prototype in `emit` |
| A static's getter, a constant static (`_Thread_local` too) | `Gen::static_place` in `glue.rs`; `lower::constant_static` and `constant_struct` in `lower.rs` |
| Float printing and parsing, bit counts, `uniform`'s multiply | `dz_shortest_digits` (its fast path `dz_shortest_scaled`), `dz_parse_f64_fast`, `dz_popcount64`/`dz_ctz64`/`dz_clz64`, `dz_mulhi64` in `runtime.rs`; their callers in `num.rs` |
| gcc's inlining parameters for the C build | after the `opt` match in `crates/dz/src/cbuild.rs` |
| A guard on an `Rc` left out; a failure's message as a cold function | the `ExprKind::Guarded` arm of `Lower::expr_value` (`Lower::unguarded`, from `dz_flow::ties::unguarded`); `Lower::self_contained` and `Lower::cold_message` in `lower.rs` |
| A large struct's default built in place | `Gen::default_except` (the `__o` form) and `Gen::in_place_defaults` in `glue.rs`; `Lower::bind_local` in `lower.rs` |
| `DZ_UNUSED` on a parameter or local the C never names | `print_marked`, `mark_unused`, `c_identifiers` in `lower.rs`, run from `Lower::function` and `Lower::parallel_for`; `DZ_UNUSED` in `runtime.rs`; the warning flags in `crates/dz/src/cbuild.rs` |
| `^T` as `T const*`, and the casts where one becomes a reference | `Gen::c_ty` and `mangle` in `types.rs`; `Lower::as_reference`, `through_read_only` in `lower.rs` (the receiver in `Lower::call`, the `Ptr` arms of `or_expr` and `if let`, `ExprKind::Ref`) |
| A struct compared whole, as one `uint64_t` | `Lower::compares_whole`, called from `Lower::binary` for `&&` in `lower.rs` |
| The model for each missing piece | `crates/dz_cpp/src/lib.rs` and `runtime.rs`; `std`'s natives in `dz_native.cpp`, emitted beside the C++ |
