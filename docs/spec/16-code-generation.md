# 16. Code generation

> Dazzle has two backends, C and Cranelift (D-0145). The C backend builds every program: it
> emits standard C11, which any C compiler builds (clang, GCC, MSVC or TCC), a fast one such
> as TCC for a debug build and an optimising one for a release build. C++ headers are reached
> through `extern "C"` wrappers `dz` writes and compiles (§15.6, D-0146), so the program
> itself is C throughout. The Cranelift backend makes the machine code inside `dz`, with no C
> compiler run on the program. **A debug build is made by Cranelift** where it can
> build the program, and through C otherwise, which a note says; a release build, and any that names a C
> compiler or `--backend c`, is made through C (D-0285). A C compiler links it and builds its C
> libraries: on Windows the TCC shipped with `dz`, elsewhere the system's, and a Linux that has none
> builds through C with that TCC. Both lower from the same checked and
> instantiated program, so neither changes what a program means, and both put it in `build/c/bin/`.

This section describes the C backend: which files it writes (§16.1), what the C looks like
(§16.2), how it maps back to Dazzle source (§16.3), the runtime it links (§16.4), how it is
compiled (§16.5), how a build avoids repeating work (§16.6), and the profiler (§16.7).

## 16.1 Output layout

A build writes one C file per module, plus the runtime and one file of glue, into
`build/c/`:

```
build/
  c/
    dz_rt.h             the runtime (§16.4), the same in every project
    dz_rt.c
    engine.c            module "engine": its types, and every function it declares
    engine.inst.c       the bodies of the generic instances "engine" is first to need (§8.4)
    game.c
    game.inst.c
    std.c               the standard library, a module like any other
    std.inst.c
    dz_glue.c           what is made per type or per program: how each type is dropped and
                        defaulted, the trait tables, the statics, the type table (§13),
                        and C's `main`
    obj/                one object per file above, and per vendored library source (§15.1);
                        in obj/dz/, what the build recorded (§16.6)
    bin/
      game.exe          the program
    test/               `dz test`'s own build, the same shape again (§17.3)
    bench/              `dz bench`'s
    web/                a build for the web's, `--target web` (§12.10)
    profile/            a profiled build's, `--profile` (§16.7)
  web/                  a web build's page: index.html, game.js and game.wasm (§16.5)
  profile/              the profiler's reports (§16.7)
```

**`build/c/` holds only directories `dz` names itself**, which is why the executable is in
`bin/` rather than beside them. A module named `bench` would otherwise produce the *file*
`build/c/bench`, which is exactly the directory `dz bench` needs, and the build would fail
with "Not a directory" on every platform whose executables have no extension.

**A module's file has no header of its own.** Each file declares, at its top, the types and
functions of other modules that it uses. So an edit to one module's bodies never changes
another module's file.

**A generic instance is one type, and its bodies are compiled once.** An instance's type is
defined in each file that uses it, so a `Buffer<f32>` used by three modules is one C type.
Its method bodies are defined once in the whole program, in the `.inst.c` of the first module
that needs it, `std` first.

**Some bodies are copied into each file that calls them**, as `static` functions, so the C
compiler can inline them without link-time optimisation:

- in every build, a body written `#[inline]` (§12.8);
- in an optimised build (§16.5), also a constructor that only stores its arguments, a
  function whose parameters have defaults, and a small function or method: one of fewer than
  40 expressions as written, generic or not, except `std`'s own functions that are not
  generic;
- in a shipping build, also every generic instance the file calls.

The C compiler decides whether to inline these copies: they are written `inline`, not
always-inline, except for `#[inline]` bodies in an optimised build (§16.5). So a library's
one-line methods are inlined without an `#[inline]` on each, as a C++ library's are from its
headers.

## 16.2 Readability of the output

The generated C is meant to be read. Field, function and local names survive; only module
scoping and generic instances change a name.

```dz
pub struct Player {
    pub hp: i32
    pub fn hurt(&mut self, damage: i32) { hp -= damage }
}

pub struct Pair<T> {
    pub a: T
    pub b: T
}
```

in module `game` becomes:

```c
struct game_Player {
    int32_t hp;
};
struct game_Pair_1_f32 {
    float a;
    float b;
};

void game_Player__hurt(game_Player* self, int32_t damage);
int32_t game__max__i32(int32_t a, int32_t b);
```

**Names are built from the module and the Dazzle name:**

