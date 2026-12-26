# M21: MSVC

`cl.exe` was never refused for a language reason: `dz` spoke only GCC's command line, and
the runtime used GCC's and Clang's builtins. The user put it in 0.3 on 2026-11-18 (spec §19):
T-0254 the runtime, T-0255 the three flags that carry meaning, T-0253 the toolchain, T-0256 a
CI row warning-clean at `/W4`.

## 2026-11-19: the runtime without builtins, the three flags, and `dz` driving `cl.exe`

**The runtime (T-0254).** Every builtin `cl.exe` lacks now has one spelling in
`dz_runtime.h`, chosen by `DZ_MSVC` (`_MSC_VER` without `__clang__`, since clang-cl has the
builtins): `__builtin_*_overflow` became `add_overflows`, `sub_overflows` and
`mul_overflows`, portable checks under `cl.exe` (a 64-bit product is undone by division:
only `checked_mul` reaches it); `popcount` is counted in parallel rather than with
`__popcnt64`, which `cl.exe` emits without checking the CPU has it; `ctz` and `clz` are
`_BitScanForward64` and `_BitScanReverse64`; NaN is `f != f`, since `std::isnan` is not
`constexpr` in C++17; `Random`'s 128-bit product is `__umulh`; `__builtin_unreachable` is
`DZ_UNREACHABLE()`, `__assume(0)`; and `blackbox` escapes its value's address to a `volatile`
pointer behind `_ReadWriteBarrier()`, since a volatile copy did not compile for a struct.
The same pass found `wrapping_mul` on a `u16` was undefined everywhere: both operands are
promoted to `int`, where 65535 × 65535 overflows. It and the others now compute in at least
`unsigned`'s width.

**The flags that carry meaning (T-0255), measured first.** `cl /O2` folded `x * 2 / 2` to
`x` and deleted `while (x < 10) {}`, so both of Dazzle's promises broke under it, and it has
no flag for either (14.38 refuses the undocumented `/d2UndefIntOverflow-`). The user chose:

- signed `+`, `-`, `*` (and on `u8`, `u16`), unary `-` and the compound assignments are
  emitted through the unsigned type **for every compiler**, one instruction on each.
  `-fwrapv` stays on GCC and Clang until the benchmarks show it changes nothing;
- a `while` or `loop` with **no effect**, which calls nothing and stores only into the
  function's locals, starts with `DZ_LOOP_ALIVE()`: `_ReadWriteBarrier()` under `cl.exe`,
  nothing elsewhere. Not every loop, since a barrier would keep `cl.exe` from vectorising.

MSVC does no type-based alias analysis, so `-fno-strict-aliasing` needs no counterpart.

**The toolchain (T-0253).** `crates/dz/src/toolchain.rs` holds everything that differs
between the two command lines, and the build asks it for each flag. `cl` is told by its name;
from an ordinary shell `find-msvc-tools` supplies the native compiler and Windows SDK.
The result is reused within the process. Objects are named by
`/Fo`, the program by `/Fe`, and `cl.exe`'s `/sourceDependencies` JSON stands in for the
make-style depfile, so the object cache and the build stamp work unchanged: a rebuild with
nothing changed is up to date in about 10 ms. LTO is `/GL` and `/LTCG`; debug information is
`/Z7`, in each object, since parallel compiles cannot share one `.pdb`. `cl.exe` writes its
diagnostics to standard output, after a line naming the file, which is dropped. A recipe's
flags are written in GCC's spelling and translated (`-std=c17`, `-include`, `-D`, `-I`, `-w`).
Precompiled headers are not used under `cl.exe` yet: `/Yc` and `/Yu` work differently from
`-include`, and a precompiled header is only ever an optimisation (T-0181).

Two findings on the way, both from building every `tests/run` program with `cl.exe`:

- **NRVO.** Five programs printed one `drop` more than expected, of a value at its defaults.
  A struct literal is built in a lambda that returns a named local, and only NRVO, which C++
  allows but does not require, keeps that local from being moved from and dropped. clang++
  and g++ always apply it; `cl.exe` only at `/O2`, or with `/Zc:nrvo`, which `dz` now
  passes. The generated code still rests on it: T-0260.
- **MSVC 14.50 crashes** (C1001) on a field default `Array<Vec4, 4> cols =
  Array<Vec4, 4>{{Vec4{}, …}}` once the struct is built as a temporary (`Mat4{}.inverse()`);
  14.38 does not. Such a default is now written `cols{{…}}`, which means the same.
