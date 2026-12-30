---
id: T-1587
title: A program is on its own events or on a library's, and a C library's callbacks run it
milestone: M13
status: done
kind: feature
area: language
filed: 2026-12-30
---

The user's calls, 2026-12-30, after T-1581 was used for the bindings of raylib and SDL 3 (D-0282, point 4).

- **One way or the other.** A program had an `on start` of its own beside a library's events: it opened the window by itself, and was then called to draw in it. Now one of a library's events makes the
  state, `init() !-> T`, and a program on them has neither `on start` nor `on tick`. Both in one program is an error, and so are the events of two libraries.
- **The callbacks are real.** The user asked whether SDL's would be the ones SDL calls, "or is it just like a weird abstraction and under the hood everything is just a big main function?" A library may have
  `on run<T>() -> i32` in the place of `on tick<T>`: it hands functions that lend the state to its events to a C library, which has the loop. `std`'s `Program` is what those functions reach the program by.

## Where the code is

| Piece | Where |
|---|---|
| The one that makes the state (`Declared::makes`), a program on one library's events (`one_way`), what a library with events must have (`runs_nobody`), and the `on start`, `on tick` or `on run` a program is given (`forward`, `calls_the`) | `dz_macro/src/events.rs` |
| A library's three, of names of their own (`LIBRARY_START`, `LIBRARY_TICK`, `LIBRARY_RUN`), so it may declare an event `start` | `dz_ast/src/lib.rs`, `lower` in `dz_macro/src/events.rs` |
| Their forms, and what makes the state as it is written | `dz_check/src/check/events.rs` |
| `Program` | `std/core/program.dz`; `dz_c/src/runtime/program.c` |
| `main` for a program that something else calls | `run_events` in `dz_c/src/events.rs` |
| New code between two steps, whoever has the loop | `dz_hot_between` in `dz_c/src/runtime/hot.c` |

A swap needed nothing for the callbacks: a function used as a value is already called through a pointer that new code replaces (T-1580), and a callback is one.

Tried with SDL 3's binding, `SDL_EnterAppMainCallbacks`, on Windows and in a browser with `asyncify = false`: the frames, a key, the end, a start that fails, an event that comes within another, and `dz dev reload`. Not on Linux, macOS or a phone.
Its events went to `on sdl::app_init`, `app_event` and `app_iterate` (T-1585).