| Dazzle | C |
|---|---|
| type `Name` in module `m` | `m_Name` |
| function `f` | `m__f` |
| method `f` of type `T` | `m_T__f` |
| method `f` of trait `Tr`, implemented for `T` | `m_T__Tr__f` |
| an instance: `Pair<f32>`, `max<i32>` | the number of type arguments and their names, `m_Pair_1_f32`; a function's arguments after it, `m__max__i32` |
| a function of an imported C header | its own name (§15.1) |

A name that is a C keyword, or one of the C library's names such as `main` and `free`, gets a
trailing `_`. Names are deterministic, the same in every build, so an edit elsewhere renames
nothing, and they read well in a debugger or profiler.

## 16.3 Source mapping

**Every emitted statement carries a `#line` directive pointing at its `.dz` source**, and so
does each function's definition:

```c
#line 42 "/home/ada/game/src/gameplay/player.dz"
    (*self).health = (int32_t)(((uint32_t)(*self).health) - ((uint32_t)damage));
```

This matters more than it sounds:

- breakpoints land in `.dz` files, and call stacks show `.dz` line numbers;
- a C compiler error that slips through Dazzle's checks points at the Dazzle source;
- profilers attribute samples to Dazzle lines.

A source file is named by its absolute path, so a debugger started anywhere finds it. `std`'s
lines name copies of its sources in the per-user cache (§16.6), so stepping into
`List::push` opens it.

`dz build --no-line-directives` leaves them out, to debug the generated C itself.

## 16.4 The runtime

`dz_rt.h` and `dz_rt.c` are the whole of Dazzle's runtime. They depend on nothing but the C
standard library and, for threads, files, the clock and memory pages, the operating system's
own calls.

The runtime contains:

- `dz_panic` and its variants (a message, a `SourceLocation`, and a stack trace in debug),
  and the bounds-check helper (§16.5);
- the arithmetic helpers: division by zero, shifts, float-to-integer conversion (§10.6), and
  the checked and saturating integer methods;
- `SourceLocation`, and the layouts of slices and `&str`;
- what `error(…)` formats with, into the place its caller gives (§9.2);
- the **natives** of the standard library: the bodies of its `extern fn`s (§7.2), which read
  the clocks, the file system, the process's arguments and environment, start and join
  threads (§22), do atomic operations, and reserve and commit the pages of address space the
  region stack lives in (§14.6);
- with `--profile`, the profiler's timing (§16.7).

Everything else is Dazzle code in `std`. Formatting goes through `std`'s `Format` (§12.9),
and the allocators are `std`'s own (§14.2): the heap is the C library's `malloc` and `free`,
and a region is carved from the pages the runtime reserves.

So there is no allocator in the runtime beyond the C library's heap and the operating
system's pages, no I/O beyond what `std`'s natives ask for and a panic message to stderr, and
no global constructors.

## 16.5 Compilation flags

**The generated code must build warning-clean** with GCC and clang under:

```
-std=c11 -fno-strict-aliasing -fno-finite-loops -ffp-contract=off -Wall -Wextra
```

and under MSVC's `cl.exe` with `/std:c11 /experimental:c11atomics /utf-8 /fp:precise /W4`. CI holds the
MSVC build to `/WX`, with the `/W4` warnings that fire on correct code turned off: an unused
parameter or local, unreachable code after a body that always returns, a guess that a local
may be read unassigned (Dazzle has proved it is not, §6), a declined `__forceinline`, and
division by a constant zero or overflow in a constant that the generated code's own guard
rules out. On Linux, GCC and clang also get `-fstack-clash-protection`, so a
large stack frame faults at the stack's end, where it is reported as an overflow.

**MSVC has a limit of its own on nesting** (its C1061): a function with more than about 120 blocks
inside each other does not build there, and does with the other compilers. An `else if` chain is not
nested, however long.

It is standard C11 with no GNU extension it cannot do without, so **TCC builds it too**, with
its defaults.

**What C leaves undefined and safe Dazzle could otherwise reach (§1.1) is defined** by the
generated code itself where it can be, and by the flags where it cannot:

