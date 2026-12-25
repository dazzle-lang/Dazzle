---
id: T-1208
title: `&Derived` is refused where a `(&Base)?` is wanted
milestone: M12
status: done
kind: bug
area: check
filed: 2026-12-24
---

Found by the audit of valid programs, 2026-12-24 (VS-14). `f(&b)` converts for a `&Base` parameter, and a `&Base`
for a `(&Base)?` one, but not both at once.

**Done** (2026-12-24). A reference converts and is then there: to a base, and to a trait's object, wherever a `(&Base)?` is
wanted. The C already converted what is inside an optional it makes.

**Still refused**, and reported rather than decided: a `(&Derived)?` where a `(&Base)?` is wanted, and a `String` argument
where a `(&str)?` is, which would be two conversions (§7.2).

## Where the code is

| What | Where |
|---|---|
| what converts | `crates/dz_check/src/check/coerce.rs`, `base_convertible` |
| the C | `crates/dz_c/src/lower/coerce.rs` |

Tests: `tests/run/derived_where_a_base_may_be`; `tests/errors/derived_where_a_base_may_be_refused`.
