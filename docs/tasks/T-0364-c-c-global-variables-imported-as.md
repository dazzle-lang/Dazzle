---
id: T-0364
title: C and C++ global variables: imported as statics, or left out
milestone: M7b
status: done
kind: feature
area: interop
---

**Done (2026-12-05, r198), in the recommended form, the user's call.** A global variable
whose type crosses is a Dazzle `static` of its type (spec §7.7, §15.2), so §22.5's
`#[main_thread]` rule holds for it as for any static. C++ reaches one through a wrapper that
returns its address, `void* dz_w_shapes_counter_global_at_N(void)`, and an access is
`(*(int32_t*)dz_w_…())`; a C header's is `(*(int32_t*)&mini_frames)`. A reference, a
standard library type or a view is still left out with its reason. A class's non-constant
static data member is still left out, as it was.

**Split from T-0359 (2026-12-05)**, whose constants are built.

**What was missing.** `extern int counter_global;` in a header was left out, with "a global
variable; globals are not imported" in `dz api` and in the error a use of it got. ImGui
keeps its context in `GImGui`, a global pointer; a C library's `extern` tables and flags
are the same case.

## Where the code is

| What | Where |
|---|---|
| A variable read: a constant, a static, or left out | `Walker::variable` in `crates/dz_cppimport/src/clang.rs`; `DeclKind::Static` in `lib.rs` |
| Its symbol and its type | `crates/dz_resolve/src/lib.rs` (`SymbolKind::Static`); `collect_foreign` in `crates/dz_check/src/lib.rs` (`ItemSig::Static`) |
| `#[main_thread]` for it | the checker's statics rule, unchanged: a foreign static is a static |
| The wrapper returning its address | `static_symbol` and `units` in `crates/dz_c/src/wrap.rs`; `Gen::foreign_static` |
| An access | `ExprKind::Static` in `crates/dz_c/src/lower.rs` |
| Tests | `tests/run/cppinterop` (`bump_global`), `tests/run/cinterop` (`mini_frames`, `mini_table`); `crates/dz_driver/tests/globals.rs` (the mark, `unsafe`); `crates/dz_cppimport/tests/import.rs` (`a_namespace_constant_is_a_typed_const_and_a_variable_a_static`) |