- **`0.0 / 0.0`**, a NaN, is refused by `cl.exe` as a constant division by zero (C2124). A
  float divided by a literal zero now goes through `num::fdiv`, which it does not fold.

What was checked: every `tests/run` program, its C++ compiled by hand with MSVC 14.38 at
`/Od` and at `/O2` (those without a C library, which the script did not build); and the
`tests/run` harness with `DZ_CXX=cl`, which found Visual Studio's newest, 14.50, through
`vswhere`: every program passes but `cmake`, which needs Ninja, not installed on that
machine. `dz run --cxx cl` builds and runs debug, release and shipping. Every example builds
but `box2d`, whose own CMake compiles one file with `/arch:AVX2` under MSVC, which a recipe
cannot yet say. Warnings at `/W4` (C4127 constant conditions, C4702 unreachable code, among
others) are T-0256's.

## 2026-11-19 follow-up

The Windows integration run passed on the x64 MSVC 14.50 toolset at `/W4 /WX`, including
the feature matrix, incremental rebuilds, benchmark checksums and every example. Box2D
now uses its upstream CMake project, which applies AVX2 to its wide solver. Its relocatable
pkg-config file also exercises `${pcfiledir}` in the installed header and library paths.
The same example built with Windows clang++. The portable arithmetic regression passed in
debug and release with MSVC, clang++ and g++.

With compiler and SDK paths cleared, automatic discovery built and ran hello-world in
debug, release and shipping modes. A CMake project in a directory containing spaces also
ran with Visual Studio's bundled CMake and Ninja. The Windows CI job runs the program
suite, feature matrix and incremental checks with MSVC. Its first hosted run is pending.

## 2026-12-01: drops that depended on copy elision (T-0260)

`/Zc:nrvo` hid it, and so does `/permissive-` alone on MSVC 17.4 and later, which turns NRVO
on; `/Zc:nrvo-` brought back the five programs' extra `drop`s. Each came from a value the
generated C++ made and the program did not have, returned by name and so moved from unless
the compiler elided the copy.

- A literal that sets its fields one at a time is built where it goes, through a
  `build_tag` constructor every non-aggregate struct and every union now declares:
  `T{::dz::rt::build_tag{}, [&](T& t) { t.id = 3; }}`. It builds `T` from the arguments that
  follow (none: its defaults; `no_payload` and a tag: a variant whose payload is built in
  place) and runs the function on it. An aggregate cannot have one without stopping being an
  aggregate, so one with a field left out and something to drop spells that field's default
  and is built by position. That also took two drops clang++ printed anyway: the field's
  default, destroyed by the assignment over it, and the value assigned, moved from.
- The runtime's `take`, a move of a copyable value and how `drop_static` takes a static, was
  `T v = move(x); leave_empty(x); return v;`. It now returns `static_cast<T&&>(x)` and
  resets `x` in `empty_after`'s destructor, which runs once the result is built.

Every `tests/run` program then printed its `expected.txt` under `cl /Zc:nrvo-` (14.51) but
`cmake`, whose CMake 3.23 cannot parse the path to VS 18's `cl.exe`. The new test
`drops_do_not_depend_on_copy_elision` builds a program with elision on and off, off being
`-fno-elide-constructors` on clang++ and g++ (in C++17 it leaves the elision C++ requires
alone) and `/Zc:nrvo-` on `cl.exe`. What is left is a language question, written in T-0260:
whether a program's own `return l` drops a moved-from `l`.

## 2026-12-01: a returned local is moved (D-0143, r184), which closes T-0260

The user settled T-0260's last question by choosing what §6.4 and §6.5 already said: a
returned local is moved, and its `drop` runs at its defaults. `return_expr` moved a whole
local only when its type could not be copied, so a type with a `drop` and an `impl Clone`
was `return l;`, left to elision: clang++ elided it in a function with one `return` and not
in one with two. Every local that is not plain data is now `return ::dz::rt::mv(l)`.
`drops_do_not_depend_on_copy_elision` gains a function of each shape, and fails without the
change; no `tests/run` program printed anything different. `/Zc:nrvo` stays, for the shape
of the code, but no output rests on it.

