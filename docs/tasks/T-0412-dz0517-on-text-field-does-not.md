---
id: T-0412
title: DZ0517 on a text field does not offer const &str
milestone: M20
status: done
kind: feature
area: llm-tooling
---

**Needs no input.** Found 2026-12-06 triaging the report of an agent that built an SDL2 + OpenGL 3.3 game with `dz` on Windows (clang 21 at `C:/LLVM`, MSYS gcc also on the path), item 3 of its report.

**What it is.** A struct field holding text a literal gives was written `pub name: &str =
""`, which is DZ0517: "a struct field cannot hold `&str`, which is a view". The help offers a
`view struct` or a local. The type that was wanted exists, `const &str` (§5.3: text that
never dies, which a field may hold), and the help never names it. DZ0571 already offers it
for a result. The agent gave up and kept the names in a separate `const` array.

**What it would take.** Compiler work only. In `check_view_storage`, when the type is `&str`
or `&cstr`, the help leads with "text that never dies, a literal's, is `const &str`
(`const &cstr`), which a field may hold". A machine-applicable fix (`dz fix`) too, perhaps,
when every value the field is given is a literal. A `tests/errors` case pins the code.

## Where the code is

| What | Where |
|---|---|
| DZ0517 for a struct field | "a struct field cannot hold", where a struct's members' signatures are collected, `crates/dz_check/src/lib.rs` (`check_view_storage` is a static's and a union payload's) |
| Tests | `tests/errors/text_view_in_a_field.dz`; `a_text_field_is_offered_const_str`, `crates/dz/tests/fix.rs` |

**Done 2026-12-06.** For `&str` only: there is no `const &cstr` (`const` before a type is
`const &str` alone, DZ0569). The edit is offered, not certain, so `dz fix` leaves it: a
field given text that is not static would then be refused at that value, and whether every
value is a literal is not known where the field's type is checked.
