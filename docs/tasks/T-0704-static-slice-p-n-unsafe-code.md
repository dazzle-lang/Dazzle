---
id: T-0704
title: "static_slice(p, n): unsafe code views C memory kept for good as a const &[]T"
milestone: none
status: done
kind: feature
area: checker
---

D-0176, the user's call (2026-12-15), for raygui's `GuiGetIcons`: a table raygui never
frees nor writes, which the binding should return as a `const &[][8]u32` with no copy. A
`const &[]T` is static storage nothing kills (§5.3), and nothing but the compiler made one.

## Done

`static_slice(p, n)` is a builtin, as `memcpy` is: only `unsafe` code calls it (`DZ0528`),
`p` is a `^T` or `^mut T` to the first element (`DZ0501` for anything else, a `^void`
included), and the result is a `const &[]T`. The C is the slice struct, its pointer passed
through `dz_static_ptr`, which panics on null where the call is written. §5.3 and r290 say
so.

`tests/run/cinterop` views `mini`'s static glyph table as a `const &[][4]u32` returned from a
function, under GCC and clang with `-Werror`; `tests/run/static_slice_null` panics on null;
`tests/errors/static_slice_outside_unsafe.dz` is the call outside `unsafe` and one given a
slice.

## Where the code is

| What | Where |
|---|---|
| The name | `crates/dz_resolve/src/lib.rs`, `BUILTIN_FNS` |
| The check | `crates/dz_check/src/check.rs`, `static_slice_call`, called with the builtins |
| The C | `crates/dz_c/src/lower.rs`, the `"static_slice"` builtin arm; `dz_static_ptr` in `runtime.rs` |