- **Signed arithmetic wraps in a release build**, as §5.1 requires, by being done in the unsigned
  type and cast back, which every optimiser turns into one instruction (§16.3's example). An 8- or
  16-bit operand is widened to `uint32_t` first, since C would compute it as an `int`. No flag is
  needed, so it is the same under every compiler. **A debug build's sum is a call of the runtime's**,
  `dz_sum_i32` and its like, which panics where the result does not fit; Cranelift makes it the sum
  and a jump. `check_overflow` (§3.1) has a release build make those calls too.
- **A loop with no side effects runs as written.** C11 lets an optimiser assume such a loop
  ends, and clang has deleted `while x < 10 {}` with `x` unchanged, carrying on past it.
  `-fno-finite-loops` says not to; under MSVC, which has no such flag, the loop starts with a
  compiler barrier.
- **Memory reached through a pointer cast** (`unsafe`, §10.6) is read as the type the pointer
  names: `-fno-strict-aliasing` stops the optimiser from assuming two types never share
  memory. MSVC does no type-based alias analysis.

**`-ffp-contract=off` is for the same floats everywhere** (§5.1): without it clang makes `a * b + c`
one step where the processor has one. What `DZ_CFLAGS` holds comes after, so a program that would
rather have the speed is built with `DZ_CFLAGS="-march=native -ffp-contract=fast"`.

`-fno-finite-loops` needs clang 12 or GCC 10. A vendored C or C++ library is built without
these flags, with the semantics it was written for. What else the emitted C relies on, and
how each case C leaves undefined is ruled out, is in the audit in `docs/testing.md`.

**Indexing costs one compare.** A bounds check is the comparison, written in place, and a
call to `dz_panic_bounds` only when it fails: the cold path, marked as never returning, so a
game stays playable in a debug build.

### Build modes

**A build is a debug, release or shipping build**: `--debug`, `--release` or `--shipping` on
the command line, else `optimize` in the manifest's `[build]` table (§3.1), else debug.

| | debug | release | shipping |
|---|---|---|---|
| GCC, clang, TCC | `-O0 -g` (TCC `-gdwarf`) | `-O2` | `-O3 -DNDEBUG` |
| MSVC | `/Od /Z7` | `/O2` | `/O2 /DNDEBUG` |
| link-time optimisation (none with TCC) | none | ThinLTO through clang; GCC's and MSVC's own | full |
| copied into each calling file (§16.1) | `#[inline]` bodies | and small functions | and every generic instance |

- **A debug build is for the edit loop**: it compiles fast and is debuggable by Dazzle line.
- **A release build** optimises, and keeps an edit's rebuild short.
- **A shipping build** optimises the most.

Release and shipping builds are the **optimised** builds. In both, `or unreachable` inside
`unsafe` is assumed never to fail (§9.4), and every call of an `#[inline]` function is inlined
(§12.8): its body is in every file that calls it, written always-inline.

**Link-time optimisation** covers Dazzle's own code, so a call from one module into another
can be inlined at the link; a vendored library keeps its recipe's flags. A shipping build
takes `-flto=auto`, and so does a release build with GCC. A release build with clang takes
`-flto=thin`, which optimises module by module on every core and keeps what it did in a
cache: an edit to a large project then links in seconds, for a program that can run some
percent slower than a shipping build's. Under MSVC it is `/GL` and `/LTCG`. A toolchain whose
linker cannot do it (clang whose system linker has no LLVM plugin, for one) gets the build
without it and a note saying so, and `dz` remembers that for that compiler and those flags.

With GCC, an optimised build also raises GCC's inlining limits and turns on loop unswitching,
which clang already does at `-O2`.

### Which compiler

**Which C compiler builds the program is the project's choice, and the command's.** `dz`
drives an ordinary C compiler, and any that takes those flags will do: a console SDK's
compiler as much as `clang` or `gcc`. Four places may name one, and the nearest to the person
running the build wins:

1. `--cc <compiler>` on the command line;
2. `DZ_CC` in the environment;
3. `cc` in `[build.target.<os>]` of the manifest, for a single platform;
4. `cc` in the manifest's `[build]` table.

With none of them, a debug build uses the TCC shipped with `dz`, and an optimised build the
first of `cc`, `clang` and `gcc` on the path, then the native MSVC toolset on Windows. **A
compiler named explicitly is not probed first**: if it is not there, the build fails saying so,
rather than quietly using another one. A compiler that is named builds all of the program.

TCC keeps the stack aligned to 16 bytes, so where nothing names it, a program with a type of a C
library's aligned further than that is built by the first of the others there is, with a note.
So is one on x86-64 Linux that calls a library built elsewhere, one its recipe gives no `sources` for, where a function
takes or gives by value a small struct that TCC does not pass by the system's rules, such as `{ bool; double; }`.

**TCC cannot build every library**: not one built with CMake, one with C++ sources or compiled
as Objective-C, nor link macOS frameworks, nor on Windows one that is only a C++ header, since
the wrappers over it (§15.6) are C++. In a debug build with such a library:

- **On Windows** that system compiler builds the libraries, each a DLL of its own beside the
  program, and TCC still builds the Dazzle code. An edit then takes as long as Dazzle's own code
  does; a DLL is linked again when its library changes, or the program calls more of it. C++
  libraries that use each other's C++, and the wrappers over them, share one DLL. Memory
  allocated on one side may be freed on the other, with C's `malloc` and `free`; a `FILE*` may
  not cross. Where TCC cannot build a program this way, `dz` says why and does as below: a
  library that calls the program by name, a header TCC refuses, a type aligned to more than 16
  bytes, which TCC cannot keep on the stack. So it does with MinGW's compiler.
- **Elsewhere** the system compiler builds the whole program, with a note saying why.

An optimised build has its libraries inside it, whatever the system.

On Windows, C headers are read with Microsoft's where the Windows SDK is installed. So a
project with a library built with CMake, or in C++, takes a compiler that uses
those: the clang Visual Studio installs, else the first of the three that is not MinGW's,
else `cl.exe`, and MinGW's only where there is no other. CMake sets a library's headers up
for the compiler that builds it, and Visual Studio's C++ headers refuse a clang older than
they were written for, so another choice builds a library the program cannot read.

```toml
[build]
cc = "clang"                    # what this project is known to build with

[build.target.linux]
cc = "gcc"                      # except here
```

`DZ_CFLAGS` in the environment adds flags for the generated code and the link, after `dz`'s
own, and `DZ_LDFLAGS` adds flags for the link alone.

**A C++ compiler is needed only for C++.** It builds the C wrappers over an imported C++
header (§15.6) and a vendored library's C++ sources (§15.1), and links a program that has
either. It is named the same four ways, `--cxx`, `DZ_CXX`, and `cxx` in `[build]` and in
`[build.target.<os>]`. With none of them it is the C compiler's own C++ driver (`clang++` for
`clang`, `g++` for `gcc`, `cl` for `cl`), else the first of `clang++`, `g++` and `c++`.
`cpp_standard` in `[build]` is the C++ standard those are compiled against, `c++17` unless it
says otherwise.

