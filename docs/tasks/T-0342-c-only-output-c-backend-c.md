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

**Decided (2026-12-03, the user's calls).**

- **Parity first.** Before `dz_cpp` goes, the C build gains what only the C++ build has, so
  no user sees a regression at any step: `dz test` and `dz bench` (`Mode::Tests`,
  `Mode::Benches`, built through C++ today), the no-op build that analyses nothing when
  nothing changed (`fresh.rs`, T-0192), the reuse of unchanged modules' analysis
  (`reuse.rs`, T-0197), and a `std` compiled once and shared (`shared.rs`). Then C becomes
  the default, the tests move to it, and the C++ side is deleted.
- **The manifest keeps `cpp`**: `{ cpp = "…" }`, `[cpp]`, `[cpp.libs.*]` and
  `[cpp.instantiate]` stay as they are spelled, to be decided later.
- **`examples/sdl3` is left as it is.** A C++ library does not build through the C output,
  and its ImGui panel is C++; C++ support may come back one day. Whether `dz_cppimport`'s
  C++ parsing (classes, templates, overloads) is deleted or left dormant is asked when the
  deletion comes.
- **A debug build takes TCC**, and Dazzle carries it, so installing Dazzle is enough to build
  and run: [T-0347](T-0347-dz-ships-tcc-building-running-needs.md).
- **The projects that use C++ are skipped, not ported (2026-12-05).** `examples/sdl3` and
  `tests/run/cppinterop` are left as they are and no longer built or tested; `dz_cppimport`'s
  C++ parsing is left untouched, not deleted. C++ support comes back as a generator of C
  wrappers over C++ libraries: [T-0352](T-0352-c-libraries-through-generated-c-wrapper.md).
  `tests/bench`'s C++ baseline stays: its header is C, and the C build compiles its `.cpp`
  sources and links them through the C++ driver.

**Done so far (2026-12-03).**

- **`dz test` and `dz bench --backend c`**: `dz_c::emit` takes a `Mode`. A program leaves
  every `#[test]` and `#[bench]` function out; a test or benchmark binary keeps its own kind,
  and its `main` lists them (`--list`) or runs the one named, a benchmark timed as the C++
  harness times it (`harness_main`). `cbuild::build` is the C build with the program's or a
  harness's mode and output directory (`build/c`, `build/c/test`, `build/c/bench`).
  `crates/dz/tests/harness.rs` runs through both backends.
- **`blackbox` in C**: it was passed through as it was, so `tests/bench` timed an empty
  loop at 1 ns. Now the value goes through memory and a barrier, `DZ_BLACKBOX`.
- **The no-op build**: `dz build --backend c` with nothing changed answers from a stamp
  (`fresh::write_linked`), in 3 to 6 ms, as the C++ build does (T-0192); the C build's key
  ends `backend c`, and `DZ_CC`, `DZ_CFLAGS` and `DZ_LDFLAGS` are in every key.
- **ThinLTO's cache on Windows**, as `lld-link` spells it (`/lldltocache:`): a one-line
  edit's release build of the 100-module project linked in 5.4 s without it, 0.39 s with.

The 100-module project (`tools/bench_scale.py`), a release `dz`, clang, Windows; seconds:

| | from clean | nothing changed | leaf edit | root edit |
|---|---|---|---|---|
| debug, C++ | 10.5 | 0.08 | 2.65 | 1.70 |
| debug, C | 6.4 | 0.06 | 2.73 | 2.87 |
| release, C++ | 17.2 | 0.08 | 3.34 | 1.82 |
| release, C (with the cache) | 12.9 | 0.06 | 3.0 | |

An edit spends its time differently. C++ skips ownership, instantiation and emission for the
modules it cannot affect (`reuse.rs`, 0.08 s), then compiles for 1.4 s. C runs those three
for the whole program (ownership 0.47 s, instantiation 0.27 s, emitting C 1.2 s), then
compiles and links in 0.19 s.

**Module reuse and the shared `std` are three tasks of their own**, the user's full redesign
(2026-12-03): each module's C a pure function of its own inputs, so an edit compiles one
file ([T-0348](T-0348-c-build-emits-only-modules-edit.md), done); only the affected modules
lowered ([T-0349](T-0349-c-build-lowers-only-modules-edit.md), done); `std` compiled once per
user ([T-0350](T-0350-c-build-compiles-std-once-per.md), done 2026-12-04). With them the C
build has the parity asked for above. C is the default since [T-0351](T-0351-c-default-backend-backend-cpp-keeps.md) (2026-12-04), the tests that pin C++ naming `--backend cpp`; what is left is moving those tests to C,
and the C++ side deleted.

**Where the code is**

| What | Where |
|---|---|
| C++ emission and runtime shim | `crates/dz_cpp/src/` (`runtime.rs` the shim) |
| C emission (what replaces it) | `crates/dz_c/src/` |
| C and C++ header import | `crates/dz_cppimport/src/` |
| The backend chosen per build | `crates/dz/src/main.rs` (`--backend c`), `crates/dz/src/cbuild.rs` |
| `dz test`, `dz bench` | `crates/dz/src/main.rs` (`cmd_harness`), `dz_c::Mode`, `harness_main` in `crates/dz_c/src/lib.rs` |
| The C build, as a step others call | `cbuild::build` (returns `Built`) |
| The no-op build's stamp | `crates/dz/src/fresh.rs` (`write` for C++, `write_linked` for C) |
| Module reuse, C++ only so far | `crates/dz/src/reuse.rs`, `emit_reusing` in `main.rs`; `select` in `dz_driver::analyse_selecting` |
| The shared `std`, C++ only | `crates/dz/src/shared.rs`, `build.rs` |
