# 16. Code generation

> Dazzle has two backends, C and Cranelift (D-0145). The C backend is the one there is: its
> output is standard C11, built by any C compiler, clang, GCC, MSVC or TCC, a fast one such
> as TCC for a debug build and an optimising one for a release build. The Cranelift backend
> is planned: code generated inside `dz` for faster builds, and a JIT for hot reload
> (T-0343). Both lower from the same form, so neither changes what a program means.

## 16.1 Output layout

```
build/
  c/
    dz_rt.h             the runtime (§16.4), identical in every project
    dz_rt.c
    engine.c            module "engine": its types, and every function it declares
    engine.inst.c       the bodies of the generic instances "engine" is first to need (§8.4)
    game.c
    game.inst.c
    std.c               the standard library, a module like any other
    std.inst.c
    dz_glue.c           the static type table (§13), and what each type is dropped and
                        defaulted by
    obj/                one object per file above, and per vendored library source (§15.1);
                        in obj/dz/, what the build recorded (§16.6)
    bin/
      game.exe          the program
    test/               `dz test`'s own build, the same shape again (§19 M14)
    bench/              and `dz bench`'s (§19 M15)
    web/                and a build for the web's, `--target web` (§12.10)
```

**`build/c/` holds only directories `dz` names itself**, which is why the executable is in
`bin/` rather than beside them. A module named `bench` would otherwise produce the *file*
`build/c/bench`, which is exactly the directory `dz bench` needs — and the build fails with
"Not a directory" on every platform whose executables have no extension.

One file per module, with no header of its own: each file declares the types and functions
of other modules it uses at its top, so editing one module's body never makes another
module's file change. A generic instance's type is declared in each file that uses it, so a
`Buffer<f32>` used by three modules is one type. Its method bodies are defined once in the
whole program, in the `.inst.c` of the first module that needs it, the standard library
first. A body written `#[inline]` (§12.8) is copied, as a `static` function, into every
file that calls it, so it can be inlined; so are, in an optimised build, a constructor that
only stores its arguments, a function whose parameters have defaults, and a small function or
method, one of fewer than 40 expressions as written, generic or not, but for the standard
library's own functions that are not generic. The C compiler decides whether to inline those:
they are copied `inline`, not always-inline. A library's one-line methods are then inlined
without `#[inline]` on each, as a C++ library's in its headers are.

## 16.2 Readability of the output

The generated C is meant to be read. Field and function names survive; only generic
instantiation and module scoping are mangled.

```dz
pub struct Transform {
    position: Vec3
    pub fn matrix(&self) -> Mat4 { ... }
}
```

```c
struct engine_Transform {
    math_Vec3 position;
    math_Quat rotation;
    math_Vec3 scale;
};

math_Mat4 engine_Transform__matrix(engine_Transform* self);
```

A type is `<module>_<Name>`, and a method `<module>_<Type>__<method>`. An instantiation
adds how many type arguments it has and their names, `engine_Buffer_1_f32`. Mangling is
deterministic and readable in a profiler.

## 16.3 Source mapping

Every emitted statement carries a `#line` directive pointing at the `.dz` source:

```c
#line 42 "/home/ada/game/src/gameplay/player.dz"
    self->health -= damage;
```

Consequences, all of which matter more than they sound: breakpoints land in `.dz` files,
call stacks show `.dz` line numbers, a C compiler error that slips through Dazzle's checks
points at your Dazzle source, and profilers attribute samples to Dazzle lines. `std`'s own
lines name copies of its sources in the per-user cache (§16.6), so stepping into
`List::push` opens it. `[DECIDED]`

`dz build --no-line-directives` turns this off when you want to debug the generated C
itself.

## 16.4 The runtime

`dz_rt.h` / `.c` is the entire Dazzle "runtime", depending on nothing but the C standard
library and, for threads, files and the clock, the operating system's own calls.

It contains: `dz_panic` (message, `SourceLocation`, stack trace in debug), the bounds-check
helper, the arithmetic helpers (division by zero, shifts, float-to-integer conversion, and
the checked and saturating integer methods), `SourceLocation`, slice and `&str` layouts,
the formatting `error(…)` writes into static storage (§9.2), and the natives of the
standard library: the bodies of its `extern fn`s, which read the clocks and the file system
and start threads (§7.2, §22). Everything else formats through the standard library's
`Format` (§12.9).

There is no allocator in it beyond the C library's, no I/O beyond what `std`'s natives ask
for and a panic message to stderr, and no global constructors. `[DECIDED]`

