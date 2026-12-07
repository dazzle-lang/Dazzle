---
id: T-0380
title: Reading a C union member with invalid bit patterns is safe
milestone: M7b
status: done
kind: bug
area: interop
---

**Done 2026-12-07** (r222). Reading a member of an imported C union whose type has bit patterns that are no value is `unsafe` (`DZ0528`): the field arm in `check.rs` asks `TypeTable::has_invalid_values` of the member's type and `in_c_union` of its base. What is read is checked, not what is reached into: `ev.key.key`, a number inside a struct member, is safe, while `ev.key.down` and `ev.key` whole are not; an assignment's target is written, not read, so `u.b = true` stays safe. Both probes are refused, `u.n` is accepted, in `c_interop_hazards_are_refused` (`crates/dz/tests/run.rs`, since a `tests/errors` file cannot import a header). No example needed a change.

**Decided (the user, 2026-12-05):** yes. Reading a member of an imported C union whose type has invalid bit patterns (`bool`, an enum, any pointer, `^cstr`, `fn`, or a struct holding one) needs `unsafe`; a number member stays safe. D-0041 is revised to say so, with a §21 row. **Needs no more input.** Found 2026-12-05 by the undefined-behaviour probes (T-0369 for interop, and the language probe beside it), run under ASan and UBSan with the checking build (T-0370).

**What is wrong.** D-0041 lets safe code read any member of an imported C union, "C's own
bargain". For a member with invalid values that is undefined behaviour:

```c
typedef union Overlap { uint32_t n; bool b; Mode mode; const char* text; uintptr_t addr; } Overlap;
```

```dz
let u = c::Overlap{ n: 2 }
println!("{}", u.b)                          // UBSan: load of value 2, not valid for bool
c::name_len(c::Overlap{ addr: 16 }.text)     // SEGV in strlen
```

**The fix.** Reading a member whose type has invalid values (`bool`, an enum, any pointer,
`^cstr`, `fn`, or a struct holding one) needs `unsafe`; a number member stays safe, since
every bit pattern is a number. It revises D-0041, so the user's yes.

## Where the code is

| What | Where |
|---|---|
| A union member read | `crates/dz_check/src/check.rs`, the `ExprKind::Field` arm of `expr_inner` (`writing_member`, `member_base`), and `in_c_union` |
| Which types have invalid bit patterns | `crates/dz_check/src/lib.rs`, `TypeTable::has_invalid_values` |
| The tests | `crates/dz/tests/run.rs`, `c_interop_hazards_are_refused` |
| D-0041 | `docs/decisions/D-0041-what-c-union-becomes.md` |

**Done when** the user has agreed, the two probes are refused outside `unsafe`, and reading `u.n` stays safe.
