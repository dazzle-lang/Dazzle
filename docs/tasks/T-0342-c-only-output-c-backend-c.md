---
id: T-0342
title: C is the only output: the C++ backend removed
milestone: none
status: done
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
- ~~`import cpp` of C++ in `crates/dz_cppimport`~~: it stays. The C output reaches C++
  headers through generated wrappers (D-0146, [T-0352](T-0352-c-libraries-through-generated-c-wrapper.md),
  done 2026-12-05), and `examples/sdl3` and `tests/run/cppinterop` build through C.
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
- **The projects that use C++ were skipped (2026-12-05), and are back the same day:** C++
  support came back as a generator of C wrappers over C++ libraries,
  [T-0352](T-0352-c-libraries-through-generated-c-wrapper.md), and `examples/sdl3` and
  `tests/run/cppinterop` build and run through C.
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

**Done (2026-12-05).** The tests moved to C, then `crates/dz_cpp` was deleted with everything
only it used. What the C++ build had and the C build did not was ported first:

- **The tests.** Every `crates/dz/tests` binary builds through C: `run.rs`'s C++-only tests
  became C ones where they pinned a rule (`#[inline]` forced, `#line`s, the type table, LTO
  remembered, the fast linker, wrapping arithmetic, a moved-from union, a generated-C
  snapshot of `hello`), and went where they pinned C++ (the precompiled header, `to_chars`).
  The four `expected.cpp.txt` files went with them.
- **C bugs the tests found**: an enum's value-`switch` whose every arm returns fell off its
  end (-Wreturn-type), now `dz_unreachable()` after it; an empty loop deleted by the
  optimiser, now `-fno-finite-loops` and, under MSVC, `DZ_LOOP_ALIVE()`; `u16 * u16`
  overflowing C's `int`, now done in `uint32_t`; the manifest's `[build] optimize` ignored by
  the C build (`cbuild::optimize_of`); `--cxx` silently choosing the C++ backend.
- **Ported from the C++ build**: the debug build's fast linker (`mold`/`lld`), the memory of
  a toolchain that cannot link with LTO (`no-lto-<key>` in the cache), and the link-failure
  message naming what the linker could not find.
- **`[build] cc`**, with `--cc` and `DZ_CC`, names the C compiler; `cxx` names the C++ one,
  for the wrappers and C++ library sources only, and defaults to the C compiler's own driver.
- `dz cpp` and `--backend cpp` are errors that say the backend is gone; `dz c` writes the C.
  CI runs every row through C (`DZ_CC`, `DZ_CFLAGS: /WX` on MSVC, tsan on clang and gcc),
  `tools/bench_programs.py` builds the Dazzle half through C, and `bench_history.py` keeps
  C runs apart from the C++ ones recorded before. `tools/c_sweep.py`, which compared the two
  outputs, went. The C++ build's cache folders (`std-<hash>/` at the cache's top) are pruned
  by the C build, as nothing else would.
- Spec §16 is rewritten for C, and §0.1, §3.1, §8, §9, §10, §12, §13 and §17 no longer
  describe C++ output (r189); CLAUDE.md's invariant 7 is about C.

**Where the code is**

| What | Where |
|---|---|
| C emission and its runtime | `crates/dz_c/src/` (`runtime.rs` the runtime, `effects.rs` which loops have none) |
| C and C++ header import | `crates/dz_cppimport/src/` |
| The C build | `crates/dz/src/cbuild.rs` (`build`, `cmd`, `Compilers`, `c_compiler`, `cxx_of`, `optimize_of`) |
| The fast linker, LTO's link, a link failure | `crates/dz/src/build.rs` (`fast_linker`, `thin_lto_link`, `linker_failure`) |
| `--backend`, `dz c`, `dz test`, `dz bench` | `crates/dz/src/main.rs` (`backend`, `with_mode`, `cmd_harness`) |
| The no-op build's stamp | `crates/dz/src/fresh.rs` (`write`) |
| Module reuse | `crates/dz/src/reuse.rs`; `select` in `dz_driver::analyse_selecting` |
| The shared `std` and wrappers, the cache's pruning | `crates/dz/src/shared.rs` |
| `[build] cc` | `crates/dz_project/src/lib.rs` (`BuildConfig::cc`) |
