---
id: T-1584
title: "`on tick` in a page built with `asyncify = false`"
milestone: M13
status: open
kind: feature
area: codegen
filed: 2026-12-30
---

A program's ticks are called in a loop (spec §3.1), which in a page needs Asyncify, as any loop that owns the thread does (T-0500): the default, at a fifth more WebAssembly. Without it the
page does not draw while the loop runs. `on tick` is what the browser asks for, a function it calls for each frame, so `dz` can hand it over with `emscripten_set_main_loop_arg`, and `asyncify = false` would need no
`#if OS_WEB` in the program.

| Where | |
|---|---|
| `Gen::run_events` in `crates/dz_c/src/events.rs` | the loop, and what comes after it: the state's drop and the statics' |
| `web_link_flags` in `crates/dz/src/cbuild.rs` | the link without Asyncify |

What comes after the loop has to run when the last tick says `.Stop`, as `emscripten_set_main_loop_arg` does not return.

A program on the events of a library with an `on run` (T-1587) needs none of this: SDL 3's does, and draws in a page with `asyncify = false`.
