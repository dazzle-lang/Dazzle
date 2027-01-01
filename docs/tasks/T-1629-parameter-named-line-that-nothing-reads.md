---
id: T-1629
title: A parameter named line that nothing reads is a warning in the C
milestone: none
status: done
kind: bug
area: backend
filed: 2027-01-01
---

CI's `sanitizers` job found it on 2027-01-01, in `tools/fuzz_mutate.py --seed 132 --count 1`: `tests/run/location` with its `println!`
taken out, so that the parameter `line` was read by nothing, and the C had no `DZ_UNUSED` on it. `-Wextra` warns of that, and the C
must compile with no warning (invariant 7).

Whether a parameter is read is asked of the words of the function's printed C. Strings and the names after `.` and `->` were left out of
them, and the `#line` before nearly every statement was not. Directives are now left out whole. `line` is the only name it can have
happened to, as `#line` is the only directive written inside a function. Fifty-seven names were tried, each as a parameter and as a local that
nothing reads, by clang and GCC with `-Werror`: words of the preprocessor, of the C library, and of the C `dz` writes. A local was right before, as
it is judged by what Dazzle reads too.

Tests: `a_directive_names_nothing` (`dz_c/src/moved.rs`) and `tests/run/unread_names`, which fails without the change where `DZ_CFLAGS` has `-Werror`, as
it has in CI.

| What | Where |
|---|---|
| the words of a text | `idents`, `crates/dz_c/src/moved.rs` |
| what is marked unused | `print_marked`, `mark_unused`, `crates/dz_c/src/lower.rs` |
