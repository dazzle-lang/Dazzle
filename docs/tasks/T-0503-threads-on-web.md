---
id: T-0503
title: Threads on the web
milestone: M18
status: done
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

## Decided by the user (2026-12-15)

**Threads only for a program that starts one.** A web build uses Emscripten's pthreads, and so
needs the page served with the two isolation headers, only when the program can reach
`spawn` or `parallel`; one that cannot, breakout, is built without and runs on any host.
itch.io sends the headers when its "SharedArrayBuffer support" embed option is ticked;
GitHub Pages cannot send them, and whether CrazyGames does is not known (2026-12-15).

## Done (2026-12-15)

**Built as decided.** `dz build` reads the program's generated C: a module that calls the
runtime's `thread_start` (`spawn`) or `parallel_run` (`parallel`, `parallel for`) makes the
build compile every object, libraries and wrappers too, with `-pthread`, and link with a
pool of Web Workers made before `main` (`PTHREAD_POOL_SIZE` the browser's core count plus
four, strict, so a thread past it fails to start and `spawn` panics, saying every worker is
in use, rather than waiting for a worker the page makes only when `main` yields). It prints a
note naming the two headers. A program that starts none is built as before. `dz run --target
web` already sent the headers (T-0501).

**The check at start, the user's question (2026-12-15).** A threaded page carries
`web_threads.js` as its `--pre-js`: in a browser with no `SharedArrayBuffer` or a page not
isolated across origins, it puts what the host must send at the top of the page and in the
console, and stops before anything loads. Without it the page failed inside Emscripten's
start-up with nothing about the cause. Under Node it does nothing.

**Found in Firefox: a dropped thread kept its worker.** A thread dropped unjoined is detached,
and Emscripten gives a detached thread's worker back by a message the page's main thread
reads only when `main` yields; `tests/run/threads` drops forty running threads in a loop
that never yields, and ran out of workers in Firefox (not under Node). On the web the runtime
now keeps a dropped thread's handle on a list instead, and the next `thread_start` joins every
one that has ended, which gives its worker back at once.

**Tested.** `every_program_runs_on_the_web` runs `threads`, `channels`, `error_owned`,
`hazards_threads` and `roguelike_sim` now, 187 of 193 programs; `atomics`, `mutex` and
`thread_statics` start their threads from their own C library, which a web build does not
see, and stay host-only. `a_web_build_has_threads_only_when_it_starts_one` holds that
`hello` is built without threads and `threads` with, and that the threaded page, run as a
browser page that is not isolated, stops before `main` with the headers in its message. By
hand in Firefox, 2026-12-15: `threads` served with the headers printed its whole
`expected.txt`; served without, it showed the message and ran nothing. Not checked in Chrome
or Safari, nor on itch.io itself.

**Not done.** A C library's own threads on the web (the three programs above): the build
would have to know a library starts them, which a recipe could say. Not filed: none of
breakout's or the roguelike's libraries starts a thread.

**Where the code is**

| Piece | Where |
|---|---|
| Whether a program starts threads, and its flags | `crates/dz/src/cbuild.rs` (`starts_threads`, `web_thread_flags`, `WEB_THREADS`) |
| The check before `main` | `crates/dz/src/web_threads.js` |
| The headers | `crates/dz/src/web.rs` (`reply`) |
| Dropped threads joined on the web | `crates/dz_c/src/runtime.rs` (`dz_web_reap`, `dz_web_drop`) |
| `spawn`'s message on the web | `crates/dz_project/src/std/sync/thread.dz` (`NO_THREAD`) |
| Tests | `crates/dz/tests/run.rs` (`HOST_ONLY`, `a_web_build_has_threads_only_when_it_starts_one`) |
