---
id: T-0344
title: A fallible method named as a value has a function type that cannot fail
milestone: M19
status: done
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

**The sub-question, answered (2026-12-06, the user's call):** "A function that doesn't fail
should obviously fit a type for one that can, but the opposite doesn't." Not every stored
function need be fallible: a type that may fail is for the places that must take functions
that do, and the others take both.

**Done 2026-12-06 (r213, with T-0431).** A fallible function, method or closure has the type
`fn(…) !-> T`, and a call through it is fallible, held to DZ0510 and handled by `or` (spec
§8.1, §9). One that cannot fail fits such a type where it is named, `= double` or
`apply(double)`: the C output gives it a stand-in, `double__as_fallible`, that returns its
value as a success. A value already of a plain function type does not convert, since a C
function pointer has nothing to wrap it with at run time: that is DZ0501, whose help says to
name the function or make the local `!->`. A fallible function where a plain type is wanted
is DZ0501 too. Inside a fallible function, `return f(x)` through a `!->` value passes the
failure on; the C output assigned the result struct to the value until `return_passed`.

## Where the code is

| Piece | Where |
|---|---|
| A method as a value | `Checker::method_value` in `crates/dz_check/src/check.rs` |
| The function type | `Ty::Fn` in `crates/dz_hir/src/ty.rs` |
| The C wrapper a value calls | the out-form wrapper in `Lower` in `crates/dz_c/src/lower.rs` (`dz_r`) |
| A function named as a value: its type, fallible where wanted | `Checker::value_ret`, called from `path_expr` and `method_value`, `crates/dz_check/src/check.rs` |
| A generic function's arguments read off a `!->` type | `Checker::fn_value_type_args`, `crates/dz_check/src/check.rs` |
| DZ0501's help for a plain value where `!->` is wanted | `Checker::expect`, `crates/dz_check/src/check.rs` |
| The stand-in that makes a plain function fallible | `value_of_type`, `fallible_value` in `crates/dz_c/src/lib.rs`; called for `FnItem` and `MethodItem` values in `crates/dz_c/src/lower.rs` |
| `return f(x)` through a fallible value, in a fallible body | `Lower::return_passed`, from `return_value`, `crates/dz_c/src/lower.rs` |
