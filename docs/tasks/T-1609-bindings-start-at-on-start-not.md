---
id: T-1609
title: The bindings start at on start, not fn main
milestone: none
status: open
kind: feature
area: interop
filed: 2026-12-31
---

The user, 2026-12-31: the events are not in the bindings. Since r538 a program starts at `on start`, and `fn main` is refused (T-1580), but the
published bindings are for Dazzle 0.6 and their examples and tests have a `fn main`.

| Binding | Files with `fn main` | State |
|---|---|---|
| raylib | 9 | written, `on start` and `on tick`, on a branch not published |
| sdl3 | 58 | written, with the events of SDL's own callbacks, on a branch not published |
| sdl2 | 16 | to do |
| cgltf | 3 | to do |
| imgui, imgui-sdl2, raygui | 1 each | to do |

**After 0.7 is released** (the user, 2026-12-31): the rest are written then, and all are published together, with `dazzle = "0.7"`. Until then
the published ones stay as they are, for 0.6, which has no events.
