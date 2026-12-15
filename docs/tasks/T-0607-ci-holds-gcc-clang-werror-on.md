---
id: T-0607
title: CI holds gcc and clang to -Werror on the generated C, as it holds msvc to /WX
milestone: none
status: done
kind: feature
area: testing
---

Invariant 7 says the generated C compiles warning-clean on more than one compiler. CI enforces
it only on the msvc row, whose `DZ_CFLAGS` is `/WX`. The linux (gcc), macos and windows
(clang) rows, and the sanitizer job, only print warnings, so a warning in generated C passes CI.

Two findings of 2026-12-12 were warnings gcc had already printed and nothing failed on:
T-0568 (`or return` in a function returning an optional writes a bare `return;`, undefined
behaviour in safe code, `-Wreturn-type`) and T-0578 (`-Winfinite-recursion`). T-0472 was found
the same way earlier: "CI's sanitizer jobs build without `-Werror`, so they passed."

The work:

- Set `cflags: -Werror` on the linux, macos and windows rows, and pass it to the sanitizer job.
- Check first that `DZ_CFLAGS` reaches only Dazzle's generated C, not an example's own C
  library sources (raylib, Box2D, …), which are not held to this rule.
- Fix, or turn into tasks, whatever turns red: T-0568 and T-0578 will, so this lands with
  them or after them.

Proposed on 2026-12-12, after the spec revision's findings (T-0568 to T-0605), as the cheapest
of the ways to stop safe code that is wrong from reaching `master` unseen.

## Where the code is

| Where | |
|---|---|
| `.github/workflows/ci.yml` | the `matrix` rows (`cflags`), `DZ_CFLAGS`, and the `sanitizers` job |
| `crates/dz/src/cbuild.rs` | where `DZ_CFLAGS` is added to the generated C's command line |

## Done (2026-12-15)

The linux (gcc), macos and windows (clang) rows set `cflags: -Werror`, which reaches the
generated C as `DZ_CFLAGS`, as msvc's `/WX` does; the sanitizer job sets `DZ_CFLAGS:
-Werror` too, and `asan_flags` in `run.rs` adds it to the sanitizers' own flags, which the
sanitizer tests set in place of the environment's. The bundled-TCC step clears it: TCC is not
one of the compilers invariant 7 holds the C to.

`DZ_CFLAGS` reaches only Dazzle's generated C and the link (`cbuild.rs`); an example's own C
libraries are built by `native::build_libraries` with their recipe's flags alone, and C++
wrappers take `DZ_CXXFLAGS`. So raylib's or Box2D's warnings stay theirs.

Nothing turned red here. T-0568 and T-0578, which the task expected to, were fixed on
2026-12-12. Measured on Linux before landing, with `DZ_CFLAGS=-Werror`: every `dz` and
`dz_c` test on gcc 14.2 (111 run tests among them, examples included), `run.rs` on clang 19.1,
and the sanitizer tests on clang 19.1. Not measured: Apple clang on macos and clang on
windows, which only CI runs; a warning there turns that row red, which is the point, and is
then a bug in the generated C. The tsan job still sets its own flags and is not held.

| What | Where |
|---|---|
| The rows, the sanitizer job, the TCC step | `.github/workflows/ci.yml` |
| The sanitizers' flags take `DZ_CFLAGS` | `crates/dz/tests/run.rs`: `asan_flags` |
| Where `DZ_CFLAGS` goes | `crates/dz/src/cbuild.rs`, `DZ_CFLAGS` (the generated C and the link) |


**Follow-up (2026-12-16).** The first full Windows run under `-Werror` failed `whole_program_benchmarks_agree_with_their_cpp_halves`: `nbody` and `short_threads` give both halves `-pthread`, which clang on Windows warns unused. The test and `tools/bench_programs.py` now leave it out on Windows, whose threads need no flag.
