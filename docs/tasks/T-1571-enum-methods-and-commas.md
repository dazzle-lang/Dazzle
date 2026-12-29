---
id: T-1571
title: An enum's own methods, and commas between a struct's fields
milestone: M12
status: done
kind: feature
area: type system
filed: 2026-12-29
---

From a real project's report, 2026-12-29, whose number 6 was that an enum has no methods; the owner chose `impl` blocks and asked for the commas with it (D-0280).

An enum's blocks are joined to it before resolution, as a struct's are (D-0139), and its methods kept as a union's. What read a method's file, or a type's methods, from structs alone asks for any type's now.

Found with it: `dz fmt` gave the comment at the end of `A, B // why` to `A`; and a union's method could not be a value, `Shape::area`.

`tests/run/enum_methods` on clang, gcc, `cl` and TCC, `tests/errors/enum_impl_block.dz`, and `a_field_may_end_with_a_comma` in the parser's tests.

## Where the code is

| What | Where |
|---|---|
| Blocks joined to the enum | `crates/dz_resolve/src/methods.rs`; `EnumDecl::methods` |
| Its methods' signatures, and the names it may not use | `ItemSig::Enum`, `reserved_enum_method`, `crates/dz_check/src/collect.rs` |
| `Dir::first()` and `Dir::is_north` as a value | `crates/dz_check/src/check/calls.rs`, `assoc_item` in `check/paths.rs` |
| The comma | `crates/dz_parse/src/item.rs`, the loop over members |
| A comment after several on a line | `before_next`, `crates/dz_fmt/src/lib.rs` |
