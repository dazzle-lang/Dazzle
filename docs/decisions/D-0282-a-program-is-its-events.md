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
   Device { fn reload(&mut self) { … } }`, run for the state's fields top to bottom and then for their owner (T-1582). It is run at
   each reload, whether or not the code has changed: a texture is no source, and its type reads it again (the user, 2026-12-31: "what if
   we have impl Reload for Texture, which will load the files again? The textures are not src code", T-1605).
4. **A library declares events, and a program is on those or on its own, never on both** (the user, 2026-12-30: "It should only be
   one. We either use start and tick, or we use directly the framework's events"). `pub events<T> { init() !-> T  frame(state:
   &mut T) -> Flow }`, `T` being the program's state, which one of them makes; and the `on start<T>` and `on tick<T>` that call them. A
   program handles them by the library's name, `on sdl::app_iterate(game: &mut Game) -> Flow { … }`, those of one library, and writes no
   `on start` and no `on tick`. One that uses two libraries that each have events writes its own two, and calls both (T-1581, T-1587).
   It was at first an `on start` of the program's beside the library's `frame`, and an `on tick` that joined two libraries': a program that
   opened its window by itself and was then called to draw in it, low and high level in one, and one where `frame` was never called if it
   opened none. What else was settled in building it: an event may take and give back anything, and fail; a library built on another
   handles that one's for any state, `on win::frame<T>(…)`; and a library's own function that calls an event says so of its type
   parameter, `fn poll<T: events>(state: &mut T)`.
   **Where a C library has callbacks, they are the ones called**, and it has the loop: `on run<T>() -> i32` hands them over in the place of
   `on tick<T>`. SDL 3's binding does, `on sdl::app_init`, `app_event` and `app_iterate`, by `SDL_EnterAppMainCallbacks`. A library with none,
   raylib, declares no events: a program has an `on start` and an `on tick`, and calls it.
   **An event may be lent the state to read** (the user, 2027-01-02, shown a web server): `on http::request(app: &App, req: &http::Request) ->
   http::Response`. The library declares it `request(app: &T, …)` in `pub events<T: Share>` and may call it on many threads at once; a state that is
   not safe to share does not compile. Every event was lent `&mut T` on the main thread until then, and still is where it says so. New code waits for the
   step to end, so a library whose threads stay in one asks `Program::should_return()` (T-1662).
5. **`dz dev`** stays running. A reload is asked for from another terminal, `dz dev reload`, which an agent can send; a save
   does it only with `--watch`. The keyboard is the program's, all of it: `dz dev` took `r`, `s` and `q` typed in its window at
   first, which a program that reads its input then never got (the user, 2026-12-30). `dz run` and a release build have none of it.
6. **A state the new code cannot use starts the program again**, and says why. Where a type of it changed, its fields are matched by
   name and type: a new one takes its default, and one that is gone is dropped (T-1583).

**No events for a console** (the user, 2026-12-30: "I don't think we need console::line and console::init"). A console program is `on start`
and `on tick`, which calls `io::read_line()`. Its new code waits for the line it is waiting for; events of a `console` library would
have let it in at once, and be a second way to write the same program.

Turned down before: a struct with a `Program` trait; events over statics; `fn main` beside events; `#[on_reload]`; a library's
own `fn main`, which left a console program with no reload; and a `tick` that every program writes.

Async functions are a design of their own, after.
