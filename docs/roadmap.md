---
description: What is planned for Dazzle 0.4 and what has landed so far, including C as Dazzle's output, the rest of threads, tools for coding agents, doc tests, a faster editor and a large program.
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

## C output

Dazzle compiles to C as well as C++: a development build through a fast C compiler such as TCC, a release build through clang. A one-function edit of a 4,000-line game builds in a quarter of a second through TCC, against nearly a second through C++ today.

| What | Tasks |
|---|---|
| The C backend builds every program the C++ one does, with the same output | T-0341 |

## Threads

A program with no `unsafe` has no data race, checked at compile time, and single-threaded code keeps how it works ([Threads](https://dazzle-lang.github.io/tour/threads/), [spec §22](spec/22-threads.md)).

| What | Tasks |
|---|---|
| `Once` and a channel in the standard library | T-0296 |
| Results handed back by a `parallel` block: today each call returns nothing, and writes its result through a `&mut` argument | T-0267 |
| [Closures](spec/07-declarations.md) (D-0112) | T-0259 |
| A way for a `parallel for` to collect, such as two units striking one target | T-0011 |
| Jobs a program hands the pool of workers itself, with dependencies between them | T-0011 |
| The proof: the ECS benchmark's systems splitting their loops across cores | T-0295 |

## Working with a coding agent

An agent given the repository's URL installs `dz`, makes a project, and works with no network after setup ([Coding agents](https://dazzle-lang.github.io/start/agents/)).

| What | Tasks |
|---|---|
| Diagnostics for habits brought from Rust and C++ | T-0059 |
| Checking a game without looking at it | T-0065 |
| An evaluation that measures how well agents do | T-0252 |

## Doc tests

Every snippet in the documentation compiles, checked by `dz`, since agents copy from it.

| What | Tasks |
|---|---|
| Doc tests, whose syntax is still to be designed | T-0067 |

## Editor speed

Analysis runs on every keystroke in an editor, and constantly under an agent.

| What | Tasks |
|---|---|
| Incremental analysis | T-0023 |
| The standard library checked once, not in every analysis | T-0025 |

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
- **Hot reload:** a rebuilt module swapped into a running game, keeping its state.
- **Faster development builds:** Cranelift beside TCC, for debug builds that run faster.
- **The editor:** the rest of the quick fixes.
- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32.
- **The web:** the same game running in a browser, through Emscripten.

The milestones are in [spec §19](spec/19-roadmap.md).
