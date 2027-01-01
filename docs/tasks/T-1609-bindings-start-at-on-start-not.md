---
id: T-1609
title: The bindings start at on start, not fn main
milestone: none
status: done
kind: feature
area: interop
filed: 2026-12-31
---

The user, 2026-12-31: the events are not in the bindings. Since r538 a program starts at `on start`, and `fn main` is refused (T-1580), but the
published bindings are for Dazzle 0.6 and their examples and tests have a `fn main`.

The user, 2027-01-01: whoever uses Dazzle from `master` must be able to use the bindings, so they are not left for 0.7's release. Each has a new version with `dazzle = "0.7"`, which a `dz` built from `master` takes and 0.6 refuses, saying an older version may be for it. Their programs start at `on start` and their frames are `on tick`; sdl3's examples are on SDL's own callbacks.

| Binding | For 0.7 | For 0.6 |
|---|---|---|
| raylib | 0.6.0 | 0.5.1 |
| sdl2 | 0.4.0 | 0.3.0 |
| sdl3 | 0.3.0 | 0.2.0 |
| imgui | 0.3.0 | 0.2.1 |
| raygui | 0.6.0 | 0.5.0 |
| cgltf | 0.4.0 | 0.3.1 |
| imgui-sdl2 | 0.3.0 | 0.2.0 |
| imgui-opengl3 | 0.3.0 | 0.2.0 |