## 16.5 Compilation flags

The generated code is required to build cleanly with:

```
-std=c11 -fno-strict-aliasing -fno-finite-loops -Wall -Wextra
```

and, under MSVC's `cl.exe`, with `/std:c11 /experimental:c11atomics /utf-8 /W4`. It is
standard C11 with no GNU extension it cannot do without, so TCC builds it too, with its
defaults. What C leaves undefined and safe Dazzle could otherwise reach (§1.1) is defined by
the generated code itself where it can be, and by the flags where it cannot:

- Signed arithmetic wraps, as §5.1 requires, by being done in the unsigned type and cast
  back, which every optimiser turns into the one instruction; an 8- or 16-bit operand is
  widened to `uint32_t` first, since C would compute it as an `int`. No flag is needed, so
  it is the same under every compiler.
- A loop with no side effects runs as written. C11 lets an optimiser assume such a loop
  ends, and clang deleted `while x < 10 {}` with `x` unchanged, carrying on past it.
  `-fno-finite-loops` says not to; under MSVC, which has no such flag, the loop starts with
  a compiler barrier.
- `-fno-strict-aliasing` reads memory reached through a pointer cast (`unsafe`, §10.6) as
  the type the pointer names, rather than letting the optimiser assume two types never
  share memory. MSVC does no type-based alias analysis.

`-fno-finite-loops` needs clang 12 or GCC 10. A vendored C or C++ library is built without
these flags, with the semantics it was written for. What else the emitted C relies on, and
how each case C leaves undefined is ruled out, is in the audit in `docs/testing.md`.

An optimised build (`--release`, `--shipping`) adds link-time optimisation to Dazzle's own
code, so a call from one module into another can be inlined at link time; a vendored library
keeps its recipe's flags. A shipping build takes `-flto=auto`, and so does a release build
with GCC. A release build with clang takes `-flto=thin`, which optimises module by module on
every core and keeps what it did in the cache: an edit to a large project then links in
seconds, for a program that can run some percent slower than a shipping build's. Under MSVC
it is `/GL` and `/LTCG`. A toolchain whose linker cannot do it (clang whose system linker
has no LLVM plugin, for one) gets the build without it and a note saying so, and `dz`
remembers that for that compiler and those flags. `#[inline]` (§12.8) inlines every call in
an optimised build: its body is in every file that calls it, and written always-inline.

**Which compiler builds it is the project's choice, and the command's.** `dz` drives an
ordinary C compiler, and any that takes those flags will do — a console SDK's compiler as
much as `clang` or `gcc`. Four places may name one, and the nearest to the person running
the build wins: `--cc <compiler>` on the command line, `DZ_CC` in the environment, `cc` in
the manifest's `[build]` table, and `cc` in `[build.target.<os>]` for a single platform.
With none of them a debug build uses the TCC shipped with `dz`, and an optimised build the
first of `cc`, `clang` and `gcc` on the path, then the native MSVC toolset on Windows. A
compiler named explicitly is **not** probed first: if it is not there the build fails saying
so, rather than quietly using another one. `[DECIDED]`

**A C++ compiler is needed only for C++.** It builds the C wrappers over an imported C++
header (§15.6) and a vendored library's C++ sources (§15.1), and links a program that has
either. It is named the same four ways, `--cxx`, `DZ_CXX`, `cxx` in `[build]` and in
`[build.target.<os>]`; with none of them it is the C compiler's own C++ driver (`clang++`
for `clang`, `g++` for `gcc`, `cl` for `cl`), else the first of `clang++`, `g++` and `c++`.
`cpp_standard` in `[build]` is the C++ standard those are compiled against, `c++17` unless
it says otherwise.

```toml
[build]
cc = "clang"                    # what this project is known to build with

[build.target.linux]
cc = "gcc"                      # except here
```

**Indexing costs one compare.** A bounds check is the comparison, written in place, and a
call to `dz_panic_bounds` only when it fails: the cold path, marked as never returning, so a
game stays playable in a debug build.

## 16.6 Incremental builds

Dazzle writes a generated file only when its contents change, and compiles each generated
`.c` to an object of its own, compiled again only when its text, or a header it includes, or
the flags, have changed. A one-line change in one function rewrites one `.c`, and the C
compiler rebuilds one file. The bodies of the generic instances a module is the first to
need are a file of their own, `<module>.inst.c`, with temporaries numbered apart from the
module's own code, so an edit to one of the module's bodies leaves that file as it was and
it is not compiled again. A debug build links with `mold` or `lld` where one is installed
and the compiler can use it, since the link is then the largest part of an edit; otherwise
with the system's linker.

