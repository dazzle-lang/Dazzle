---
id: T-0501
title: Building for the web through Emscripten
milestone: M18
status: done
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

## Done (2026-12-15)

Built against Emscripten 7.0.5 (installed under `~/emsdk` on this machine, the user's OK) and
run: breakout plays in Firefox (T-0504), and 178 of the run corpus's 196 programs, built for
the web and run by Node, print what they print on the desktop; the rest are listed in T-0502.

- **`emcc` found** (`dz_project::find_emcc`): on the `PATH`, else `$EMSDK/upstream/
  emscripten/`; `--cc` names another. Never `DZ_CC`, `DZ_CXX` or `[build] cc`/`cxx`, which
  name the host's compilers. Without one, `dz build`, `dz run` and `dz fetch` say how to
  install it before analysing anything; `dz check` and `dz c` need none.
- **The compile**: clang's flags, less `-fstack-clash-protection` (no guard page in
  WebAssembly; it was chosen by the host's `cfg!`), less LTO and the fast-linker choice
  (`wasm-ld` spells them its own way; to be measured before they are turned on). The C++
  driver is `em++`. A recipe's libraries and the wrappers over C++ headers have
  `-fexceptions`, which Emscripten leaves off, so a C++ throw is the wrappers' panic
  (`cppthrow`), not an abort of the page.
- **The link**: `-sALLOW_MEMORY_GROWTH=1 -sSTACK_SIZE=1MB -sASYNCIFY=1 -sEXIT_RUNTIME=1`,
  `-sSTACK_OVERFLOW_CHECK=2` in a debug build, and `-fexceptions` with C++
  (`cbuild::web_link_flags` says why each), into `build/web/<name>.html` with its `.js`
  and `.wasm` (`web::page_dir`).
- **The runtime**: no fault handler under `__EMSCRIPTEN__` (`DZ_NO_FAULT_HANDLER`). The rest
  of its POSIX half compiled warning-clean under `emcc` as it was.
- **`dz run --target web`** (`web::serve`): the page's folder served on `127.0.0.1` from
  port 8000, never cached, isolated across origins for T-0503's `SharedArrayBuffer`, and
  opened in the system's browser.
- **A thread** on the web is a panic that says why (T-0659), not a hang; a compile-time
  refusal is T-0503's to decide with threads themselves.

Left, each a task: a recipe built by CMake ([T-0662](T-0662-recipe-built-by-cmake-built-for.md)),
a `usize` literal checked against 64 bits ([T-0660](T-0660-usize-or-isize-literal-checked-against.md)),
and running the corpus in CI (T-0502).

**Where the code is**

| Piece | Where |
|---|---|
| The C build: compiler, flags, the runtime's files | `crates/dz/src/cbuild.rs` (`web_c_compiler`, `web_link_flags`, `library_flags`, `cxx_of`), `crates/dz/src/native.rs` |
| Finding `emcc` | `crates/dz_project/src/lib.rs` (`find_emcc`) |
| The page's folder, the server | `crates/dz/src/web.rs` |
| The refusals without Emscripten | `crates/dz/src/cbuild.rs` (`cmd`), `crates/dz/src/main.rs` (`cmd_fetch`) |
| The runtime, split by system | `crates/dz_c/src/runtime.rs` (`DZ_NO_FAULT_HANDLER`) |
| A recipe's libraries built | `crates/dz/src/cbuild.rs`, `crates/dz/src/native.rs` (`build_libraries`, `build_cmake_libraries`), `crates/dz_project/src/lib.rs` |
