---
id: T-1651
title: A local hides what a C header's macro says
milestone: none
status: done
kind: bug
area: interop
filed: 2027-01-02
---

Found while `cl.exe` was asked why it refused `tests/run/c_variable_names`, for a local that hides a header's variable (C4459). In most functions that is
harmless, and the one that uses the variable has its local called another name (T-0819). Two were not seen to:

- **What a macro says.** With `#define stateAdd state_add`, a function with a parameter `state_add` that called `state::stateAdd(2, 3)` called its parameter: an
  access violation with every C compiler, in 0.6.0 too. An `int` variable behind a macro would have given the parameter's value and said nothing.
- **What the compiler itself keeps for a moment.** A header's variable called `t_1` was hidden by the first such, `int32_t t_1 = (*(&t_1))`, which reads itself before it is set.

**Done.** The header reader keeps every name that a macro written by its name says (`Header::macro_names`), and a body that writes one of the header's macros calls
none of its locals so. Nor is a temporary called as anything of the library's that the body uses. With that, C4459 is never about a wrong read, and it is off for `cl.exe`.

| What | Where |
|---|---|
| the names of a body's locals | `library_names` and `local_names` in `crates/dz_c/src/lower.rs` |
| what the macros say | `type_macros` in `crates/dz_cppimport/src/clang.rs` |
| `cl.exe`'s warnings that are off | `MSVC_QUIET` in `crates/dz/src/cbuild.rs` |
| the test | `tests/run/c_variable_names` |
