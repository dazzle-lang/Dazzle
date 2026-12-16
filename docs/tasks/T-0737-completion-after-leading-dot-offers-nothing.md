---
id: T-0737
title: Completion after a leading dot offers nothing: draw_color(.WH) should list the variants, constants and literal of the type wanted
milestone: M9
status: done
kind: bug
area: lsp
---

**Reported by the user, 2026-12-16**, writing a game on the raylib binding: typing
`rl::draw_color(.WH` offers no completion at all, where `.WHITE` (`Color::WHITE`) is what
is wanted. Since r291 (D-0175) a leading `.` is a value of the type wanted: `.Variant` of an
enum or union, `.MAROON` a constant of a struct, `.{ … }` a literal of it. The editor knows
none of it, so the shorthand made for raylib's colours is the one place nothing is offered.

**Why nothing comes.** `ide::completion` treats every `.` as member access: it asks
`Query::receiver` for the type of what is before the dot, and then `members_by_name` for
the name before it. Before a leading dot there is no receiver (`(`, `,`, `=`, `return`,
`:` of a field), so both find nothing and the list is empty.

**What it should offer**, for the type wanted at that position (a `T?` wanted offers `T`'s,
as the checker does):

- an enum's or a union's variants (`.Idle`, `.Hit{ … }`);
- a struct's constants and statics of its own type (`.WHITE`, `.MAROON`), what `dot_const`
  accepts;
- for a `#[flags]` enum, its variants inside `.{ … }` too.

Each with the type's doc and the value's detail, as a path completion shows them.

**Where the type wanted comes from.** The checker records it already where the name is
partly typed: `ExprKind::DotInfer` is made with the wanted type (`check.rs`, the
`DotInfer` arm, about line 6391) even when the name is unknown, so the HIR expression at the
dot has it. With nothing typed after the dot, the parser's node may not carry it; then the
call's parameter at the cursor (what signature help already finds) or the `let`'s written
type gives it. Done when a test in `crates/dz_lsp` completes `.` and `.WH` in a call's
argument, a typed `let`, an assignment, a `return` and a struct literal's field, for an enum,
a union and a struct with constants, and the bare `.` after an expression (`a.`) still
offers members.

## Done (2026-12-16)

- **The type.** The checker typed a partly written `.WH` as the type wanted already. A bare
  `.` was the parser's "expected an expression" and an `Error` node with no type. The parser
  now reads a `.` with no name after it as a `.Variant` whose name is missing, reported once
  ("expected a name"), and the checker types it as what is wanted, saying nothing more. A
  `T?` wanted is `T`.
- **The completion.** After a `.` with no receiver, `Query::wanted_at_dot` takes the type of
  the expression that starts at the dot, and `dot_values` offers an enum's or a union's
  variants, or a struct's public constants of its own type, each with `Type::NAME` as its
  detail. Where a receiver ends at the dot, members come first, as before.

`crates/dz_lsp/tests/ide.rs`, `completion_after_a_leading_dot_offers_what_the_type_wanted_names`:
`.` and `.WH` in a call's argument, `.` and `.W` in a typed `let`, an assignment, a struct
literal's field and an optional one, a `return` of a union, and `w.` still offering members.
`cargo test -p dz_parse -p dz_check -p dz_lsp` passes.

## Where the code is

| What | Where |
|---|---|
| Completion, the `.` branch | `crates/dz_lsp/src/ide.rs`, `completion` (`lead.strip_suffix('.')`) |
| The type wanted at a leading `.`, and what it offers | `crates/dz_lsp/src/ide.rs`, `Query::wanted_at_dot`, `Query::dot_values` |
| A `.` with no name, parsed | `crates/dz_parse/src/expr.rs`, the primary arms for `TokenKind::Dot`; checked in `check.rs`'s `DotInfer` arm for a `<error>` name |
| A receiver's members | `crates/dz_lsp/src/ide.rs`, `Query::receiver`, `members_of`, `members_by_name` |
| A path's completion (`Color::`), whose items to reuse | `crates/dz_lsp/src/ide.rs`, `complete_path` |
| The checker's `.Name` | `crates/dz_check/src/check.rs`, `ExprKind::DotInfer`, `dot_const`, `dot_infer` |
| Whether completion needs a fresh analysis | `crates/dz_lsp/src/ide.rs`, `completion_needs_current` |
