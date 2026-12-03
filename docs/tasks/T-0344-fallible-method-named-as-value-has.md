---
id: T-0344
title: A fallible method named as a value has a function type that cannot fail
milestone: M19
status: open
kind: feature
area: checker
---

A method that can fail, named as a value (`let f = Wide::half`, `half` being `!-> i64`),
gets a function type that cannot: a call through it is not fallible, so `f(8) or 0` is
DZ0525 ("`or` needs something that can fail"), and nothing makes its error reachable. Writing
the type, `let f: fn(r: i64) !-> i64 = Wide::half`, is accepted and changes nothing. Found
2026-12-02, adding the out-form wrapper's case to `tests/run/method_values` (T-0341).

`Ty::Fn` has no fallibility, and the spec defines no fallible function type (§8.1 names a
method as a value; §9 is errors). So this needs the user's call before code:

1. **A fallible function type**, `fn(…) !-> T`, which a fallible function or method has as a
   value, and whose call is fallible: a `Ty::Fn` field, the parser's function type, and each
   backend's call through a value (the C output's wrapper already returns the result struct,
   `lower.rs`'s out-form wrapper).
2. **Refuse it**: naming a fallible function or method as a value is an error of its own, and
   so is the `!->` in a function type, until (1) is wanted.

Either way the accepted-and-ignored `!->` annotation goes.

**Decided (2026-12-02, the user's call): (1), fallible function types.** A fallible function
or method named as a value has the type `fn(…) !-> T`, and a call through it is fallible,
as a direct call is. It is a language change, so it takes a §21 row and the spec's
function type (§8.1, §9). One sub-question to put to the user before code: whether a function
that cannot fail converts to a fallible function type (the obvious reading is no, the types
being distinct, as every other function type is).

## Where the code is

| Piece | Where |
|---|---|
| A method as a value | `Checker::method_value` in `crates/dz_check/src/check.rs` |
| The function type | `Ty::Fn` in `crates/dz_hir/src/ty.rs` |
| The C wrapper a value calls | the out-form wrapper in `Lower` in `crates/dz_c/src/lower.rs` (`dz_r`) |
