# The Cranelift backend — T-0343

Part of the build log in `docs/log/` — what was built and decided, kept as the record. Open work is in
`docs/tasks/`; nothing here needs reading to decide what to do next.

## A whole program on Windows x64 (T-1060; 2026-12-24)

`dz run --backend cranelift`, in a `dz` built with the feature, compiles a program that calls no C
library and links it with the TCC it ships with. It was meant to be a thin slice, integers first and
structs after. Reading what `dz_c` writes made the slice the whole of the language at once: a drop, a
region or a trait object is nothing new to a backend that reads calls, structs and pointers.

**It reads C** (D-0220, open), which is not what was hoped of the lowering. `dz_c`'s tree is of C text
at its leaves and its helpers are text altogether; only the piece, one function or type by its
name, is data. So names are looked up as they are met, from `main` on: a type is declared when it is first
named and read when something looks inside it, and what nothing reaches is never read. The reader takes
the C `dz_c` writes and no more, and the preprocessor just what `dz_rt.h` needs, so that the header's
inline functions are compiled with the program from the one copy there is.

**ELF on Windows.** TCC's objects are ELF on every system and its linker reads nothing else, so
Cranelift is told Windows' calling convention and ELF's file format. Thread-local variables have no
relocation the two agree on: the runtime's shim (`rt.c`) hands a function its thread's block of
statics, and the place of its trace frames.

**A stack overflow crashed without a word** at first. Windows calls the runtime's filter only after it
walks the stack to its end, which it does by each function's entry in `.pdata`; a function without one
is taken for a leaf and the walk ends in nothing. All functions begin with the same two instructions, so
one description serves them all.

**Mistakes the corpus found**: parameters kept in the frame shared their room with temporaries from the second
statement on, as the parameters belonged to no block; and `round` is not in the `msvcrt.dll` TCC links,
where its header has it inline, so `<math.h>` goes through the shim.

## The verifier runs in every test (T-1240; 2026-12-25)

A debug `dz` refused twelve programs a release one built. Cranelift's verifier was on under `debug_assertions` alone, and it was
right: the block after an `if` that returns from both branches, at the end of a function, was jumped to by dead code and never had
an instruction. Cranelift drops dead blocks after verifying, so no machine code was wrong. The test now asks for the verifier.

## C and C++ libraries (T-1061; 2026-12-31)

The programs refused until now all used one. Most of a header is known already: libclang laid out its structs and gave its
functions' types, so the backend looks both up by C's name, as it does the program's own.

**What a name is, only C knows.** `RLAPI Color Fade(…)` may be a function of a DLL, a `static inline` one or a macro of another name, and
`RAYWHITE` is a value only a C compiler can make. Rather than ask the importer for each, the program's object names nothing
of a header's. A generated C file over the headers holds a pointer to each function used and a function for each variable and
macro, and TCC, which already links the program, compiles it. The cost is a load at each call into a library.

**It checks itself.** The same file asserts the size of each struct used and where its fields are, so a layout read
wrongly fails the build. C++ classes were held to theirs already, by assertions the C backend writes, which the reader now
obeys: `cpphazards` failed on one, for a `#pragma pack` that was skipped.

**Casts in the header's own spelling** (`(vec4 *)`) are for the C compiler, and their names are nowhere in what was
imported. A name met only there is a type nothing looks inside.

The programs' output matched at the first run. Images are what was compared for the rest: raylib's window and a
seeded ray tracer, the same bytes through both backends.

## An edit makes again only what it changed (T-1062; 2026-12-31)

**The slow part was not the one expected.** The plan was to keep Cranelift's output; but its eight threads waited on the one
that reads the pieces' C and lowers it, 235 ms of 254. What is kept is therefore found before a function is read, by a
hash of its text and of what its words name.

**The object stays a clean build's, byte for byte**, as each kept function asks again for what it names, in the order it
did. That is what makes it testable: any difference is a mistake, wherever it is.

**The first version was slower than none.** The list of what the function being lowered asks for was also written while
kept ones were put in and tables were made, never emptied, and searched at each: 416 ms. Only a function being lowered has
one now.

**Two rules were too kind**, and random edits found both within minutes: a name not known to be the program's was taken for the
runtime's. It is the other way about now. The task has the two edits.

## A debugger sees the program (T-1063; 2026-12-31)

**The task said `gimli`, and value labels.** Four small sections were less to write than a dependency is to carry, and TCC's own debug
information showed which relocations its linker takes. Value labels say where Cranelift has a value from one instruction to the
next, which is a list for each variable to keep, move and write. A variable is written to the frame each time it is set in its
place: it is always there, and no list is needed.

