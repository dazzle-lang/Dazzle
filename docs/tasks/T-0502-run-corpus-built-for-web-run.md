---
id: T-0502
title: The run corpus built for the web and run under Node, in CI
milestone: M18
status: open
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

**Where the code is**

| Piece | Where |
|---|---|
| The run corpus's runner | `crates/dz/tests/run.rs` |
| CI | `.github/workflows/` |