### A window and no console

**A Windows program may open no console window**: `console = false` in
`[build.target.windows]` (§3.1), the root's counts, links it for the GUI subsystem, as a game
or a tool with a window of its own is, in every build mode. Started from Explorer it opens its
own window and nothing else. It has no standard streams then, so what it prints goes nowhere,
and **a panic is shown in a message box** as the program ends, and given to a debugger; started
with its streams, as `dz run` and a terminal that redirects them start it, it prints to them
as any program does. Its C is entered through a `WinMain` that runs `main`. Only Windows has
the key: anywhere else it is an error, as is a value that is not `true` or `false`.

### The web

**A web build (§12.10) is compiled by Emscripten's `emcc`**, found on the `PATH` or in the SDK
`EMSDK` names, or named by `--cc`; `DZ_CC`, `DZ_CXX` and `cc` and `cxx` in `[build]` name the
host's compilers and are not read. `dz` does not carry Emscripten: without it, `dz build`,
`dz run` and `dz fetch` for the web say how to install it, and `dz check` and `dz c` need
none. The C++ compiler is `em++`. The flags are clang's above, but for
`-fstack-clash-protection`, since WebAssembly's stack has no guard page, and for link-time
optimisation, which a web build does not do yet. A vendored library and the wrappers over a
C++ header are compiled with `-fexceptions`, so a C++ exception becomes a panic (§15.6) there
as elsewhere.

