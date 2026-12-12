---
id: T-0590
title: One mistake gives several errors in four places
milestone: none
status: open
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

| Where | |
|---|---|
| `crates/dz_check/` | a binding or expression whose type is already an error should not be checked again |
| `crates/dz_parse/src/item.rs` | the member loop's `TokenKind::Own => MemberKind::Field(self.parse_field())`, and `parse_fn`'s name, read by `parse_ident_or_error` |

Found on 2026-12-12, while the website's tour was rewritten and the specification revised (r258), by running the spec's and the tour's samples with `dz`. Not fixed then: the user asked for it to be written down and looked at later.
