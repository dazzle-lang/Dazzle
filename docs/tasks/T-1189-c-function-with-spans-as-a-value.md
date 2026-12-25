---
id: T-1189
title: A C function whose call Dazzle changes was wrong as a function value
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

The audit of 2026-12-24 (CT-14). A function the recipe's `spans` gives a slice, named as a value, `let f = c::sum`, was C's own
address: a call of it passed a slice where C wants a pointer and a length. clang and gcc refused the C, and tcc ran it and gave a
wrong answer. The class is every function whose call is not C's own: one of a C++ header, called through a wrapper (its name was
not declared in the C at all), one with a cast parameter or result, one `static_text` names, `printf`'s kind, and one whose C type
only looks the same, with a `long`, a `long long` or a `char`.

## Where the code is

| What | Where |
|---|---|
| which C functions are another type to C | `crates/dz_c/src/lib.rs`, `c_differs` |
| the function that stands in | `crates/dz_c/src/lower/coerce.rs`, `c_value`: a body of one call, lowered as any body is |
| a function named as a value | `crates/dz_c/src/lower/exprs.rs`, `FnItem` and `MethodItem` |

**Done** (2026-12-25). Such a value is a function of Dazzle's that makes the call, so everything a call does it does too, the check
of a slice's length among them. A function whose type is C's own exactly is still its address, so one given back to C as a
callback costs nothing. Two values of one function are equal only where they come from one place, as for closures.

Tests: `tests/run/c_members`, `c_fn_values`; `tests/run/c_members.rs`, `a_cpp_function_is_a_value`.
