---
id: T-1186
title: A typedef and a macro left out of an import say why
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-09): `typedef wchar_t wide;` then `c::wide`, and `#define SQ(x) …` then `c::SQ(3)`, were "module `c` has
no …" and no more, where §15.2 says that a program that names what is left out is told why. So were a typedef of a pointer, an array,
`void` and a variadic function pointer.

## Where the code is

| What | Where |
|---|---|
| a typedef with no name here | `crates/dz_cppimport/src/clang/constants.rs`, `nameless` |
| a function-like macro | the same file, `macro_def` |
| a name imported after all, left out of the list | `crates/dz_cppimport/src/clang.rs`, after `unpackable` |
| what a left out member's type is called | the same file, `refused` |

**Done** (2026-12-24). §15.2's import table has rows for `wchar_t`, a member of an enum with no name, a flexible array member and a
typedef of anything else, none of which it mentioned. A member of an enum with no name gave this machine's path to the header as its
type; it says what it is.

Tests: `crates/dz_cppimport/tests/import.rs`, `a_name_that_is_left_out_says_why`.
