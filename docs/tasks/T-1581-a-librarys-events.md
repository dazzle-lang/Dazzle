---
id: T-1581
title: "A library's events: `pub events<T>` and `on sdl::frame`"
milestone: M13
status: done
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

Next, each on its own: SDL3's and raylib's bindings (T-1585), and reading what is typed (T-1590), which got no events of its own (D-0282).

## Where the code is

| Piece | Where |
|---|---|
| `pub events<T> { … }`, and `on sdl::frame<T>(…)`, parsed | `parse_events`, `parse_library_event` in `dz_parse/src/item.rs`; `EventsDecl` in `dz_ast` |
| Each event written as a trait `on frame` and the function that calls it, each handler as an implementation, the program's `on tick` for it, and what is wrong with their names and numbers | `dz_macro/src/events.rs`, called by `dz_driver/src/lib.rs` after macros and `#if` |
| A handler for the wrong state or of another form, and a library lent a state with none | `dz_check/src/check/events.rs` |
| A library's handler for any state allowed, where such an `impl` is not (DZ0539) | `dz_check/src/impls.rs` |
| What a handler's clause names of statics ended by each call that runs it | `handled` in `dz_flow/src/steps/ties/calls.rs`, `Sig::runs` in `callee.rs` |
| `fn`-less in the formatter; as written in the outline, `dz api`, completion after `on sdl::`, rename | `dz_fmt/src/lib.rs`; `event_decl` in `dz_lsp/src/ide.rs`, `complete_handlers` in `ide/complete.rs` |
| `game::on sdl::frame` in a stack trace and a profile | `profile_name` in `dz_c/src/lower.rs` |

