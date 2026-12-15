---
id: T-0502
title: The run corpus built for the web and run under Node, in CI
milestone: M18
status: done
kind: feature
area: testing
---

**In the 0.5 plan** (set by the user on 2026-12-09), beside
[T-0501](T-0501-building-for-web-through-emscripten.md).

**What it is.** Every program in `tests/run/` built with `--target web` and run by Node
(Emscripten's output runs there as well as in a page), its output compared with the same
`expected.txt` the desktop build is held to. A CI job installs Emscripten and runs it on every
push that reaches the pipeline.

**Why it matters.** It is the first time Dazzle runs on a 32-bit `usize`, and the corpus is
what finds what that breaks: a size computed as 64 bits, a hash, a format of a `usize`, a
struct's layout. A browser cannot be driven in CI cheaply; Node can, so the corpus is the web
target's test and breakout in a page ([T-0504](T-0504-breakout-in-browser.md)) its proof.

**What it would take.** A runner beside `tests/run`'s that builds for web and runs `node
<name>.js`; what cannot run there (threads until [T-0503](T-0503-threads-on-web.md), a
window) is listed with the reason, not skipped silently; the job in
`.github/workflows/`, pinned to an Emscripten version as clippy and rustfmt are pinned to a
toolchain. Compiler and CI work.

## What a first run found (2026-12-15)

With T-0501 built, every program here was built for the web in a debug build and run by Node
against its `expected.txt`: 178 of 196 the same, with no warning from `emcc`. The rest:

- **Threads** (T-0503): `atomics`, `channels`, `error_owned`, `hazards_threads`, `mutex`,
  `thread_statics`, `threads`. Each now panics, "a web build has no threads yet" (T-0659).
- **What the desktop's output says of the desktop**: `optional_refs` prints pointer sizes, 8
  where the web's are 4; `region_stack` tests the region stack, which the web has not
  (T-0479); `flags` has a deliberate mistake in another system's `#if` branch, which the
  web's flags choose; `cpphazards` prints `SIZE_MAX`. Each needs a second expected output,
  or to be listed as the host's with its reason.
- **`hazards_arith`**: a `usize` literal too big for 32 bits, which the checker accepts
  (T-0660) and `emcc` warns of.
- **C++**: `cppinterop` and `cpphazards` cannot read their header for the web (T-0661);
  `cmake` is built by CMake (T-0662).
- `breakout_sim` and `roguelike_sim` name their game by a path from the repository, so a
  runner that copies a program elsewhere must keep that path; in place, `breakout_sim`
  passes and `roguelike_sim` needs threads.

The script that ran it built three at a time, about forty minutes on this machine; a
release build was not run.

## Done (2026-12-15)

`every_program_runs_on_the_web` in `run.rs` builds every `tests/run` program with `--target
web`, four at a time (`DZ_WEB_JOBS`), and runs its `.js` under Node: 182 of 193 match. A
program whose output is the target's has `expected.web.txt` (`hazards_arith`, after T-0660,
and `optional_refs`, which prints pointer sizes); `flags` lists `OS_WEB` among the platforms
now. The eleven left are `HOST_ONLY`, each with why, and a name there that is no program
fails the test, as does one that `emcc` warns about:

- threads, until T-0503: `atomics`, `channels`, `error_owned`, `hazards_threads`, `mutex`,
  `thread_statics`, `threads`, `roguelike_sim`;
- C++ headers that include the standard library, until T-0661: `cppinterop`, `cpphazards`;
- the region stack, until T-0479: `region_stack`.

CI's `web` job installs Emscripten 7.0.5, pinned and cached, finds libclang as the other jobs
do, and runs it with `DZ_CFLAGS=-Werror`. Here the first run, cold, took about 40 minutes;
with Emscripten's and `std`'s caches warm, 47 s. A release build is not run on the web.

**Where the code is**

| Piece | Where |
|---|---|
| The run corpus's runner | `crates/dz/tests/run.rs` |
| The web runner | `crates/dz/tests/run.rs`: `every_program_runs_on_the_web`, `web_run`, `HOST_ONLY` |
| CI | `.github/workflows/ci.yml`, job `web` |
