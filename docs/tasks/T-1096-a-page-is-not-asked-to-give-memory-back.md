---
id: T-1096
title: A page with some memory printed "unsupported syscall: __syscall_madvise"
milestone: none
status: done
kind: bug
area: memory
filed: 2026-12-24
---

GAME-48 of `docs/audit-game-2026-12-24.md`. A list of 200,000 strings built for the web and run in Node
gave the right answer after "warning: unsupported syscall: __syscall_madvise" four times.

A region gives the pages of a large hole back to the system (`SCOPE_DISCARD`, `docs/memory.md` section 5),
with `madvise` on every system but Windows. The web has no region stack, but its regions' heap chunks have
holes as any do. WebAssembly's memory only grows, so there is nowhere to give a page back to:
`dz_pages_give_back` does nothing there now. The hole is kept and used again as before.

**Measured**: nothing a desktop build compiles has changed, the new lines being under `__EMSCRIPTEN__`, so
`tools/bench_ab.py` was not run. On the web the call did nothing but warn, so what a page holds is the same.

Tests: `a_page_with_a_large_list_says_nothing_of_its_memory`; and `every_program_runs_on_the_web` fails any
program Emscripten says "unsupported syscall" of. Both need Emscripten, and run in CI's `web` job.

## Where the code is

| What | Where |
|---|---|
| Giving pages back | `dz_pages_give_back` in `crates/dz_c/src/runtime/clock_and_pages.c` |
| Who asks | `ScopeArena::discard` in `crates/dz_project/src/std/memory/scope_arena.dz` |
| The tests | `crates/dz/tests/run/web.rs` |
