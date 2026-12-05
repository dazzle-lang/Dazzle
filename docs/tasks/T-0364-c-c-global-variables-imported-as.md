---
id: T-0364
title: C and C++ global variables: imported as statics, or left out
milestone: M7b
status: open
kind: feature
area: interop
---

**Split from T-0359 (2026-12-05)**, whose constants are built. This part needs the user's
decision, since spec §15.2 has a row that leaves variables out and no other form.

**What is missing.** `extern int counter_global;` in a header is left out, with "a global
variable; globals are not imported" in `dz api` and in the error a use of it gets. ImGui
keeps its context in `GImGui`, a global pointer; a C library's `extern` tables and flags
are the same case.

**The recommended form, for the user to take or not.** A global variable whose type crosses
is imported as a Dazzle `static` of that type (spec §7.7). It then follows §22.5: touching
it makes a function `#[main_thread]`, unless it is inside `unsafe`. C++ names it with a
mangled symbol, so the C reaches it through a wrapper that returns its address,
`int* dz_w_pr_counter_global(void)`, and an access lowers to
`(*dz_w_pr_counter_global())`. A C header's `extern` is reached directly by its name.

The other option is to keep leaving them out, as now, and let a program reach one through
a function its shim adds.

## Where the code is

| What | Where |
|---|---|
| A variable read, and left out | `Walker::variable` in `crates/dz_cppimport/src/clang.rs` |
| Statics in Dazzle | spec §7.7, §22.5; the checker's `#[main_thread]` rule |
| A wrapper | `Gen::callable` and `units` in `crates/dz_c/src/wrap.rs` |
| The spec's row | §15.2, "a global variable" |

**Done when**, if the user takes the recommended form: `tests/run/cppinterop` reads and
writes an `extern` variable from a function marked `#[main_thread]`, `tests/errors` has one
that touches it from a function without the mark, and §15.2's row and §21 say so.
