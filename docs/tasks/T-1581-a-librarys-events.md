---
id: T-1581
title: "A library's events: `pub events<T>` and `on sdl::frame`"
milestone: M13
status: open
kind: feature
area: language
filed: 2026-12-30
---

The second part of D-0282, agreed with the user on 2026-12-30. A library declares events with bodies, `{}` for one that may be left out, over a state it does not know:

```dazzle
pub events<T> {
    input(state: &mut T, ev: &Event) {}
    frame(state: &mut T) -> Flow
}

on tick<T>(state: &mut T) -> Flow { … }
```

A program handles them by the library's name, `on sdl::frame(game: &mut Game) -> Flow { … }`, one handler for each, and the library's `on tick` is the program's. Where
two libraries' events are handled and both bring one, the program writes its own and calls each, `sdl::tick(game)`; leaving it out is an error that names both and shows the code.

Once done: SDL3's and raylib's bindings, and `console::line` in `std` (T-0891).
