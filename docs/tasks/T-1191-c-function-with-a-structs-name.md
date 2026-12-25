---
id: T-1191
title: A C function that shares a struct's name could not be called, and nothing said so
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-19). `struct info { int size; }; int info(const char *, struct info *);`, as POSIX's `stat` is: the
importer kept whichever came first and dropped the other without a word, a struct used after its function included, so what took
`struct late` was left out as "uses `::late`, which was not imported". `rename` then gave its new name to whichever was left.

## Where the code is

| What | Where |
|---|---|
| the names already taken, types' apart from the rest | `crates/dz_cppimport/src/clang.rs`, `claim` and `claim_type` |
| `rename`, and C's word before a type | `crates/dz_cppimport/src/lib.rs`, `rename`, `split_tag`, `DeclKind::tag` |
| which of the two the name is | `crates/dz_resolve/src/lib.rs`, `behind_type` |
| what a call of the type says | `crates/dz_check/src/check/paths.rs`, `not_a_value` |
| the type in a C++ wrapper, `struct ::q::info` | `crates/dz_c/src/wrap.rs`, `apart` |
| the names a binding draft gives | `crates/dz/src/bind.rs`, `unwritable_names` |

**Done** (2026-12-25). Both are imported. The name is the type's, since a program needs it to make what the function takes, and
since a call of a type could only be an error. A C++ header is the same, in a namespace too, and `dz bind`'s draft renames such a
function `stat_`.

Tests: `tests/run/c_renamed`; `tests/run/c_members.rs`, `a_c_function_with_a_types_name_is_told_of`; `tests/run/interop.rs`,
`a_recipes_rename_is_checked_against_the_header`; `tests/run/bindings.rs`; `dz_cppimport`'s `import.rs`.
