---
id: T-1580
title: "`on start` and `on tick` in place of `fn main`, and `dz dev`, which swaps a running program's code"
milestone: M13
status: done
kind: feature
area: tooling
filed: 2026-12-30
---

D-0282 is the design, spec §3.1 and §17.6 the rules.

## Where the code is

| Piece | Where |
|---|---|
| `on start(` parsed, as a function named `on start`, which no code can write | `at_event`, `parse_event_name` in `dz_parse/src/item.rs`; `EVENT_START` in `dz_ast` |
| What an event may be (DZ0938), and `fn main` refused (DZ0939) | `dz_check/src/check/events.rs` |
| No `kills` clause for what a handler ends in the state | `entry_point` in `FnSig`; `allowed` in `dz_flow/src/steps/ties/own.rs`; `dz_flow/src/ties/body.rs` |
| C's `main`, which runs them | `dz_c/src/events.rs` |
| A build whose code can be swapped: statics, functions kept as values, tables, types described | `dz_c/src/hot.rs`; `hot_static`, `hot_fn`, `hot_table` are called where each is lowered |
| The swap itself, which the runtime does | `dz_c/src/runtime/hot.c`; `DZ_SWAP` in the others |
| The three files it links: the runtime with every C library, the program's code, the host | `dz/src/hot.rs`, `dlls.rs` |
| The command | `dz/src/dev.rs` |

## How a swap works

The runtime and every C and C++ library are one shared library, loaded once. The program's code is another, a copy of each build of
it, and old ones stay loaded. A static is reached through a pointer, which a swap sets to the first copy; a function kept as a value goes
through one of its own, and a table of methods is written over with the new one's. Every type the state or a static reaches is described
in text, from the checker's own tables, and compared with those of **every** build loaded so far: any difference starts the program again.

## What was found on the way

- Compared with the build before it alone, a type taken out and brought back changed was read as the old one: a wrong number, then a crash.
- A type only a thread holds was given the new code's methods. It keeps the old ones now, by a number made of all it is made of.
- A map found none of its keys once their `hash` had changed. The text of `Hash`, `Eq` and `Ord` is a part of what is compared.
- `typeof` numbered types as they were first used, so a `TypeMap` gave another type's value after a swap. In these builds the number is the name's.
- A function asked the runtime three times for its thread's call stack, each a call into another library: programs with many calls ran up to 90% slower. Once is enough.

## Measured (Windows, 2026-12-30)

100 swaps in a run at 55 ms each, 0.7 MiB more for each. From an edit to the new code running, with an optimised `dz`: 0.4 to 0.6 s for a small
program. `json` and `words` under `dz dev` beside `dz run`, debug: 6 to 24% slower. Ordinary builds: the C of 472 programs of the corpus unchanged.

Not run on macOS; on Linux an earlier build ran in Ubuntu.
