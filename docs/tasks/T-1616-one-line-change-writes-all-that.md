---
id: T-1616
title: A one-line change writes all that a build keeps again
milestone: none
status: done
kind: feature
area: build
filed: 2026-12-31
---

In a project of 100 modules and 51,000 lines, `dz build` after a change to one module took about as long by Cranelift as by TCC or clang (T-1613), and the user
asked why (2026-12-31). The compiler behind them hardly shows: most of the time is `dz`'s own, the same for all three.

Medians in ms on a quiet Windows machine, by Cranelift, before and after; `add` adds a function to the module, `line` changes a line in one.

| Step | line, before | after | add, before | after |
|---|---|---|---|---|
| manifests | 41 | 23 | 40 | 23 |
| lex and parse | 53 | 23 | 64 | 36 |
| resolve names | 14 | 15 | 15 | 15 |
| type check | 80 | 78 | 79 | 80 |
| placement | 72 | 64 | 105 | 98 |
| ownership | 24 | 25 | 23 | 24 |
| lower | 82 | 18 | 84 | 18 |
| cranelift | 129 | 123 | 128 | 121 |
| C libraries | 14 | 0 | 14 | 0 |
| link | 47 | 52 | 35 | 40 |
| build stamp | 90 | 20 | 196 | 32 |
| **the whole command** | **802** | **555** | **918** | **591** |

A reload of `dz dev` of the same project went from 562 to 435 ms, and from 561 to 500 where the edit adds a function.

What was done:

- What the next build reads is written only where it changed, on another core while the program is linked, and read back on another core while the program is parsed.
- What is kept of the last build for the modules that did not change is found while the one that did is checked.
- The project's files are parsed on every core, as `std`'s were. Mistakes are still said in the files' order.
- The files a `**` in `sources` names are found by one walk of the folder, not by the general matcher.
- No C++ compiler is looked for in a program that has nothing for one, which was 14 ms of **every** build on Windows: a program of one line went from 119 to 98 ms in all.
- Placement's passes that do not read each other run at once, and so do Cranelift's object and what it keeps for the next.

## Where the code is

| What | Where |
|---|---|
| the store read, kept and written ahead | `crates/dz/src/reuse.rs`: `read_ahead`, `keep_ahead`, `write_ahead`, `write` |
| the files parsed at once | `crates/dz_driver/src/lib.rs`: `parse_all` |
| the walk for `**` | `crates/dz_project/src/lib.rs`: `files_below` |
| two pieces of work at once | `crates/dz_span/src/share.rs`: `both` |
| the object, and the code kept | `crates/dz_clif/src/emit.rs`: `program` |

## Left

What is left is mostly work on modules that did not change, so it grows with the project:

- **Type check, 78 ms**: every module's declarations are checked, and the bodies of those the edit reaches.
- **Placement, 64 ms**: half of it asks of every function of the program whether a parameter stays in the call (`staying_params`). The answers of a module that did not
  change, and calls none that did, could be kept.
- **Cranelift, 123 ms**: the code of the others is not compiled again, but it is all put into one 17 MB object, which the linker then reads. An object for each module would
  save part of that and of the link.
