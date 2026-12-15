---
id: T-0709
title: "A callback type with a va_list parameter is imported, differently on each system"
milestone: none
status: open
kind: bug
area: interop
---

Left by T-0708 (2026-12-15). A function with a `va_list` parameter is now left out on every
system, but a callback *type* with one, `typedef void (*LogFn)(int, const char *, va_list)`
or raylib's `TraceLogCallback`, is still imported: its parameters are mapped from the
canonical type, where the typedef's name `va_list` is gone, so it is `fn(…, ^mut
__va_list_tag)` on x86-64 Linux and `fn(…, ^mut i8)` on Apple's arm64 and with MSVC. A
function taking one, `set_log(LogFn)`, is set apart under `#[review]` by `dz bind`, so
nothing calls it unreviewed, but the import is not the same on each system, and a Dazzle
function given as such a callback would be handed a `va_list` it can do nothing with.

**What to do.** In `map_type`, map a function pointer from its type as written, not its
canonical type: the `CXType_Typedef` arm maps `clang_getCanonicalType(t)`, so map
`clang_getTypedefDeclUnderlyingType` of its declaration instead when that is a pointer to a
function, and in the `CXType_Pointer` arm give `function_pointer` the pointee as written
(a `CXType_FunctionProto`, through any `Elaborated` or paren sugar) rather than
`canonical`, so `clang_getArgType` reaches the `va_list` check T-0708 added and the callback
type is left out, with the reason. Its other parameters are then mapped through their
typedef names too, as a function's are (`size_t`, `int64_t`): check that no binding's
callback changes type (raylib's, miniaudio's, SDL's in `examples/`). Then
`a_binding_is_generated_from_a_header` expects `set_log` among the not bound, and `LogFn`
not exported; it runs on all three systems in CI.

## Where the code is

| What | Where |
|---|---|
| A typedef's mapping, and the `va_list` check | `crates/dz_cppimport/src/clang.rs`, `map_type`, the `CXType_Typedef` arm |
| A pointer's mapping, which calls `function_pointer` with the canonical pointee | `map_type`, the `CXType_Pointer` arm |
| A callback's parameters | `crates/dz_cppimport/src/clang.rs`, `function_pointer` |
| What `dz bind` lists as not bound | `crates/dz/src/bind.rs`, `va_list_forms`, and `internal` for `__va_list_tag` |
| The test | `crates/dz/tests/run.rs`, `a_binding_is_generated_from_a_header` |
