---
description: What is planned for Dazzle 0.4 and what has landed so far, including C as Dazzle's output, the rest of threads, tools for coding agents, documentation whose examples are checked, a faster editor and a large program.
---

# The road to 0.4

<!-- The website's roadmap page is made from this file (its scripts/sync.mjs), so write it for
     a user of the language. Keep `{` and `<` inside code spans: the page is MDX.

     A section with a `| What | Tasks |` table is a part of the plan. A row's Tasks cell is
     either `done`, or the tasks that build what the row says, `T-0001, T-0002`: the row is
     done once all of them are, so the website follows the task files with no edit here. Add a
     row when the plan grows, and give it a task of its own if closing the one it names would
     not mean it is built. A part's open rows are also the "not built yet" table of the site's
     page about it. `python3 tools/track.py check` holds the format. -->

**0.4 is being built.** It has no date yet. Everything marked done below is in the compiler on `master`, and reaches a release with 0.4. The latest release is [0.3](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.3.0), of 2 December 2026; its [release notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.3.0) say what it brought.

The [backlog](tasks.md) has every open task.

## The C backend

Dazzle gets two backends, C and Cranelift, and its foreign interface becomes C's. The C backend's output builds with any C compiler: clang, GCC, MSVC or TCC, a fast one for development builds and an optimising one for release. A one-function edit of a 4,000-line game builds in a quarter of a second through TCC, against nearly a second through 0.3's C++. Compiling to C++ also meant Dazzle code living under C++'s rules wherever it met a C++ library, with no ties and no memory placement there, so the C++ backend goes. C libraries are imported from their headers as before. C++ headers are still imported, through `extern "C"` wrappers `dz` writes and compiles once into a per-user cache, so calling a function for the first time compiles nothing. The Cranelift backend comes after 0.4 (below).

| What | Tasks |
|---|---|
| Every test program, every benchmark and every example but `sdl3` (its ImGui panel is C++) built through C, printing what the C++ build prints, through clang, GCC and TCC, with no warning | T-0341 |
| Threads, the pool of workers, atomics and `#[thread_local]` statics in the C output | T-0341 |
| A development build through TCC: a one-function edit of a 4,000-line game in a quarter of a second | T-0341 |
| An optimised build as fast as the C++ output: 0.68 to 0.99 of its time on the nine benchmarks | T-0341 |
| A release build after an edit to a function compiles only the file it is in | T-0341 |
| Windows: the C output built by MSVC and clang, with the runtime's files, clocks and threads Windows' own | T-0345 |
| Installing Dazzle is enough to build and run: TCC ships with `dz`, and a debug build uses it when no compiler is named | T-0347 |
| C is the default: `dz build`, `dz run` and the editor's Run and F5 build through C | T-0351 |
| C++ headers through generated C wrappers: `sdl3`'s Dear ImGui panel built through C | T-0352 |
| C is the only output: the C++ backend removed, and `[build] cc` names a project's C compiler | T-0342 |

## Threads

A program with no `unsafe` has no data race, checked at compile time, and single-threaded code keeps how it works ([Threads](https://dazzle-lang.github.io/tour/threads/), [spec §22](spec/22-threads.md)).

| What | Tasks |
|---|---|
| `Once` and a channel in the standard library | T-0296 |
| Results handed back by a `parallel` block, each line's bound by a `let` after the block | T-0267 |
| [Closures](spec/07-declarations.md) (D-0112) | T-0259 |
| A way for a `parallel for` to collect, such as two units striking one target | T-0011 |
| Jobs a program hands the pool of workers itself, with dependencies between them | T-0011 |
| The proof: the ECS benchmark's systems splitting their loops across cores | T-0295 |
| Systems on different components side by side in a `parallel` block, on the benchmark's own library | T-0301 |

## Working with a coding agent

An agent given the repository's URL installs `dz`, makes a project, and works with no network after setup ([Coding agents](https://dazzle-lang.github.io/start/agents/)).

| What | Tasks |
|---|---|
| Diagnostics for habits brought from Rust and C++ | T-0059 |
| Checking a game without looking at it | T-0065 |
| An evaluation that measures how well agents do | T-0252 |

## Checked documentation

Every example in the documents `dz` ships, the primer, the agent's guide, the specification
and the standard library's comments, is checked by the compiler's own tests, since agents
copy from them. A program's own documentation comments are not compiled: they are its own
business.

| What | Tasks |
|---|---|
| The shipped documents' examples checked, programs by `dz check` and fragments by the parser | T-0067 |

## Editor speed

Analysis runs on every keystroke in an editor, and constantly under an agent.

| What | Tasks |
|---|---|
| Incremental analysis | T-0023 |
| A keystroke instantiates only what the edited body reaches | T-0428 |
| The standard library checked once, not in every process | T-0025 |

## Memory placement

The rest of [memory placement](https://dazzle-lang.github.io/tour/memory-placement/): fewer drops where a region frees everything, and placement that keeps up with an edit.

| What | Tasks |
|---|---|
| A drop skipped for a value built by a function value, or by a trait's default an implementation inherits | T-0340 |
| An edit re-places only what it can change, not the whole program | T-0291 |
| Hovering a function says which by-value parameters stay in the call | T-0336 |

## A large program

The safety rules have been checked on programs of a few thousand lines. One of ten thousand shows what they cost to live with, before more is built on them.

| What | Tasks |
|---|---|
| A program of ten thousand lines or more, written the way Dazzle means to be written, with what hurts recorded | T-0138 |

## After 0.4

- **Packages:** a command that lists newer releases of a dependency pinned by `version`.
- **The Cranelift backend**, beside C: code generated inside `dz`, with no C compiler, for faster builds and debug builds that run faster than unoptimised C, and a JIT that compiles straight into memory.
- **Hot reload:** a rebuilt module swapped into a running game, keeping its state, through Cranelift's JIT or a shared library the C backend rebuilds.
- **The editor:** the rest of the quick fixes.
- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32.
- **The web:** the same game running in a browser, through Emscripten.

The milestones are in [spec §19](spec/19-roadmap.md).
