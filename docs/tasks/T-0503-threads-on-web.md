---
id: T-0503
title: Threads on the web
milestone: M18
status: open
kind: design
area: concurrency
---

**In the 0.5 plan** (set by the user on 2026-12-09). **The user's preference, 2026-12-09:
keep multithreading on the web**, settled when it is built ("not something to worry about
now").

**What it is.** Dazzle's threads (§22) are `spawn`, `parallel` blocks, `parallel for` and the
pool of workers that runs them. In a browser, threads are Web Workers sharing one memory, a
`SharedArrayBuffer`, and Emscripten builds C's threads on them (`-pthread`). A page may use a
`SharedArrayBuffer` only when its server sends two headers that isolate it from other origins
(`Cross-Origin-Opener-Policy: same-origin` and `Cross-Origin-Embedder-Policy: require-corp`).

**Why it matters.** The roguelike runs games side by side in a `parallel for`, and the ECS
benchmark splits its systems across cores; a web build that drops threads cannot run them as
written. On the other side, a page served by a host that cannot send those headers fails to
start at all if it was built with threads.

**What was weighed, 2026-12-09.** Two ways:

1. **Threads, through Emscripten's pthreads.** The pool's workers are Web Workers; `dz run
   --target web` serves the headers; a page says plainly when its host has not. The main
   thread must not block on a lock in a browser, which the frame loop
   ([T-0500](T-0500-game-frame-loop-in-browser-which.md)) has to respect, and Asyncify and
   pthreads interact.
2. **One thread on the web:** `parallel` runs its passes in turn and `spawn` is refused there.
   Simpler, and it runs on any host.

The user prefers the first. What it costs is measured when it is built: a page that cannot get
the headers, and whether a build with no `parallel` in it should still need them.

**Where the code is**

| Piece | Where |
|---|---|
| The pool of workers and threads in the runtime | `crates/dz_c/src/runtime.rs` |
| The pool and `spawn` in `std` | `crates/dz_project/src/std/` |
