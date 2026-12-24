---
id: T-1036
title: A C name that is a Dazzle word is renamed in the recipe
milestone: M22
status: done
kind: feature
area: interop
filed: 2026-12-24
---

The last question of T-0971, which the user answered on 2026-12-24: a header's `match` is given another
name in the library's section of `dazzle.toml` (D-0217).

## Where the code is

| What | Where |
|---|---|
| the names changed, C's kept beside them | `crates/dz_cppimport/src/lib.rs`, `Header::rename`; `Decl::cpp`, `Field::c_name`, `Method::cpp_name` |
| the key read, and checked against the header | `crates/dz_project/src/lib.rs`, `Rename`, `renamed` |
| a field's name in the C | `crates/dz_check/src/lib.rs`, `FieldSig::header_name`; `crates/dz_c/src/types.rs`, `field_name` |
| `dz bind`'s | `crates/dz/src/bind.rs`, `unwritable_names`, `with_renames` |

**Done** (2026-12-24). Functions, types, constants, globals, namespaces, fields, methods and enumerators. An
import kept on disk is the header's own, so changing a `rename` reads nothing again.

`dz bind` writes a `rename` for what its first draft left out: a function, a type or a constant called by a word
Dazzle keeps, and a field, which kept its struct out of what the binding copies. The names it gives end in
`_`. Run again over a binding written before, it reads the header with the names that binding's recipe gives,
so what the person reviewed is still found, and leaves out what it did.

Not covered:

- The line over a function in a binding, `The library's `match_`: `int match_(int a)``, says the new name: a
  later `dz bind` finds the function by it. The manifest beside it says which is C's.
- A parameter needs none: a call does not name it.
- An overload set is renamed as one.
- What the preprocessor alone knows, a macro that is no number, is not imported and so not renamed.

Tests: `tests/run/c_renamed` on tcc, clang, gcc and cl; `crates/dz/tests/run.rs`,
`a_binding_renames_what_dazzle_cannot_name` and `a_recipes_rename_is_checked_against_the_header`;
`crates/dz_project/tests/manifest_keys.rs`.