**It links into a page**, `build/web/index.html` with the program's `<name>.js` and
`.wasm`, which any web server can serve as it is and a host such as itch.io takes as the
folder, zipped: the page shows the program's canvas and nothing else, and says what a panic
said if the program stops. Its memory grows as the program needs it, its stack is 1 MiB, and
a game's loop that never returns still lets the browser draw, through Emscripten's Asyncify,
so a desktop game builds for the web unchanged. A game that hands the browser its frame
function itself, under `#if OS_WEB`, turns Asyncify off with `asyncify = false` in
`[build.target.web]`, the root's counts, and gets a smaller and faster page: a fifth less
code for a small program. A debug build checks each
function's frame against the stack's end, so an overflow is reported, and its page keeps its
functions' names, which a panic's stack shows, but not the C's debug information: Asyncify
rewrites that with every function, which tripled an edit's rebuild, and lines are debugged
in the desktop build. An optimised build is optimised as it is linked too, at the level its C
is, which halves a page or better. **`dz run --target web`
serves the page** on `127.0.0.1`, from port 8000, and opens it in the system's browser. The
page's `.js` runs under Node too, which is how a program's output is tested.

**A program's files go with it**, on every target. `files` in `[build]` (§3.1), the root's
counts, names the files and folders, relative to the manifest, that the program reads through
`File` and `Directory` (§14.4) at the same relative paths: `files = ["assets"]`, and
`File::read_text(&Path("assets/levels/1.txt"))`. A path out of the project, or one that is not
there, is refused. A desktop build copies them beside the program, so the folder the program
is in is the whole program, ready to be zipped. Only what changed is copied, after every
build, one with nothing to compile too; what an earlier build copied and the project no longer
names is taken away, and what the program itself wrote there, a save, stays. **A program that
names `files` starts in its own folder**, before `on start`, so it finds them however it is
started: by `dz run`, a double click, a shortcut, or a terminal in another folder. One that
names none starts where it was started, as a tool that reads the paths it is given must.

**A page reads and writes files as a desktop program does**, through `File` and `Directory`
(§14.4), at the same relative paths: its working folder is `/`. What it reads at start is what
`files` names, packed beside the page as `<name>.data`, which the page downloads before
`on start`, showing a bar of how much has come. **What it writes outlives the tab**: every file closed or
flushed after a write, every file and folder removed or made, is kept in the browser's
IndexedDB and is there again before the next run's `on start`, over a preloaded file of the same
path. Nothing is kept where there is no IndexedDB, under Node, and a write the tab is closed
during may be lost.

**A page has threads when its program starts one** (§22): one whose code can reach `spawn`,
`parallel` or `parallel for` is built with Emscripten's threads, on Web Workers sharing the
page's memory, and one that cannot is built without, and runs on any host. A threaded page
needs memory shared with its workers, which a browser gives only to a page served isolated
across origins, with `Cross-Origin-Opener-Policy: same-origin` and
`Cross-Origin-Embedder-Policy: require-corp`: `dz run --target web` sends both, `dz build`
says so, and a page served without them stops before `on start`, saying what its host must send.
Its workers are made as it starts, four more than the machine's cores, so a thread starts at
once as on the desktop; a thread started while every worker runs one is refused, and `spawn`
panics (§22). A thread a C library starts itself is not seen, and its library is built
without them.

**A header is read for the web** (§15.1): with Emscripten's target and its C library, as
`emcc` reads it, so an imported struct has the layout the page is built with.

## 16.6 Incremental builds

`dz` does as little work as it can for each build: it skips a build with nothing changed,
re-lowers only the modules an edit can affect, and recompiles only the C files whose text
changed.

**Dazzle writes a generated file only when its contents change**, and compiles each
generated `.c` to an object of its own. An object is compiled again only when its text, a
header it includes, or the flags have changed. So a one-line change in one function rewrites
one `.c`, and the C compiler rebuilds one file. The bodies of the generic instances a module
is first to need are a file of their own, `<module>.inst.c`, with temporaries numbered apart
from the module's own code, so an edit to one of the module's bodies leaves that file as it
was, and it is not compiled again.

A debug build links with `mold` or `lld` where one is installed and the compiler can use it,
since the link is then the largest part of an edit; otherwise, and with TCC, it links with
the system's linker.

**A build with nothing changed does nothing.** A successful `dz build` or `dz run` records
what it read, in `build/c/obj/dz/build-<key>.stamp`. The key is what the build was asked
for: the `dz` executable itself, the options, the compilers, the project as the command line
named it, and the environment variables that change a build. A different `dz` is a different
build, since it may generate different C from the same source. The inputs recorded are:

- every manifest and source file, and each source pattern expanded again, so a file added or
  removed counts;
- every file a header import read, and every file each library object was compiled from,
  the system headers included;
- every CMake library's source tree;
- the C compiler the name resolves to;
- the executable.

