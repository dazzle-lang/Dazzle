---
id: T-1439
title: A line after a cast to nested type arguments is read as part of the cast
milestone: none
status: done
kind: bug
area: parse
filed: 2026-12-27
---

A type ends its line (spec §2.2), and T-0583 made that so for one that ends in `>>` or `?`, where the lexer writes no terminator. But it asked only where a statement ends, and a cast's value may go on:

```dz
let q = n as ^mut List<List<i32>>
q^.clear()                            // DZ0205: comparison operators cannot be chained
let a = n as i32?
-b                                    // no error: read as `(n as i32?) - b`
```

Found by `tools/fuzz_std_views.py` (T-1421), whose programs reach a list of lists through an address.

- **After `>>`**, what the next line started with was taken for an operand, which no cast is followed by, so the `<` was read as less-than. That is the error above, for a next line that starts with a name, a
  number, `(`, `[`, `!`, `~`, `.` and more.
- **After `>>`, `?` or an open range, `3..`**, a next line that started with what is an infix operator too went on with the value, with no error: `-x`, `&x`, `..3`. Two statements became one.

Both ask now whether the line ended in the file, as the statement's end does. After each of the three endings, a line is read as it is after a type that ends in one `>`, whatever it starts with: 33 starts are held to that.
On the same line nothing changes, nor inside parentheses that close on the next, and a shift that ends its line still goes on.

**Not fixed: in what a macro expands to**, `>>`, `?` and `..` still take the next line, as they did for T-0583's statements: `let q = $n as ^mut List<List<i32>>` with `q^.clear()` under it is `DZ0205` at the
invocation, and `let a = $n as i32?` with `-a` under it is one statement. An expansion's tokens are not one file's, so the parser cannot ask where a line ended. A `;` does not help: `normalise` in `crates/dz_macro/src/template.rs` drops it after a token that may continue a line, where the lexer keeps one that is written (T-0962).

## Where the code is

| What | Where |
|---|---|
| whether a line ended after the last token, unsaid by the lexer | `prev_hid_line_end` in `crates/dz_parse/src/lib.rs` |
| a value that could go on | the loop of `parse_expr_here`, and `parse_casts`, in `crates/dz_parse/src/expr.rs` |
| the `<` of a cast | `try_parse_cast_generic_args` in `crates/dz_parse/src/ty.rs` |
| the tests | `no_line_goes_on_a_cast_that_ended_its_own` and the next in `crates/dz_parse/tests/parse.rs`; `tests/fmt/statements.dz` |
