---
description: The plan for Dazzle 0.5: games in a browser, a program of ten thousand lines finished, safe code that was wrong fixed, the specification and the compiler brought in step, what 0.4 decided and did not build, and speed, then what comes after.
---

# 0.5, and what comes after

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
     page about it (the Threads part's is the threads page's). `python3 tools/track.py check`
     holds the format. -->

**0.4 was released on 7 December 2026**: C as Dazzle's output, the rest of threads, tools for coding agents, documentation whose examples are checked, and a faster editor. Its [release notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.4.0) say what it brought. **0.4.1 followed on 12 December**, with what 0.5's plan had done by then and a specification rewritten to be read ([its notes](https://github.com/dazzle-lang/Dazzle/releases/tag/v0.4.1)).

**The plan for 0.5 was set on 9 December 2026**: the same game running in a browser, the large program 0.4 did not finish, and the open work below. A part is done when every row in it is; the release comes when the plan's parts are done.

The [backlog](tasks.md) has every open task.

## The web

A game written for the desktop runs in a browser, built by `dz build --target web` through Emscripten from the same source. It is the first target that is not the machine `dz` runs on, so it brings targets themselves: `#if` reads what the target has, a library's recipe says how it builds there, and C headers are read for it. The web's `usize` is 32 bits, so every test program runs there too. The open question is the frame loop: a browser cannot run a loop that never returns, so either the loop becomes a function the browser calls once a frame, or Emscripten's Asyncify keeps the loop as it is, at a cost in size and speed.

| What | Tasks |
|---|---|
| `dz build --target web`: a program built for another machine, and `#if` reading what that machine has | T-0499 |
| C and C++ headers read for the target, not for the machine `dz` runs on | T-0020, T-0661, T-0672 |
| Regions on a 32-bit target | T-0479 |
| A page built through Emscripten, and `dz run --target web` serving it | T-0501, T-0662 |
| Every test program run on the web target, by Node, in CI | T-0502, T-0660 |
| A game's frame loop in a browser, which cannot block | T-0500 |
| Breakout in a browser, from the source that runs on the desktop | T-0504 |
| Files a page carries, and saves kept in the browser | T-0505 |
| The roguelike in a browser | T-0506 |

## Threads

A program with no `unsafe` has no data race, checked at compile time ([Threads](https://dazzle-lang.github.io/tour/threads/), [spec §22](spec/22-threads.md)). 0.4 built the rest of them; 0.5 takes them to the web, and closes a hole in the check.

| What | Tasks |
|---|---|
| Threads on the web, through Web Workers | T-0503 |
| A closure handed to code that runs at the same time has its captures checked as an argument's are | T-0470 |

## A large program

The safety rules have been checked on programs of a few thousand lines. One of ten thousand shows what they cost to live with. The roguelike is that program: eleven thousand lines with its window, its tests and its frame loop, using nearly every feature of the language, each where a game would, and what it found about the language is filed as tasks.

| What | Tasks |
|---|---|
| A program of ten thousand lines or more, written the way Dazzle means to be written, with what hurts recorded | T-0138 |

## Safe code that was wrong

Code with no `unsafe` that the compiler accepts and that does the wrong thing, or keeps memory it should give back. Each is a promise the language makes and does not yet keep everywhere.

| What | Tasks |
|---|---|
| The standard library's `kills` clauses checked against its bodies, so a caller's view is never freed under it | T-0456 |
| A struct's own `drop` runs when the value was built in a region | T-0435 |
| A value freed in a region that lives as long as the program is reused, not kept until the end | T-0495 |
| A kill under an `Rc`'s payload refuses only the views it ends | T-0395 |
| A reversed slice's panic names the right index, and a kill is reported once | T-0396 |
| A function that indexes its own array is held to its `kills` clause | T-0567 |
| C the compiler writes wrong: `or return` in a function returning an optional, a base's `drop` skipped, an optional reference laid out unlike the spec says | T-0568, T-0569, T-0573 |
| A base's private fields kept private from a derived struct in another module, and an integer literal too big for its type refused, not wrapped | T-0570, T-0571 |
| A sort given an order that is not strict stays inside the list, C keeps no pointer into a `String` without `unsafe`, a pointer gets a second owner only in `unsafe`, and an error's message never turns into another's | T-0614, T-0615, T-0616, T-0617 |
| Rules that let code which looks right do the wrong thing, settled with the user: an `unsafe fn`'s body, a `drop` run on a moved-from value, inherited comparisons, floats ordered with NaN, a macro argument evaluated twice | T-0613, T-0618, T-0619, T-0620, T-0621 |

## What the specification allows, built as it says

Running every sample while the specification was rewritten found programs it allows that the compiler refuses, programs it forbids that the compiler accepts, and parts it describes that are not built.

| What | Tasks |
|---|---|
| Programs refused that the specification allows: `or` on an optional slice or text held in a local, an array of `String`s as a `&[]String`, a slice of a named array, `split_whitespace()` in a `for`, a literal returned as a `(const &str)?`, a base's field by its bare name in an `impl` block | T-0572, T-0580, T-0581, T-0582, T-0611, T-0610 |
| Programs accepted that the specification forbids: `(^T)?` as a parameter, a default argument before a plain one, `collect` as a name, a statement carried past a trailing `?` or `>>` | T-0574, T-0584, T-0585, T-0583 |
| What it describes and is not built: `construct` with several values, `Kind::name` without a call, stable vtable ids, hover's note on fat trait pointers and `own` fields | T-0588, T-0586, T-0587, T-0605 |
| A comparison of two function values, which the checker accepts and the C backend does not build | T-0612 |
| A value given to a program's own function with `sends` or `in` placed where the signature says, not on the heap | T-0579 |
| The C of a recursion with no base case compiles without a warning on gcc | T-0578 |

## Errors and panics that point at the right place

| What | Tasks |
|---|---|
| A panic names the line of the program that caused it: `or unreachable`, an index out of range, and a stack trace in a debug build | T-0575, T-0576, T-0577 |
| One mistake, one error, with the code the specification names and a help that works | T-0589, T-0590, T-0593, T-0596, T-0597 |
| Errors whose reasons are wrong or out of date: one place for every `Rc`, `Send` refused for a pointer field, a recipe named `libc`, where a `cstr` comes from | T-0591, T-0592, T-0594, T-0595 |

## The specification and the compiler in step

Rules no test held let the two drift apart. These hold every rule by a test, and settle what the rewrite left as a question.

| What | Tasks |
|---|---|
| The specification's samples say the error or the output they claim, and a test checks each | T-0608 |
| The C the compiler writes built warning-free on gcc and clang, as it is on MSVC | T-0607 |
| Every construct tried against every shape it meets, built and run | T-0609 |
| Questions the rewrite raised, settled with the user: rules marked proposed that are built, `#[export]`, the rule that a line which allocates says so, a short `String` on 32 bits, a struct laid out with its owner's arena, where a clone and a `parallel for` pass's values go, what the profiler folds | T-0599, T-0600, T-0601, T-0603, T-0602, T-0604, T-0598 |

## The language, as decided for 0.4

What was settled on 6 December 2026 and not built in time for 0.4.

| What | Tasks |
|---|---|
| `#load` and `#load_bytes`: a file's contents as a constant | T-0441 |
| `#for` over a type's fields, so a trait's default can walk them in place of a derive | T-0029 |
| `As<T>`: conversions of a program's own, written with `as` | T-0088 |
| A handle's `or` with a value as the fallback | T-0003 |
| A union variant carrying a struct with a constructor | T-0041 |
| A raw string that holds a backtick | T-0423 |
| Function pointers: casts, null, an optional `fn`, and C's function-pointer types | T-0094 |
| C's text that lives as long as the program, as a `const &str` | T-0421 |
| Named arguments at the call site, designed with the user | T-0068 |

## Tools and libraries, as decided for 0.4

| What | Tasks |
|---|---|
| Static and shared libraries built from Dazzle, with an init and a shutdown | T-0083 |
| The allocators nothing outside the standard library names, removed | T-0159 |
| A dependency's `pub` dependency named inside a `[names]` value | T-0027 |
| A recipe for a library of several single-header files, documented | T-0093 |
| A panic's location named the same however the project's path was spelled | T-0188 |
| The help of `DZ0415` suggests a clause that is accepted | T-0434 |
| The profiler, in the language: function times, memory by line, zones, an API a running program reads, a report at exit, the log | T-0442, T-0510, T-0511, T-0512, T-0513, T-0514, T-0515 |
| A binding for a C library generated from its header, with what cannot be shown safe set apart for review, first for raylib | T-0679, T-0681, T-0682, T-0683, T-0684, T-0685, T-0688 |

## Speed

| What | Tasks |
|---|---|
| Fewer values on the heap: two regions in turn | T-0398 |
| A build after an edit rewrites only the C it changed | T-0424 |
| A release build's link as fast as in 0.4 | T-0484 |
| An optional of a small struct laid out so it is fast to read back | T-0437 |
| Short runs sorted without a branch per element | T-0487 |
| `String`'s size and growth measured against Rust's | T-0489 |
| The region stack's last changes measured on Windows | T-0480 |

## Small things agents met

What coding agents writing Dazzle reached for and did not find. Each is a small question of the language's design, settled with the user before it is built.

| What | Tasks |
|---|---|
| Compound assignment for the bitwise and shift operators | T-0473 |
| A literal's `let` or `for` binding takes the type its uses want | T-0475 |
| `if let` takes the patterns `let` does | T-0455 |
| `is_empty` on a `str`, and an error that calls a missing method a method, not a field | T-0454 |
| A comparison straight after a cast, `k as i64 < max`, with no parentheses | T-0518 |

## After 0.5

- **The Cranelift backend**, beside C: code generated inside `dz`, with no C compiler, for faster builds and debug builds that run faster than unoptimised C, and a JIT that compiles straight into memory.
- **Hot reload:** a rebuilt module swapped into a running game, keeping its state, through Cranelift's JIT or a shared library the C backend rebuilds.
- **Microcontrollers:** builds with no heap and no operating system, for boards such as an Arduino Uno and an STM32, on the targets the web brings.
- **Threads:** a `parallel for` whose passes add to one result, jobs a program hands the pool of workers itself, with dependencies between them, and a choice of how many workers run.
- **Packages:** a command that lists newer releases of a dependency pinned by `version`.
- **The editor:** the rest of the quick fixes.
