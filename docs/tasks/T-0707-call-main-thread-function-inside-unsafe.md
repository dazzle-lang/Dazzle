---
id: T-0707
title: "A call to a #[main_thread] function inside unsafe did not need #[main_thread]"
milestone: none
status: done
kind: bug
area: checker
---

Found writing raylib's binding 0.3.2 (2026-12-15). Spec §22.5 says `unsafe` vouches for a
static, never for which thread a function runs on, and `dz_check` said so in a comment, but
dropped every main-thread need inside `unsafe`, a call's too. So a function calling raylib's
`MemFree` inside `unsafe` passed without `#[main_thread]`, where the same call outside asked
for it (DZ0592), and a `#[main_thread]` function whose only such call was inside `unsafe`
was refused as needing nothing (DZ0593). Such a function could be run on another thread,
calling C that only the main thread may call. The `parallel for` check beside it already
held a call inside `unsafe`; the function's own check now does too.

What it caught: raylib's binding 0.3.1, whose `bytes_of` frees with `MemFree` inside
`unsafe`, no longer checks. raylib's allocators are `calloc`, `realloc` and `free`, so 0.3.2
marks them `thread_safe` in its recipe, and builds with `dz` before and after this; the
examples move to it in the same push. `tests/run/cinterop`'s `glyphs` read a C table with a
function that is not `thread_safe` inside `unsafe`, and is `#[main_thread]` now.

`tests/workspace/typed` has a `#[main_thread]` function whose call is inside `unsafe`, and
`tests/errors/main_thread_call_in_unsafe.dz` one without the attribute (DZ0592).

## Where the code is

| What | Where |
|---|---|
| Where a body's main-thread needs are kept | `crates/dz_check/src/check.rs`, `needs_main_thread_as` |
| A call's need | `note_main_thread_call`, beside it |
| The tests | `tests/workspace/typed/src/typed.dz` (`typed_tick_in_unsafe`), `tests/errors/main_thread_call_in_unsafe.dz` |