**What it says is better than C's in two ways.** It has the names the program has: a second `v` is `v` and not `v__1`, and a caller is
`game::Player::hit`. And the compiler's temporaries are not among the variables. A second `count` was at first taken for one, its C name being `count_1`,
and so was a program's own `t_1`. In the C these are `count__1` and `t_1__0` now, which no temporary is called.

**A breakpoint on a function** stops where the second row of its lines begins, so there is one where its parameters are where a debugger
looks for them, though it be on the line of the first.

## Linux and macOS (T-1064; 2026-12-31)

**What differs is mostly how a struct crosses a call**, and there are three more ways of it beside Windows': the task has each. The rules count registers,
and Cranelift counts them for itself and by its own rules, so where the two would differ the count is made here and
arguments that nobody reads use up what is left.

**Tried on Windows first.** Cranelift makes code for any system it knows, so a `dz` changed for the purpose wrote each program of
`tests/run` as an object of each of the four, and LLVM's linkers made a library of each. That holds the code to Cranelift's
verifier and the relocations to a linker, but runs nothing: CI does, on each system.

**The first run on Linux** found one mistake of the backend's in 468 programs, on x86-64 and on ARM: a C struct inside a C struct has its fields only
once something asks for them, and what chooses registers looked in it before. It saw nothing there, and took a float's register.

**On Linux the system's compiler links, not the TCC a release ships** (T-1064), found by CI's first whole run there. TCC passes a struct with an integer
and a float in it by a rule of its own, and reaches a thread's own variables wrongly from a shared library, which every `dz dev` runs. gcc took the
same time over all of `tests/run`, so nothing was given up. `dz dev` through C had the second fault too, and takes the system's compiler now.

## In every `dz` (T-1595; 2026-12-31)

The feature `cranelift` is on by default, so releases, CI and `cargo build` have it, and CI's own tests of everything else run debug builds through it
wherever a user's would. The `dz` that the website's playground runs is without it, by its target and not by a flag, as a page has no machine code
to run and nobody building it should need to know. A release's smoke test asks for a build by each backend and looks at which made it.

## A reload keeps what it knew (T-1611; 2026-12-31)

A reload of 50 modules went from about 400 to about 350 ms, by not doing again what the last one did: the compiler that stays has the last
build's pieces in memory, walks what is kept once, asks who reaches a moved instance from that instance back, and makes the 15 thousand texts, places and trace names of
such a program without reading them as C. Two guesses about where the time went were wrong, and timers in each step showed where it did go.

## Debug builds that run faster (T-1067; 2026-12-31)

A sampler of where programs spend their time said what to do, and it was not what the task had guessed. The runtime's small functions, which were
to be inlined, were 5% of it. What a debug build does to say where a panic was, linking a frame in each function, was far more: the call that finds
the thread's top frame alone was 8 to 15%. On Windows it is now four instructions, and a function whose frame nothing could read links none, which is every
one that calls nothing, or calls only where it fails. A constant that C has as a function is the number it gives.

Together, `astar`, `json` and `nbody` take four fifths of the time they took, and `game_frames` half. **Inlining was tried and left out**: 11% on its own, for functions made
again wherever a small one is used, which is what makes a reload slow. Its first try crashed, by a mistake in Cranelift's own inliner that the
task describes.

## What the TCC on Linux would pass wrongly (T-1612; 2026-12-31)

CI's Cranelift job on Linux had found that TCC there hands `{ bool, double }` to a function by rules of its own, which 0.6.0 has too. A program calling
a library that another compiler built got wrong values, and nothing said so. The importer knows each struct's layout, so `dz` now knows such a function when it
sees one and takes the system's compiler for that program.

## An edit writes what it changed (T-1616; 2026-12-31)

A line changed in one of 100 modules took 802 ms to build and takes 555; a reload of it took 562 and takes 435. Cranelift's part was never the reason it was no faster than TCC:
`dz` wrote all it keeps for the next build again each time, 46 MB, and read it back on the one core that was also analysing. Both are now done beside the work, and what did not
change is not written. A sampler of `dz` itself found what the timers of its steps hid, such as 14 ms of every build spent looking for a C++ compiler nothing would use.

**A build stopped part-way** is what makes this delicate. The records of what changed are removed before the store is, and the store is two files, so the second is removed before
the first is replaced: a build that finds one without the other lowers every module.
