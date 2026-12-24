---
id: T-1134
title: A C typedef of a number is imported by its name
milestone: M22
status: done
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-46](../audit-game-2026-12-24.md#game-46), answered by the owner on 2026-12-24.

Decided in D-0239: **A typedef of a number is imported as an alias of the type it is on the target**: `gl::GLsizeiptr` is `i64` on a desktop and `i32` on the web, and `n as gl::GLsizeiptr` is right on both.

## Where the code is

| What | Where |
|---|---|
| the typedef read | `crates/dz_cppimport/src/clang/constants.rs`, `typedef`; `clang.rs`, `scope`, `names_number` |
| what it is imported as | `crates/dz_cppimport/src/lib.rs`, `DeclKind::TypeName`, a callback's too |
| the type it names | `crates/dz_check/src/lib.rs`, `ItemSig::TypeAlias` |
| hover and `dz api` | `crates/dz_lsp/src/ide.rs`, `foreign_decl` |

**Done** (2026-12-24). The way a callback's typedef was imported took it: a name for a type, with no symbol of
its own in the type. A number's typedef is read last, so a tag of the same name keeps it.

Hover and `dz api` say what each is on this target, `type GLsizeiptr = isize`; a callback's typedef showed its
name alone before, and shows its type now. `dz bind` exports the names beside the header's other types, and
its own signatures still write the number: which name a parameter was written with is lost by then.

Tests: `tests/run/c_number_names`; `crates/dz_cppimport/tests/import.rs`,
`a_typedef_of_a_number_is_a_name_for_it`; `crates/dz_lsp/src/ide.rs`'s hover; `tests/run/interop.rs`,
`a_c_number_s_name_is_the_number`.