The move is written only where something could tell: where destroying the reset local runs
code of the program's own (`drops_silently`). A `String` or a `List` returned is left to
C++ and still built in place; in a `!->` function every local that is not plain data is
moved, since `Res<T>::good(l)` would copy it. A first version moved there only what was not
silent, and `--track-memory` caught the copies as leaks in three programs. Measured with
callgrind on every bench program, clang++ and g++, against the compiler without the change:
the same output, and the same instructions to a few dozen in millions.

## 2026-12-01: `-fwrapv` taken out (T-0255)

T-0255's last step, the benchmark run before `-fwrapv` went. With `-fno-wrapv` after
`dz`'s flags, every bench program printed the same on clang++ and g++, and its instructions
were the same to a few dozen in millions but for `roguelike_frames`, 1.5% fewer on clang++
without the flag, and `nbody`, 0.2% more. Every `tests/run` program then ran clean built by
clang++ with `-fsanitize=signed-integer-overflow` and no `-fwrapv`, so nothing generated
or in the runtime still leaned on it. It is out of `generated_code`; spec §16.5 says how
arithmetic wraps without it. `roguelike_frames` had stopped compiling as the roguelike grew,
which nothing but the bench scripts would have shown, and is fixed.

## `#[inline]` forces inlining under `cl.exe`, and the C output held to `/WX` (T-0353, 2026-12-05)

- **`DZ_INLINE` was a hint under MSVC.** It became `__forceinline` only where
  `__OPTIMIZE__` was defined, and `cl.exe` never defines it. Now an optimised MSVC build
  passes `/DDZ_OPTIMIZE` (`cbuild.rs`), and the runtime tests that under `_MSC_VER`. GCC
  and clang keep `__OPTIMIZE__`, which a user's `DZ_CFLAGS=-O2` on a debug build also sets.
- **C4714 is off**, "`__forceinline` function not inlined". A body that reaches itself is
  never marked, but `cl.exe` may still decline one, and that is no fault in the program.
- **The C output under `/WX`.** CI's msvc row held the C++ output to `/WX`. Once it held
  the C output to `/WX` too (T-0342), MSVC's C4701 and C4703, "potentially uninitialized
  local variable", fired on a struct assigned in every `case` of a `switch`. Dazzle's own
  check has proved such a local assigned before any read (spec §6), so they are off as well,
  beside C4100, C4189 and C4702.
- **The bounds checks are inlined at `-O0` again.** The C runtime's `dz_index` and
  `dz_check_range` were plain `static inline`, where the C++ runtime's access helpers were
  always-inline for a debug build's frame rate (`m0-m4.md`). They are `DZ_ACCESS` now.
  The test that held this compiled the C as C++, matched C++'s mangled names, and so held
  nothing on Linux; it now reads the C's own assembly.
- **Tested:** `inline_forces_every_call_in_an_optimised_build` also runs where `DZ_CC` is
  `cl`. It builds the release under `/WX` and reads a `/FAs` listing for a call to the
  forced `twice`. That branch runs only on CI's msvc row, not on the Linux machine this was
  written on.

## The hazard probes on Windows: a constant cast, and `size_t` by a using-declaration (2026-12-06)

`cpphazards` and `hazards_arith` (T-0369, T-0370) landed while every CI run was cancelled by
the push after it, so the windows and msvc rows first ran them at `323e05b`, and both failed.

- **C4310, "cast truncates constant value".** `300 as i8` was written `(int8_t)300`, and a
  `u8`'s `255 + 1` `(uint8_t)(255u + 1u)`: MSVC warns on a narrowing cast of a constant
  that does not fit, and `/WX` makes it an error. `dz_c` now folds integer arithmetic on
  literals alone (`folded_int`: `+ - * & | ^ << >>`, negation, `~` and integer casts) to the
  value it wraps to, and writes that. Division and remainder are left to the runtime, which
  names where they panic.
- **`size_t` was `u64` on Windows.** MSVC's `<cstddef>` gives `std::size_t` as
  `using ::size_t;`, and clang marks a type reached that way with a `UsingType` sugar
  libclang does not expose. The importer took its canonical type, `unsigned long long`, and
  `let s: usize = hz::huge_size()` was DZ0501. An unexposed type is now matched by its
  spelling's last name first. `a_size_t_reached_through_a_using_declaration_is_usize` pins
  it with a header of its own, so it holds on Linux as well.
