---
id: T-0705
title: "A literal of the type wanted, .{…}, a constant of it, .NAME, and #[flags] enums"
milestone: none
status: done
kind: feature
area: checker
---

D-0175, the user's call (2026-12-15), for raylib's binding with C enums as parameter types:
no path where the compiler already knows the type, as `.Variant` already was (D-0024),
and C's flag enums as Dazzle ones.

## Done

- **`.{ x: 1, y: 2 }` and `.{1, 2}`** parse as `ExprKind::DotLit` and are checked as a struct
  literal of the type wanted: `DZ0521` with nothing wanted, `DZ0501` where no struct is.
- **`.NAME`** is a constant of the struct wanted, before it is looked for as a variant; a
  struct with no such constant says "has no constant", with a suggestion.
- **`#[flags]` enums**: the attribute, each variant zero or one bit (`DZ0924`), `.{ .A, .B }`
  and `.{}` where one is wanted (the members cast to the backing type and OR-ed), `as` from
  any integer, no `switch` (`DZ0925`), no `Enum`, and `std`'s `Flags` (`has`, `insert`,
  `remove`), which every such enum has with no `impl`; its C is one helper per enum and
  function, `dz_flags_has__X` and the rest.

Spec §7.3, §7.4, §12.8, §20 and r291; `dz explain` has both codes. Tested by `typed/` and
`typeerrors/`, the parser's and formatter's `expressions.dz`, and `tests/run/flags_enum`, the
same under GCC and clang with `-Werror`.

## Where the code is

| What | Where |
|---|---|
| The syntax | `crates/dz_ast/src/lib.rs`, `ExprKind::DotLit`; `crates/dz_parse/src/expr.rs`, the `.` primary |
| The checks | `crates/dz_check/src/check.rs`: `dot_literal`, `dot_const`, `flags_literal`, the `switch` refusal, `check_cast` |
| The attribute and the bits | `crates/dz_resolve/src/walk.rs`, `attributes`; `crates/dz_check/src/lib.rs`, `flags_variants_are_bits` |
| `Flags` | `crates/dz_project/src/std/core/flags.dz`; `crates/dz_check/src/impls.rs`, `builtin_implements`, `is_flags_enum` |
| The C | `crates/dz_c/src/glue.rs`, `flags_fn`; `crates/dz_c/src/lower.rs`, the `Flags` method call and the cast to a flags enum |
