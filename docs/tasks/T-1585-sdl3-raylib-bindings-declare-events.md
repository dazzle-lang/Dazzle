---
id: T-1585
title: SDL3's and raylib's bindings declare events
milestone: M13
status: open
kind: feature
area: bindings
filed: 2026-12-30
---

The bindings have a program write its own loop in `on tick`: it opens the window, asks for each event, and presents the frame. With T-1581 a binding may do
that itself, as D-0282 says: `pub events<T>` with what a window tells a program, and the `on tick<T>` that calls them, synced with the screen. The C functions stay
as they are for a program that wants its own loop.

Their CI examples still have `fn main`, which is an error since r538, so each needs that too. After: the examples in `examples/` that use them, and the website's
pages on games and on hot reload.