The next build with the same key checks these first, by size and time, and by content where
a time is too recent to trust. When all of them hold, it prints the warnings that build
printed and stops, without analysing anything; `dz run` then runs the program.

**An edit finishes only the modules it can affect.** A build also records each module it
lowered, and keeps the pieces every file was put together from. The next build reads the
whole program and checks its types as before. It then checks ownership, instantiates
generics and lowers to C only these modules:

- the modules whose own sources changed;
- the modules that depend on one whose *interface* changed: its declarations, constants,
  defaults, and generic and trait bodies, but not the body of a plain function, which only
  its own module's C holds.

As in C, an edit inside a function body is then compiled again in its own module alone. Two
more things are compared, since an edit can reach other modules through them: what placement
decided for each body, since it can carry a callee's body into its callers, and what a
module's callers' C reads of it beyond its signatures. The other modules' pieces are taken
from the last build, and their warnings are printed from their records, so the result is the
same C a build of the whole program writes. `DZ_INCREMENTAL=verify` checks that, and
`DZ_INCREMENTAL=0` lowers every module.

**The runtime and `std` are compiled once for every project.** Their generated files are the
same in every program that imports no header of its own, so their objects live in a per-user
cache rather than in `build/`: `$XDG_CACHE_HOME/dazzle` or `~/.cache/dazzle` on Linux,
`~/Library/Caches/dazzle` on macOS, `%LOCALAPPDATA%\dazzle` on Windows, or wherever
`DZ_CACHE_DIR` names. A new project, or a build from clean, starts with them already built,
as a C program starts with its standard library already built. Each object's folder is named
for the text it was compiled from, the compiler and its flags, so a setting that changes them
(`--track-memory`, another compiler) gets a folder of its own, and a stale one is never used.
The folders no build has used for a while are removed.

`std` is also lowered to C once. A build that would lower the whole program, as the first
build of a project does, takes `std`'s C from the same cache when an earlier build, of any
project, left it there, and neither checks nor lowers `std`'s bodies again. A program that
changes that C, for one by implementing a trait of `std` in a way its bodies answer to, has a
copy of its own. `DZ_INCREMENTAL=0` neither uses nor leaves one, and `DZ_INCREMENTAL=verify`
checks it as it does the rest.

The same cache keeps what each import of a C or C++ header produced (§15.1), so a build does
not parse `stdlib.h`, or a library's headers, again while none of the files they read has
changed. It also keeps the compiled wrappers over each C++ header (§15.6), so a header is
wrapped and compiled once, not on every build that calls a function of it it had not called
before.

## 16.7 The profiler

**`--profile` times every function the program runs** and writes a report as it ends, with
no other tool: `dz run --profile`, `dz build --profile` and `dz test --profile`, with
`--release` for an optimised build's profile. The build puts an entry and an exit around
each function's body, a read of the processor's cycle counter and a few stores into a table
of the thread's own, and turns on the standard library's `PROFILE` flag (§12.10). A profiled
build's C is kept apart from an unprofiled one's, in `build/c/profile/`. Without
`--profile`, nothing of the profiler is in the program.

- **What is timed.** Every function, method, constructor, copy, drop and closure, except one
  of under 40 expressions as written or one marked `#[inline]` (§12.8), in every build. Those
  are what an optimised build copies into each calling file for the C compiler to inline
  (§16.5), so their time is their caller's, as it is in the optimised program, and a debug
  build's profile names the same functions as an optimised one's, though its C compiler
  inlined nothing. The
  program's `on start` and each `#[test]` are timed whatever their size, so a run's total is
  theirs. Every way out of a function is timed: each `return`, the end of its body, and a
  `!->` failure.
- **Own time and total time.** A function's own time is its body's, less what the functions
  it called took; its total includes them, counted once in a recursion. Each call, and each
  drop timed, costs its caller a few nanoseconds of timing, which is measured as the report
  is written and left out of every time. What is left of it shows in the times of functions
  called millions of times.
- **Memory, by line.** Each allocation is charged to the line of the program that was running,
  not to `std`'s: growing a `List` is the line that pushed. A line's report is how many
  allocations it made and of how many bytes, on the heap and in regions (§14.6) apart, a
  block that grows counting as one more; what it held when the program held the most; and
  what it still held at the end. A region's memory is held by the region, under the line it
  opens at, with how many opened there and the most one held. What the program held the
  most is found within a hundredth. Memory a C library takes for itself is not in it, only
  in the run's peak.
