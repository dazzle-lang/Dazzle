---
id: T-0731
title: Naming a function as a statement, without calling it, passes with no diagnostic
milestone: none
status: done
kind: bug
area: checker
---

Found 2026-12-16 in a user's program, `testdz/test_cs`, while finding why its model drew
white. The program had this line at the top of `main`, left from looking for a way to load
a shader:

```dz
rl::gl_load_shader_program
```

It names a function and does not call it. `dz check` and `dz build` say nothing: no error,
no warning, and the program runs as if the line were not there. A user who meant to call it
and forgot the parentheses, or who typed it to see what it was, is never told. Any statement
whose value is a function, and that has no effect of its own, is certainly a mistake.

`check_unused` (below) is what looks at a statement's discarded value, and it knows two
kinds: a fallible call not consumed (an error, spec §9.7) and a discarded `T?` (a warning).
Every other type falls through `_ => {}`, a function value among them.

**Decided 2026-12-16 (the user): an error.** A statement that does nothing is always a
mistake, and a fallible call left unconsumed is an error already (§9.7). It covers every
statement whose expression has no effect, not only a function named: `a + b`, a bare path
to a constant, a field read, a comparison. Calls, assignments, `or` clauses, blocks, `if`,
`switch` and macro invocations have effects or are checked on their own, and stay as they
are.

That makes it a language change: a §21 row and a spec rule (§10, beside the expression
statement), a new code in `dz_diag`'s checker range, a `tests/errors/` program per kind of
expression, the feature matrix's row, and `dz explain` text. The help names what was
probably meant: for a function, its call with `()`. Before landing, build every example and
`std` with it: one that relies on a statement with no effect is a finding, not a case to
exempt.

## Done (2026-12-16, r295)

`DZ0926`, spec §10.8 (§10.1 is `if`; the rule is a section of its own). `has_no_effect`
decides it from the syntax: literals, names, field reads, indexing, operators, casts,
references, ranges, literals and closures with no call in them do nothing; `move` (it drops)
and a read through a raw pointer (a device's register) are left alone. It runs first in
`check_unused`, so a discarded `T?` that does nothing gets this error and not the warning.

Building `std` with it found no statement that did nothing, but two leaks of
`stmt_position`, which made `std` refuse itself 40 times: an `unsafe` block judged its
value unwanted when no type was (`let p = unsafe { q as ^u8 }`), and the flag reached into
a `return`'s operands (`return unsafe { n[0] } == 0`). Both fixed; both gave a wrong
"unused `T?`" warning before. The second also hid a bug: an `if` in a call's arguments,
`println!("{}", if c { 1 } else { "x" })`, had its arms never compared and checked clean;
it is `DZ0501` now, except where the `if`'s condition was refused already (`max!(hp,
"seven")`, `tests/errors/one_mistake_one_error.dz`), so one mistake stays one error.

## Where the code is

| What | Where |
|---|---|
| What a statement's discarded value is checked for | `crates/dz_check/src/check.rs`, `check_unused` |
| What does nothing | `crates/dz_check/src/check.rs`, `has_no_effect` (beside `fallible_result`) |
| The statement flag, cleared below a statement's own expression | `check.rs`, `fn expr`; read by `value_wanted` and `or` |
| The code and its explanation | `crates/dz_diag/src/codes.rs` (`STATEMENT_HAS_NO_EFFECT`), `crates/dz_diag/explain/check.md` |
| Tests | `tests/errors/statement_*.dz`, the feature matrix's three rows, `typeerrors` (`errors.dz`) and `typed` (`effects.dz`) |
