---
id: T-0708
title: "A va_list form was imported, as GCC's record on Linux and a char * on macOS and Windows"
milestone: none
status: done
kind: bug
area: interop
---

D-0111 leaves the `va_list` forms (`vprintf`) out of an import: Dazzle cannot make a
`va_list`. The importer took one by what it stands for, which differs by target: GCC's
`__va_list_tag[1]` on x86-64 Linux, which `dz bind` caught by its `__` name and left unbound,
and a `char *` on Apple's arm64 and with MSVC, which imported `void vlog(const char *,
va_list)` as taking a `^mut i8` that any program could pass, and made `dz bind` set it apart
as a pointer function instead. `a_binding_is_generated_from_a_header` has failed on macOS
since it was written, and on Windows for the same reason (found 2026-12-15).

**Done:** a parameter or a type spelled `va_list`, `__builtin_va_list`, `__gnuc_va_list` or
`__darwin_va_list` is now unsupported, taken by its name before the typedef is seen
through, so a function with one is left out on every target, with the reason; `dz bind`
lists the free functions the import left out for one as not bound, as it did on Linux.

A callback *type* with a `va_list` parameter is still imported, differently on each system:
that is T-0709.

## Where the code is

| What | Where |
|---|---|
| A typedef's mapping, and the `va_list` check | `crates/dz_cppimport/src/clang.rs`, `map_type`, the `CXType_Typedef` arm |
| What `dz bind` lists as not bound | `crates/dz/src/bind.rs`, `va_list_forms`, and `internal` for `__va_list_tag` |
| What emits `__va_list_tag` in C | `crates/dz_c/src/types.rs`, the `__va_list_tag` case |
| The test | `crates/dz/tests/run.rs`, `a_binding_is_generated_from_a_header` |
