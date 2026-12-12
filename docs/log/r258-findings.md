# What the specification's rewrite found

The specification was rewritten to be read on 2026-12-12 (r258), and the tour with it. Running
every sample in both with `dz` found programs the compiler gets wrong, refuses or accepts
against the rules, written down as T-0568 to T-0605 and put first in the 0.5 plan. What was
fixed, newest first.

## `or return` in a function returning an optional returns `none` (T-0568; 2026-12-12)

A bare `return` reached through `or return` in a body whose result is an optional was lowered
to `return;`, with no value: undefined behaviour in safe code, which gcc 14 and clang 19 now
refuse outright (`-Wreturn-mismatch`) and older compilers only warned of. The caller read
whatever the result's memory held: `quarter(3) == none` printed `true` by luck, and `false`
with a `(&str)?` result. `return_value` in `dz_c`'s lowering now returns the optional's
`dz_none__…()` there, written through the out pointer when the result is returned that way, as
§9.5 says. `tests/run/or_return` passes a failure up from a `T?`, a `^T` and a `!->` call into
an `i32?`, a `(&str)?`, an optional large enough to go through a pointer, nothing, and a `!->`
function, once failing and once not.
