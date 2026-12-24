---
description: Dazzle 0.5 is out. What 0.5 moved to 0.6: the profiler in the language, #for over a type's fields, conversions written with as, libraries built from Dazzle and speed, with the threads work not built yet, then what comes after.
---

# 0.6, and what comes after

<!-- The website's roadmap page, on the development docs (`/next/`) alone, and its "not built
     yet" tables are made from this file (its scripts/sync.mjs), so write it for a user of
     the language. Keep `{` and `<` inside code spans: the page is MDX. It is the next
     release's plan and never names the milestones (M1, M2, …, spec §19), which the site does
     not show (the user's call, 2026-12-09).

     A section with a `| What | Tasks |` table is a part of the plan. A row's Tasks cell is
     either `done`, or the tasks that build what the row says, `T-0001, T-0002`: the row is
     done once all of them are and working once some are, so the website follows the task
     files with no edit here; it shows each row as planned, working or done and never names
     its tasks (the user's call, 2026-12-09). Add a
     row when the plan grows, and give it a task of its own if closing the one it names would
     not mean it is built. A part's open rows are also the "not built yet" table of the site's
     page about it (the Threads part's is the threads page's, so the part stays while that
     page imports it). `python3 tools/track.py check` holds the format. -->

**0.5 was released on 17 December 2026**: games in a browser, built by `dz build --target web` from the source that runs on the desktop, a program of eleven thousand lines finished, safe code that was wrong fixed, and the specification and the compiler brought in step. Its [release notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.5.0) say what it brought.

**The plan for 0.6 is not set yet.** It starts with what 0.5 moved to it, below, what a new release does for libraries made for an older one, and the threads work not built yet. A part is done when every row in it is.

The [backlog](tasks.md) has every open task.

## The profiler, in the language

0.5 has `--profile`, which times every function of a program and reports at exit. The rest reads memory too, and answers a running program.

| What | Tasks |
|---|---|
| Memory by line: peaks, what was live at the peak, each region's, and leaks | T-0511 |
| An API a running program reads, `Profile::now`, and its own zones, `#profile("physics") { … }` | T-0512 |
| Logging, `log_info!` and its neighbours, with `panic!` through the log | T-0513 |
| A trace for Perfetto, and two profiles compared | T-0514 |
| Lock waits, what threads cost to start, and drops per type | T-0515 |

## The language, as decided for 0.4

What was settled on 6 December 2026 and not built in time for 0.4 or 0.5.

| What | Tasks |
|---|---|
| `#for` over a type's fields, so a trait's default can walk them in place of a derive | T-0029 |
| `As<T>`: conversions of a program's own, written with `as` | T-0088 |

## Libraries made for an older Dazzle

A module says which Dazzle it is for, `dazzle = "0.5"`. A release that changes the language uses that line to help the libraries written before it, instead of refusing them all. Code found to be unsafe is refused whatever the line says.

| What | Tasks |
|---|---|
| A library made for an older Dazzle that does not build says so once, above its errors | T-0937 |
| A keyword or spelling a release removes still works in a module made for an older one, or `dz fix` rewrites it | T-0938 |
| Code a release gives another meaning is a warning in a module made for an older one, or keeps its old meaning there | T-0939 |

## Tools and libraries

| What | Tasks |
|---|---|
| Static and shared libraries built from Dazzle, with an init and a shutdown | T-0083 |

## Speed

| What | Tasks |
|---|---|
| Fewer values on the heap: two regions in turn | T-0398 |
| An optional of a small struct laid out so it is fast to read back | T-0437 |

## Threads

A program with no `unsafe` has no data race, checked at compile time ([Threads](https://dazzle-lang.github.io/tour/threads/), [spec §22](spec/22-threads.md)). Each of these waits for a program that needs it.

| What | Tasks |
|---|---|
| A `parallel for` whose passes add to one shared result | T-0443 |
| Jobs a program hands the pool of workers, with dependencies between them | T-0444 |
| A choice of how many workers run parallel code | T-0474 |

## After 0.6

- **The Cranelift backend**, beside C: code generated inside `dz`, with no C compiler, for faster builds and debug builds that run faster than unoptimised C, and a JIT that compiles straight into memory.
- **Hot reload:** a rebuilt module swapped into a running game, keeping its state, through Cranelift's JIT or a shared library the C backend rebuilds, with the stable ids of trait tables it needs.
- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32, on the targets the web brings.
- **Packages:** a command that lists newer releases of a dependency pinned by `version`.
- **The editor:** the rest of the quick fixes.