- **C4756, "overflow in constant arithmetic", is off,** beside C4723 and for the same
  reason. With the casts gone, `hazards_arith`'s release build reached the link, where `/GL`
  carries `INT64_MIN / -1` and `1e20 as i32` into `dz_div_*` and `dz_f2i_*` and folds the C
  operation in the branch the helper's guard rules out. The warning named a line of
  `std::String` inlined beside it, not the arithmetic.

## 2026-12-10: the command line split without shell32 (T-0537)

Every small program of the Windows benchmark table peaked about 3 MiB above its C++ half, and
a hello world at 6.4 MiB against C's 3.8. The runtime called `CommandLineToArgvW` for
`Process::args`, and that is shell32's: loading shell32 maps a chain of system libraries
whose pages count in the peak working set, for every program, read or not. A C hello world
that calls it peaks at 6.4 MiB as well.

The runtime splits the UTF-16 command line itself, `dz_split_command_line` in
`crates/dz_c/src/runtime.rs`, as Rust's standard library does. It was checked against
`CommandLineToArgvW` on two million random lines of quotes, backslashes, spaces, tabs and
non-ASCII text, with no difference, and `process_arguments_environment_and_exit_code` now
passes quotes, backslashes before a quote and at the end, a tab and an empty argument. With
clang, GCC, MSVC and the bundled TCC the program imports no shell32, and TCC's link no longer
names it. A hello world peaks at 3.8 MiB.

## A function with a result that only panics is not `noreturn` for msvc (T-0713; 2026-12-16)

A function whose body cannot return is `DZ_NORETURN` in C (T-0240), and that held for one
with a result too, `fn none_yet() -> i32 { panic!(…) }`. gcc, clang and TCC take the attribute
on any function; msvc warns that a `noreturn` function has a non-void type (C4646), an error
at `/WX`. Nothing in the corpus had one until `dz bind`'s drafts, whose `#[review]` bodies
are a panic: `a_binding_is_generated_from_a_header` failed on msvc as soon as T-0708 let it
past the `va_list` it had stopped at. Such a function is now `DZ_NORETURN_VALUE`, which msvc
alone (not clang-cl) defines to nothing. What it loses is the attribute on a function that
only fails, so no checked index or other hot path.

## A literal beside an `f32` is an `f32`, and every C statement is on its own line (T-0739; 2026-12-17)

The raylib binding's CI, building its examples with msvc at `/WX`, failed on
`let dir = [time.cos(), -1.0, time.sin()]`: the C was `double t_2 = -1.0;` and then the
`f32` array built from it, which msvc warns narrows (C4244). gcc and clang say nothing by
default. The checker typed the array `[2]f32`, but a literal element kept its untyped type,
which `dz_c` lowers as the default `f64`: a call beside it put it in a local of that type,
and without one it was written `1.0` with no `f`. The array now settles each literal
element on the element type with `settle_literal_arm`, which T-0493 wrote for `if` and
`switch` arms, and which now takes floats and arithmetic on literals as well as integers:
`if k { x } else { -1.0 }` was `e = -1.0;` too. An integer element is range-checked as an
arm is, so `[b, 300]` with `b: u8` is `DZ0502` (r298). A struct field and an argument had
a type to check against already; a tuple with no annotation has no element type, so its
literal is `f64` as §2.5 says.

msvc also named the `print!` two lines down rather than the array: a `#line N` names only
the C line after it, and the array was the third C statement under it. The printer
(`ir.rs`, `Anchor`) now writes the `#line` again before each C statement after the first
that a line becomes, but for what sets the trace frame's line before the next `#line`, and
for a bare `{`. The tests are `a_float_literal_beside_an_f32_is_an_f32_on_its_own_line` and
`every_statement_a_line_becomes_is_on_that_line`.

## A generic's order of floats (T-1209; 2026-12-24)

`dz_float_cmp` gives an `int32_t` and an `Ordering` is narrower, so a generic that returns `a.cmp(b)` of floats
warned under `cl /W4` (C4244). The value is cast to the enum's C type.

## MSVC's limit on nested blocks (T-1210; 2026-12-24)

`cl` stops at 123 blocks inside each other (C1061). It is written in §16.5 and not checked: how many C blocks a construct
opens is the generator's to know.

## A pointer that toolset 14.50 loses (T-1307; 2026-12-26)

Its optimiser reads a map's control pointer from before the call that sets it. Of what stops it, `/d2SSAOptimizer-` costs least that is right: `/Oi-` broke another program.
It is tied to the toolset's number, read from the folder `cl.exe` is in, so a later one pays nothing until a test says it must.