**A build with nothing changed does nothing.** A successful `dz build` or `dz run` records
what it read, in `build/c/obj/dz/build-<key>.stamp`. The key is what the build was asked
for: the `dz` executable itself, the options, the compilers, the project as the command line
named it, and the environment variables that change a build. A different `dz` is a
different build, since it may generate different C from the same source. The inputs are:
- every manifest and source file, and each source pattern expanded again, so a file added
  or removed counts;
- every file a header import read, and every file each library object was compiled from,
  the system headers included;
- every CMake library's source tree;
- the C compiler the name resolves to;
- the executable.

The next build with the same key checks these first, by size and time, and by content
where a time is too recent to trust. When all of them hold, it prints the warnings that
build printed and stops, without analysing anything; `dz run` runs the program.

**An edit finishes only the modules it can affect.** A build also records each module it
lowered, and keeps the pieces every file was put together from. The next build reads the
whole program and checks its types as before. It then checks ownership, instantiates
generics and lowers to C only the modules whose own sources changed, or which depend on one
whose *interface* changed: its declarations, constants, defaults, and generic and trait
bodies, but not the body of a plain function, which only its own module's C holds. As in C,
an edit inside a function body is then compiled again in its own module alone. What
placement decided for each body is compared too, since it can carry a callee's body into its
callers, and so is what a module's callers' C reads of it beyond its signatures. The other
modules' pieces are taken from the last build, and their warnings are printed from their
records, so the result is the same C a build of the whole program writes.
`DZ_INCREMENTAL=verify` checks that, and `DZ_INCREMENTAL=0` lowers every module.

**The runtime and `std` are compiled once for every project.** Their generated files are the
same in every program that imports no header of its own, so their objects live in a
per-user cache rather than in `build/`: `$XDG_CACHE_HOME/dazzle` or `~/.cache/dazzle` on
Linux, `~/Library/Caches/dazzle` on macOS, `%LOCALAPPDATA%\dazzle` on Windows, or wherever
`DZ_CACHE_DIR` names. A new project, or a build from clean, starts with them already built,
as a C program starts with its standard library already built. Each object's folder is
named for the text it was compiled from, the compiler and its flags, so a setting that
changes them (`--track-memory`, another compiler) gets a folder of its own and a stale one
is never used. The folders no build has used for a while are removed.

The same cache keeps what each import of a C or C++ header produced (§15.1), so a build does
not parse `stdlib.h`, or a library's headers, again while none of the files they read has
changed, and the compiled wrappers over each C++ header (§15.6), so a header is wrapped and
compiled once, not on every build that calls a function of it it had not called before.

## 16.7 The profiler

**`--profile` times every function the program runs** and writes a report as it ends, with
no other tool: `dz run --profile`, `dz build --profile` and `dz test --profile`, with
`--release` for an optimised build's profile. The build puts an entry and an exit around
each function's body, a read of the processor's cycle counter and a few stores into a table
of the thread's own, and turns on the standard library's `PROFILE` flag (§12.10). Without
it, nothing of the profiler is in the program. `[DECIDED — T-0442]`

- **What is timed.** Every function, method, constructor, copy, drop and closure, but one of
  under 40 expressions, or one marked `#[inline]` (§12.8): the C compiler inlines those, and
  their time is their caller's, as it is in the program the profile stands for. The
  program's `main` and each `#[test]` are timed whatever their size, so a run's total is
  theirs. Every way out of a function is timed: each `return`, the end of its body, a `!->`
  failure.
- **Own time and total time.** A function's own time is its body's, less what the functions
  it called took; its total is with them, counted once in a recursion. Each call costs its
  caller a few nanoseconds of timing, which is measured as the report is written and left
  out of every time; what is left of it is in the times of functions called millions of
  times.
- **The report.** The program writes `build/profile/<name>.json` as it ends, or as it panics,
  so the run that crashed is the one reported; `DZ_PROFILE_OUT` names another file. It holds
  the run's wall time, its peak memory and page faults, its threads, and each function's
  calls, own and total time, added up over every thread, by its Dazzle name, file and line.
  `dz run` and `dz test` then write it as text beside it, `<name>.txt`, the functions ranked
  by own time and by total, and print the top of it; `dz profile <file.json>` prints one
  again. `dz test` adds up the profiles of its tests, each a run of its own.
