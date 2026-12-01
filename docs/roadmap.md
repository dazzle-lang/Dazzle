---
description: What is planned for Dazzle 0.3 and what has landed so far, including threads checked at compile time, tools for coding agents, MSVC support, finished memory placement, doc tests and a faster editor.
---

# The road to 0.3

<!-- The website's roadmap page is made from this file (its scripts/sync.mjs), so write it for
     a user of the language. Keep `{` and `<` inside code spans: the page is MDX.

     A section with a `| What | Tasks |` table is a part of the plan. A row's Tasks cell is
     either `done`, or the tasks that build what the row says, `T-0001, T-0002`: the row is
     done once all of them are, so the website follows the task files with no edit here. Add a
     row when the plan grows, and give it a task of its own if closing the one it names would
     not mean it is built. A part's open rows are also the "not built yet" table of the site's
     page about it. `python3 tools/track.py check` holds the format. -->

**0.3 is being built.** It has no date yet. Everything marked done below is in the compiler on `master`, and reaches a release with 0.3. The latest release is [0.2](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.2.0), of 17 November 2026; its [release notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.2.0) say what it brought.

The [backlog](tasks.md) has every open task.

## Threads

A program with no `unsafe` has no data race, checked at compile time, and single-threaded code keeps how it works ([Threads](https://dazzle-lang.github.io/tour/threads/), [spec §22](spec/22-threads.md)).

| What | Tasks |
|---|---|
| `parallel for` on every core, and `parallel { … }` for systems side by side, on a pool of workers | done |
| `Send`, `Share`, `#[main_thread]` and `lends`, all checked against what a body does | T-0264, T-0265 |
| Atomics, a mutex, and `spawn` with any number of arguments through [type parameter packs](https://dazzle-lang.github.io/tour/types-and-generics/#any-number-of-types-packs) | T-0269 |
| `Rc` and `Weak` in parallel code, checked by type | T-0266 |
| ECS queries keyed by component type, so systems on different components run side by side | T-0282 |
| Every threaded program run under ThreadSanitizer in CI | T-0248 |
| `Once` and a channel in the standard library | T-0296 |
| Function values that say `lends`, so systems kept in a list can split their loops | T-0294 |
| Results handed back by a `parallel` block: today each call returns nothing, and writes its result through a `&mut` argument | T-0267 |
| [Closures](spec/07-declarations.md) (D-0112) | T-0259 |
| A way for a `parallel for` to collect, such as two units striking one target | T-0011 |
| Jobs a program hands the pool of workers itself, with dependencies between them | T-0011 |
| The proof: the ECS benchmark's systems splitting their loops across cores | T-0295 |

## Working with a coding agent

An agent given the repository's URL installs `dz`, makes a project, and works with no network after setup ([Coding agents](https://dazzle-lang.github.io/start/agents/)).

| What | Tasks |
|---|---|
| A guide for an agent asked to write a Dazzle program, and `dz new --agent` | T-0250, T-0064 |
| `dz doc`: the documentation inside `dz`, searchable offline | T-0249 |
| `dz api`, `dz query` and `dz rename`: signatures, references and renames from the command line | T-0061, T-0063 |
| Test and benchmark output a program can parse | T-0066 |
| Diagnostics for habits brought from Rust and C++ | T-0059 |
| Checking a game without looking at it | T-0065 |
| `dz fmt` with no file formats the whole project | T-0287 |
| An evaluation that measures how well agents do | T-0252 |

## MSVC

`dz build --cxx cl` uses Visual Studio from a regular shell.

| What | Tasks |
|---|---|
| `dz` drives `cl.exe` with its own flags, and the runtime builds without GCC and Clang builtins | T-0253, T-0254 |
| `cl.exe` in CI beside clang++ and g++ | T-0256 |
| What arithmetic and loops promise under `cl.exe` | T-0255 |
| A program's drops no longer depend on the C++ compiler eliding a copy | T-0260 |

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

## Placement finished

Everything [spec §14.6](spec/14-memory-and-allocators.md) describes for [memory placement](https://dazzle-lang.github.io/tour/memory-placement/), with nothing left marked "not yet".

| What | Tasks |
|---|---|
| A container cleared all at once keeps an arena of its own | T-0120 |
| Frame regions: one region per pass of an update loop | T-0139 |
| Result placement for `virtual` and `override` methods, and by-value parameters across modules | T-0141, T-0142 |
| More drops skipped, and a list in a region that grows in place | T-0147, T-0201 |
| A memory budget, or no heap at all, still to be designed | T-0143 |

## A large program

The safety rules have been checked on programs of a few hundred lines. One of ten thousand shows what they cost to live with, before more is built on them.

| What | Tasks |
|---|---|
| A program of ten thousand lines or more, written the way Dazzle means to be written, with what hurts recorded | T-0138 |
| How exact a `kills` clause must be, decided from that program | T-0137 |
| Long `kills` clauses made short: `dz fix` writes `kills self` from four paths, and a caller that needs less is offered the narrower clause | T-0328 |
| Spellings that do two jobs, settled while no program outside the repository would break | T-0305, T-0070 |

## After 0.3

- **Packages:** a command that lists newer releases of a dependency pinned by `version`.
- **Hot reload:** a rebuilt module swapped into a running game, keeping its state.
- **The editor:** the rest of the quick fixes.
- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32.
- **The web:** the same game running in a browser, through Emscripten.

The milestones are in [spec §19](spec/19-roadmap.md).
