---
id: T-0746
title: A C++ function under static_text emits C that does not compile
milestone: M7b
status: done
kind: bug
area: interop
---

Found writing Dear ImGui's binding (T-0741): `static_text = ["ImGui::GetVersion"]`, and
`version() -> const &str { return ImGui::GetVersion() }` failed in the C compiler, "cannot
convert to a pointer type". A C++ function is reached through the `extern "C"` wrapper `dz`
writes (D-0146), which returns C++'s `const char*`, but the C side declared that wrapper from
the Dazzle signature, returning a `dz_str`, and `static_text` then measured the `dz_str` as if
it were the `const char*`. A C header's `static_text` function, called directly, was right
(T-0421).

The fix: a wrapper whose result is `const &str` is declared returning `const char*`, which
`static_text` measures as it measures a C function's. `tests/run/cppinterop` calls one,
`shapes::library_name`.

## Where the code is

| What | Where |
|---|---|
| a wrapped call's C declaration | `crates/dz_c/src/lower.rs`, `fn wrapped_call`, before `declare_wrapper` |
| `static_text`'s measuring | `crates/dz_c/src/lower.rs`, `fn static_text` |
| the test | `tests/run/cppinterop`, `shapes::library_name` |
