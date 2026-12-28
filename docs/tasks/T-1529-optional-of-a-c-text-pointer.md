---
id: T-1529
title: An optional of C's own text shares its C type with another
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

**What was wrong.** `(^cstr)?` was accepted, though a pointer has `null` and so no optional (`DZ0907`, §5.6), as `(^i32)?` is refused.
Its C type had the name of `(&cstr)?`'s, which is another type: a program with a `List<^cstr>` and a `List<&cstr>` that calls `pop` on
both, which makes the two optionals without writing either, did not build.

**What was done.** `(^cstr)?` written is `DZ0907`. A generic's own is `opt_rcstr` in C.

Found by `tools/fuzz_convert.py` (T-1531).

## Where the code is

| What | Where |
|---|---|
| Which written optionals are refused | `refuse_optional_nullables`, `crates/dz_check/src/lib.rs`; recorded in `lower_type.rs` |
| The names of C's types | `mangled`, `crates/dz_c/src/types.rs` |
| Tests | `tests/errors/optional_c_text.dz`; the end of `tests/run/casts_through_references` |
