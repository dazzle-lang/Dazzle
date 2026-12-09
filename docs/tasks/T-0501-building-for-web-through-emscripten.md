---
id: T-0501
title: Building for the web through Emscripten
milestone: M18
status: open
kind: feature
area: build
---

**In the 0.5 plan** (set by the user on 2026-12-09). After
[T-0499](T-0499-targets-dz-build-target-web-capabilities.md) has made a target.

**What it is.** `dz build --target web` turns a program into a page: `dz` writes C as for
any target, compiles it and its C libraries with Emscripten's `emcc`, and leaves
`build/web/<name>.html`, `.js` and `.wasm`. `dz run --target web` serves that folder on
localhost and opens it in a browser.

**Why it matters.** It is the web: the same game a player downloads, played from a link.
Emscripten, not plain clang's `wasm32` target, because it brings what a C game expects: a C
library, OpenGL ES through WebGL, a file system, input, audio, and the frame loop's callback.

**What it would take.**

- Finding Emscripten: `emcc` on the path or `EMSDK`, with an error saying how to install it
  when neither is there. `dz` does not ship it (it is large and has its own installer), as it
  does TCC.
- The runtime on `wasm32`: what C11 and POSIX calls it makes that Emscripten has or lacks,
  the clocks, and the region stack on 32 bits ([T-0479](T-0479-regions-on-targets-without-region-stack.md):
  Emscripten has `mmap` but no real reserve-then-commit, which T-0479 decides for).
- Generated C warning-clean under `emcc` as under clang (invariant 7).
- The C libraries a recipe names built by `emcc` too, with the recipe's `target.web` table.
- Threads as [T-0503](T-0503-threads-on-web.md) settles them; until then a web build that
  runs anything in parallel says why it cannot, by a diagnostic, not a link error.
- `dz run --target web`: a small static file server inside `dz`, on localhost only.

Compiler work (`docs/log/`), not a language change.

**Where the code is**

| Piece | Where |
|---|---|
| The C build: compiler, flags, the runtime's files | `crates/dz/src/cbuild.rs`, `crates/dz/src/native.rs` |
| The runtime, split by system | `crates/dz_c/src/runtime.rs` |
| A recipe's libraries built | `crates/dz/src/cbuild.rs`, `crates/dz_project/src/lib.rs` |
