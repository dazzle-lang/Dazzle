---
id: T-0957
title: A fetched package's `flags` can run a command and write outside the project
milestone: M22
status: open
kind: bug
area: packaging
filed: 2026-12-23
---

From the audit of 2026-12-23, B6 and B8: **high**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

What `flags` may hold is a question for the user: a list of allowed ones, or a stated trust.

## What uses `flags` now

Counted on 2026-12-23, in this repository's examples and the bindings they fetch: one flag, for one system.

| Recipe | For | `flags` |
|---|---|---|
| `examples/box2d`, `sokol` | macOS | `-x objective-c`, so that `sokol.c` is read as Objective-C |
| `examples/sokol`, `sokol` | macOS | the same |
| the raylib binding, a fetched package | macOS | the same, for raylib's `rglfw.c` |

No other has any: the examples for SDL3, RGFW, stb, miniaudio and Jolt, and the SDL2 and ImGui
bindings (three packages); nor has any program under `tests/`. The spec's one example (§15.1) is the same flag.

So a fetched package needs that one at least. A list of allowed ones could be `-x` with a language and nothing more;
or a key of its own for it, `language = "objective-c"`, with no `flags` in a fetched package at all. A
project's own recipe, and a `path` dependency's, are its author's, and need no rule.
