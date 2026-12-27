---
id: T-1372
title: What an enum's methods are refused with said to write them in its body
milestone: M22
status: done
kind: bug
area: parser
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `impl Ease { … }` was refused with "write its methods in its own body, where a union's and an enum's are", and a method there with some twenty
errors, "expected a name" at each of its tokens.

The grammar (§20) and §7.4 give an enum's body its variants and nothing else, and the parser has always read it so. §7.3 and D-0139 said in passing that an
enum's methods stay in its body. **The message was wrong, and those two lines with it.** That an enum should have methods of its own is a change to the language,
not made here: a trait gives it some.

## Built

- `DZ0321` says what each may have: a union its own body, an enum a trait, a trait its own body.
- A method in an enum's body is one error, `DZ0202`, and the variants after it are read.
- §7.3, D-0139 and `dz explain DZ0321` say the same.

## Where the code is

| What | Where |
|---|---|
| the refusal of the `impl` | `crates/dz_resolve/src/methods.rs` |
| the enum's body | `parse_enum` in `crates/dz_parse/src/item.rs` |
| the tests | `tests/errors/impl_for_a_union_or_an_enum.dz`, `tests/errors/enum_with_methods_in_its_body.dz` |
