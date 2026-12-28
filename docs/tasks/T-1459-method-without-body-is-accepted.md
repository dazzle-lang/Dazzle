---
id: T-1459
title: A struct's method with no body is accepted, and stops the program when called
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found on 2026-12-28 by the test that damages programs, once it damaged each at other words. `pub fn f(&self) -> i32`
with nothing after it, in a struct, a union or an `impl`, and a constructor or an `override` so, had no error; the call
stopped the program with "reached code marked unreachable". Only a free function was held to the rule (`DZ0556`,
spec §7.2).

**Done 2026-12-28.** With it, a function with no body whose result is a view was told of its missing `in` as well,
with a help for trait methods; and `name!` with no group in an expression was told of twice, by the parser and by
the macro's pattern.

| What | Where |
|---|---|
| The rule | `refuse_no_body`, `crates/dz_check/src/check/decls.rs` |
| The `in` it is not asked for | `must_have_body`, `crates/dz_check/src/ties.rs` |
| Tests | `tests/errors/fn_without_a_body.dz`, `method_without_a_body.dz`, `macro_without_a_group.dz` |