- **Leaks.** What is still held after the program's statics are dropped is reported as
  leaked, by the line that allocated it. A run that panicked, called `exit` or left a thread
  running was still using what it held, and is reported so.
- **Drops, by type.** How many values of each struct and union were dropped, and the time
  their drops took: a drop's own, less the drops of other types inside it, and with them,
  where a type inside itself, a tree's nodes, is counted once. An optional, a tuple or an
  array is told as what is in it. A value moved from, or still at zero, of a type whose drop is
  all `std`'s, has nothing to drop and is not counted, nor is a `MutexGuard`, whose drop
  gives a lock back. A region's end is the drop of
  `std::ScopeArena`, or of `std::SharedArena`. A function's own time still has the drops it
  runs.
- **Waits, by line.** The line of the program that locked a `Mutex` (§22.10) says how many
  times it did, how many of them had to wait for another thread, for how long in all and at
  the longest, and the same for each thread. A lock taken at once is only counted: the clock
  is read by a thread that has to wait. Two mutexes locked at one line are one row. The same
  is said, apart, of a line that waited for a `Once` another thread was building, for the
  lock of a channel's queue or of a region several threads share, for a message in `recv`,
  and, at the end of a `parallel` block or loop, for the jobs other threads had not
  finished. The time is in the functions' too.
- **Threads.** For each line that started threads with `spawn`, how many; how long `spawn`
  took, how long until each ran the program's code, and how long it ran; and how long `join`
  waited, with how much of that was after the thread's work was done, which is what joining
  itself costs. The workers of `parallel`, started by the first block or loop that needs
  them and joined as the program ends, are told as that line's.
- **What the program reads while it runs.** `Profile::now()` is what the program has done and
  holds: `time`, `heap_allocations`, `heap_bytes`, `region_allocations`, `region_bytes`,
  `held` and `most_held`. The difference of two is what was done between them, but for
  `most_held`, which is the later one's. `Profile::log(100)` is the log's last hundred lines
  (§12.9), the oldest first, each with its time, thread, level, text and place; the last 8192 are
  kept, or 4 MiB of text. `#profile("physics") { … }` (§12.7) is a zone: what its block takes, however
  it is left, is a row of its own in the report, by name, whichever thread
  and wherever in the program. `Profile::tables()` has the report's tables as they are now, as
  lists: `functions`, `lines`, `regions`, `zones` and `drops`, each with what took the most
  first, and `now.since(&earlier)` is what happened between two of them. In a build without `--profile`
  the numbers are zero, the tables empty and a zone the plain block, so a program needs no `#if`
  around them. (D-0198)

  ```dz
  let before = Profile::now()
  #profile("physics") {
      step(&mut world)
  }
  graph.push((Profile::now() - before).heap_bytes)
  ```
- **The report.** The program writes `build/profile/<name>.json` as it ends, or as it panics,
  so the run that crashed is the one reported; `DZ_PROFILE_OUT` names another file. It holds
  the run's wall time, its peak memory and page faults, its threads, and each function's
  calls, own and total time, added up over every thread, by its Dazzle name, file and line,
  its zones, memory, drops and waits, and the threads it started, the first 256 of each line one by
  one.
  `dz run` and `dz test` then write it as text beside it, `<name>.txt`, with the functions
  ranked by own time and by total, and print the top of it. `dz profile <file.json>` prints
  one again. `dz test` adds up the profiles of its tests, each a run of its own; what was held
  at the peak is then the test's that held the most.
- **The trace.** Beside the report is `<name>.trace.json`, which https://ui.perfetto.dev and
  Chrome's `chrome://tracing` open: a timeline for each thread of the program's zones, its calls
  of 100 microseconds or more, and the log's lines (§12.9). The latest
  131,072 zones, as many calls and 8192 lines are kept, so a program that runs for hours has the
  end of its run, and `dz run` says how much was let go. Its times still have the timing of
  what was called in them. `dz test` leaves each test's beside its own report, in
  `build/profile/test/`.
- **Two runs compared.** `dz profile diff before.json after.json` prints what got slower, bigger
  or more frequent from one to the other, and what got better: the run's totals, then its
  functions by time and by calls, zones, memory by line, regions, drops and waits, in each table
  the largest change first. A function or a type is the same one by its name and file, wherever an edit
  moved it, and a line by its function. (D-0199)
