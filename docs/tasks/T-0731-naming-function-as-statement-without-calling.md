---
id: T-0731
title: Naming a function as a statement, without calling it, passes with no diagnostic
milestone: none
status: open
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

What to decide, and whether it is a language change: a warning (DZ0406's neighbours are
warnings) or an error. A function value has no effect when discarded, so an error is
defensible, but a warning matches how an unused variable is treated. Either way it needs a
new code, a row in `tests/errors/` and the feature matrix, and probably the same for other
expressions with no effect (a bare path to a constant, `a + b` as a statement), which should
be checked while there.

## Where the code is

| What | Where |
|---|---|
| What a statement's discarded value is checked for | `crates/dz_check/src/check.rs`, `check_unused` (about line 5041) |
| Diagnostic codes | `crates/dz_diag/src/codes.rs` |
