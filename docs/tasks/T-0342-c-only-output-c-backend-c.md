---
id: T-0342
title: C is the only output: the C++ backend and C++ header import removed
milestone: none
status: open
kind: feature
area: codegen
---

**What it is.** [D-0145](../decisions/D-0145-c-is-the-foreign-interface-and.md) was decided on
2026-12-02, option 1: Dazzle's output is C and its foreign interface is the C ABI.
[T-0341](T-0341-c-backend-builds-every-program-c.md) has the C backend building every program
the C++ one does on Linux and macOS (done 2026-12-03); once
[T-0345](T-0345-c-output-builds-runs-on-windows.md) has it on Windows too, the C++ side goes:

- `crates/dz_cpp` (the emitter and its runtime shim) and the C++ compiler flags; `dz build`
  and `dz run` build through `dz_c` by default, with the C compiler chosen as a C++ one is
  today (clang, GCC, MSVC or TCC; a fast one for a debug build by D-0145's direction), and
  `--backend` left for Cranelift (T-0343).
- `import cpp` of C++ in `crates/dz_cppimport`: classes, overloads, templates (spec §15.3,
  §15.4) and exporting to C++ (§15.5). C headers stay as they are.
- The programs that use C++: the Dear ImGui part of `examples/sdl3` (through cimgui, its C
  API, or without ImGui), `tests/run/cppinterop`, and `tests/bench`'s C++ library. (The
  worker code of `tests/run/atomics`, `mutex` and `thread_statics` is C already, T-0341.)
- The four `expected.cpp.txt` files under `tests/run` (`discarded_move`, `optionals`,
  `generic_methods`, `default_bodies`), the C++ output's extra drops of its own
  temporaries, and `cpp_expected` in `crates/dz/tests/run.rs`, which reads them; the C++
  backend's tests then read `expected.txt` or go with it.
- `crates/dz/tests`' integration tests (`matrix`, `deep`, `api`, `reuse`, `stamp`, `doc`),
  which drive only the C++ pipeline today: they move to the C output.
- Spec §0.1, §15 and §16, a §21 row for the language change, CLAUDE.md's invariant 7 and its
  description of the layout, and the manifest's `cpp = "…"` spelling (perhaps `c = "…"`,
  the user's call).

**Where the code is**

| What | Where |
|---|---|
| C++ emission and runtime shim | `crates/dz_cpp/src/` (`runtime.rs` the shim) |
| C emission (what replaces it) | `crates/dz_c/src/` |
| C and C++ header import | `crates/dz_cppimport/src/` |
| The backend chosen per build | `crates/dz/src/main.rs` (`--backend c`), `crates/dz/src/cbuild.rs` |
