---
id: T-1266
title: An argument with a mistake in it is also told that more than one overload takes it
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-25
---

`v * missing`, on a `Vec3`, said that no value is called `missing` and that `more than one `mul` accepts `{unknown}``. `Mat4{} * missing`
given to a `Vec4` said a third thing, that a `Mat4` came back. One mistake makes one error (invariant 6).

Nor is a vector on the right of a mistake, `missing + v`, told that it is no number.

**Done** (2026-12-25). An argument whose type is the error type picks no overload and reports nothing: its mistake is said where it is. What
an operator with several right sides gives for one is not known either, so nothing is said of that.

Test: `tests/errors/overload_of_an_argument_with_a_mistake`.

## Where the code is

| What | Where |
|---|---|
| a method, an operator | `pick_overload` in `crates/dz_check/src/check/overloads.rs` |
| a constructor, an imported function | `pick_by_args` there |
| the type an operator gives | `select_operator_impl` in `crates/dz_check/src/check/operator_traits.rs` |
