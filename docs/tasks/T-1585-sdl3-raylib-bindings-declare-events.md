---
id: T-1585
title: SDL 3's binding runs a program by SDL's callbacks, and raylib's by `on start` and `on tick`
milestone: M13
status: open
kind: feature
area: bindings
filed: 2026-12-30
---

SDL 3 has callbacks of its own, `SDL_AppInit`, `SDL_AppEvent`, `SDL_AppIterate` and `SDL_AppQuit`: the binding declares them as events, `on sdl::app_init`, `app_event` and `app_iterate`, and `SDL_AppQuit` is the drop
of the state. SDL has the loop, by `SDL_EnterAppMainCallbacks` (T-1587). raylib has none, so its binding declares no events: a program has an `on start` that opens the window and an `on tick` that draws (D-0282, the user, 2026-12-30).

Both are written, with their examples, and not published: they need Dazzle 0.7. Their CI examples had `fn main`, an error since r538. Left: the bindings' releases, and the website's pages on games.
