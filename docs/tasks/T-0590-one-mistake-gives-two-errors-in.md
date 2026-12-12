---
id: T-0590
title: One mistake gives several errors in four places
milestone: none
status: done
kind: bug
area: tooling
---

Invariant 6: one diagnostic per mistake. Each of these gives more errors that follow from
the first:

- `let h = half(7)`, where `half` is `!-> i32`, then `println!("{}", h)`: `DZ0510`, then
  `DZ0527` "`!-> i32` does not implement `Format`".
- `println!("{}", max!(hp, "seven"))`: `DZ0514`, then "`void` does not implement `Format`".
- `xs.get(0) == null`: `DZ0501` and `DZ0514` on the same token.
- `pub fn own(&self) -> i32 { ... }` inside a struct, an `impl` or a trait, where `own` is
  a keyword: `DZ0201` "expected a name, found keyword `own`", then `DZ0201` at `(`, `DZ0204`
  at `self`, and `DZ0202` at the body's closing `}`, which no longer closes what it should;
  in a trait the next method's errors follow and the file ends unclosed. Four errors or more
  for one, met while fixing T-0570 (2026-12-12). `fn own(x: i32)` at the top level, and
  `pub fn struct(&self)` in an `impl`, give the one error. So it is the parser, and `own`
  in particular: `parse_ident_or_error` reports the keyword without consuming it, and the
  member loop, back at `own`, takes it for the start of an `own` field (`own m_data: ^T`,
  `TokenKind::Own => MemberKind::Field`), which wants a name and a type. Consuming the
  keyword as the name it was meant to be would leave one error.

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.

## What was done (2026-12-12)

Each is one error now:

- A fallible call bound with no `or` is `DZ0510`, and the binding holds what the call gives
  when it succeeds, `i32`, as the `or` the help offers would leave it; a `void` one holds
  nothing that can be wrong. Every use was a second error.
- The `null` literal, checked against the optional on the comparison's other side, already
  says `DZ0501` with its fix; the comparison says `DZ0514` only when the literal did not, as
  with `null` on the left.
- A formatting argument with an error already inside it is not refused again for its type:
  `max!(hp, "seven")` expands to an `if` whose arms disagree, whose `void` the formatting
  refused after the comparison.
- A keyword before a function's parameters or type parameters, `fn own(&self)`, was meant as
  its name: `parse_fn_name` says so once and takes it, where `own` was read again as the start
  of an `own` field.

`tests/errors/one_mistake_one_error.dz` and `keyword_as_function_name.dz` hold them.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs`, the `let` with an initialiser | the binding's type after `DZ0510` |
| `crates/dz_check/src/check.rs`, the comparison of an optional with `null` | said once |
| `crates/dz_check/src/check.rs`, `not_formattable` | quiet over an argument already wrong |
| `crates/dz_parse/src/item.rs`, `parse_fn_name` | a keyword as a function's name |
