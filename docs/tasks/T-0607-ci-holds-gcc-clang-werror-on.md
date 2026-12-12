---
id: T-0607
title: CI holds gcc and clang to -Werror on the generated C, as it holds msvc to /WX
milestone: none
status: open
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
