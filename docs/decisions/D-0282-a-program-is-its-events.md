---
id: D-0282
title: A program is its events, and dz dev puts new code in it as it runs
status: decided
revises: D-0210
---

The user's calls, 2026-12-30, after several shapes were turned down.

1. **A program is `on start` and `on tick`**, and there is no `fn main`. `on start` gives back the state, which every
   handler is lent first. `dz` calls `on tick` again and again until `.Stop`, so any program can take new code
   between two of them, one with no window too. `on start` alone is a program that runs once.
2. **Each event has one handler.** Several for one, called in some order, was turned down: the order is not in the code.
3. **No `on stop` and no `on reload`**: `impl Drop` is the end, and what a type does after a reload is a trait, `impl Reload for
   Device { fn reload(&mut self) { … } }`, run for the state's fields top to bottom and then for their owner (T-1582).
4. **A library declares events**, `pub events<T> { frame(state: &mut T) -> Flow  input(state: &mut T, ev: &Event) {} }`, `T` being
   the program's state, and brings the `on tick` that calls them. A program handles them by the library's name, `on
   sdl::frame(game: &mut Game) -> Flow { … }`. Where two libraries both bring an `on tick`, the program writes its own (T-1581).
   What was settled in building it: an event may take and give back anything, and fail; a library built on another handles
   that one's for any state, `on sdl::frame<T>(…)`, and a program that uses both runs on the one `on tick` they share; and
   a library's own function that calls an event says so of its type parameter, `fn poll<T: events>(state: &mut T)`.
5. **`dz dev`** stays running. A reload is asked for from another terminal, `dz dev reload`, which an agent can send; a save
   does it only with `--watch`. The keyboard is the program's, all of it: `dz dev` took `r`, `s` and `q` typed in its window at
   first, which a program that reads its input then never got (the user, 2026-12-30). `dz run` and a release build have none of it.
6. **A state the new code cannot use starts the program again**, and says why. Fields matched by name come later (T-1583).

Turned down before: a struct with a `Program` trait; events over statics; `fn main` beside events; `#[on_reload]`; a library's
own `fn main`, which left a console program with no reload; and a `tick` that every program writes.

Async functions are a design of their own, after.
