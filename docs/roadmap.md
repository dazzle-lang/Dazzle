---
description: Dazzle 0.6 is out. What 0.7 holds so far: a bigger standard library, faster builds with Cranelift, help for libraries made for an older Dazzle, fewer values on the heap and the threads work not built yet, then what comes after.
---

# 0.7, and what comes after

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

**0.6 was released on 27 December 2026**: references checked twice, by two checkers written apart, and what the audits of safe code found fixed; a profiler that reads memory, a log, `#for` over a type's fields, conversions written with `as`, and libraries C can link. Its [release notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.6.0) say what it brought.

**The plan for 0.7 is not whole yet.** It starts with a bigger standard library, the Cranelift backend, what 0.6 moved to it, and the threads work not built yet. A part is done when every row in it is.

The [backlog](tasks.md) has every open task.

## Programs made of events, and new code as they run

A program is no longer one `fn main()`: it is `on start`, which makes its state, and `on tick`, which is lent it again and again, or the events of a library such as SDL. That is the only way to write one, and `dz fix` changes an older program. It is what lets `dz dev` put new code in a program as it runs, its state kept.

| What | Tasks |
|---|---|
| A program is `on start` and `on tick`, with no `fn main`, and `dz dev` swaps its code between two ticks | T-1580 |
| A library's events, such as a window's `frame` and `input` | T-1581, T-1587 |
| The bindings, raylib's, SDL's, Dear ImGui's and the rest, for 0.7: their programs start at `on start` | T-1609 |
| What a type does after its code changed, `impl Reload` | T-1582 |
| A state whose fields changed is kept, matched by name | T-1583 |
| The same for a type that a static holds or an `Rc` shares | T-1588 |

## Builds with no C compiler: Cranelift

A debug build makes the machine code inside `dz`, with no C written and no C compiler run on your program. It is for the builds you make while you work, and its programs run faster than unoptimised C. A C compiler still links the program and builds its C libraries: on Windows the one `dz` carries, elsewhere your system's. C stays for release builds and for the systems Cranelift does not know.

| What | Tasks |
|---|---|
| A whole program that calls no C library, on Windows | T-1060 |
| C and C++ libraries, such as raylib and SDL3 | T-1061 |
| Lines and variables in a debugger | T-1063 |
| After an edit, only what it changed is made again | T-1062 |
| Linux and macOS, on x86-64 and ARM | T-1064 |
| `dz dev` puts new code in a running program through it | T-1065 |
| `dz dev` keeps its compiler running, so a reload checks only what an edit reaches | T-1596 |
| Debug builds that run faster: what a panic's trace costs is paid only where a function can panic | T-1067 |
| A debug build uses it unless you say otherwise, and C where it cannot | T-1606 |
| It is in the `dz` you download | T-1595 |

## Libraries made for an older Dazzle

A module says which Dazzle it is for, `dazzle = "0.6"`, and one that does not build with a newer `dz` says so once, above its errors. A name or a method that the standard library gained since gives way there to the library's own. Code found to be unsafe is refused whatever the line says.

| What | Tasks |
|---|---|
| A keyword or spelling a release removes still works in a module made for an older one, or `dz fix` rewrites it | T-0938 |
| Code a release gives another meaning is a warning in a module made for an older one, or keeps its old meaning there | T-0939 |

## A bigger standard library

| What | Tasks |
|---|---|
| A list, a map or a set made with its first values: `List([1, 2, 3])`, or `[1, 2, 3]` where a `List` is asked for | T-1563 |
| JSON: read into a struct, written from one, or held as a value of any shape | T-1564 |
| TOML and CSV, read and written the same way | T-1565 |
| Reading what is typed, a line at a time or whole, and writing bytes: `io::read_line()` | T-1590 |
| Running another program | T-0891 |
| A random generator of one's own, which gives the same numbers each time: `Rng(42)` | T-1591 |
| A lock between two programs | T-1559 |
| Printing a list, a map or a set: `println!("{}", xs)` | T-1624 |
| Comparing tuples, and a tuple as a map's key | T-1620 |
| Variables from a `.env` file | T-1625 |
| Base64 and SHA-256 | T-1566 |
| Dates and a calendar | T-1626 |
| Network, compression and regular expressions, as packages beside it | T-1567 |

## Mistakes found while you develop

| What | Tasks |
|---|---|
| A sum that does not fit its type stops a debug build, naming both numbers and the line, and one of constants is an error | T-1640, T-1639 |
| A test with parameters, run with many values | T-1636 |
| `dz query uses`: where a program touches files, other programs, threads, the time and C code, and what it uses of each library | T-1637 |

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
| A choice of how many workers run parallel code | T-0474 |

## After 0.7

- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32, on the targets the web brings.
- **Packages:** a command that lists newer releases of a dependency pinned by `version`.
- **The editor:** the rest of the quick fixes.
