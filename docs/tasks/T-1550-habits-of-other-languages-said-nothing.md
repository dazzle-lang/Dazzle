---
id: T-1550
title: Habits of other languages were met with errors that named nothing
milestone: M12
status: done
kind: bug
area: parse
filed: 2026-12-29
---

`enum Shape { Dot, Ring(i32), Box(u8, u16) }`, as Rust and Swift write it, was five errors, each "expected a name, found" a bracket or a comma, and none said what to write; `Ring { r: i32 }` in an `enum` also ended the enum early, and the
rest of it was read as declarations. A `,` after a field, which every Rust struct has, took the next field with it. `true ? 1 : 2` was told about Rust's `?`. `int x = 5`, `x := 5`, `class`, `fn f(): i32`, `case 1:` and C's `for` were each
"expected" one token or another.

Each is one error now, and its help is what Dazzle writes. The `,` after a field and the `:` before a return type have a fix that `dz fix` applies.

`e--` at a line's end is C's; `a --b`, with something after it, is still a subtraction, and none of the words is reserved: a variable may be named `class`.

## Where the code is

| What | Where |
|---|---|
| The words | `crates/dz_parse/src/habits.rs` |
| `enum` and `union` bodies | `crates/dz_parse/src/item.rs`: `parse_enum`, `parse_union`, `parse_payload`, `payload_in_parens` |
| `++`, `--` | `at_step_by_one` in `crates/dz_parse/src/lib.rs` |
| C's `for`, `?:`, `int x` | `crates/dz_parse/src/stmt.rs`: `loop_of_c`, `expect_statement_end` |
| The tests | `tests/errors/variant_payload_in_parens.dz`, `habit_c_statements.dz`, `habit_other_declarations.dz` |
