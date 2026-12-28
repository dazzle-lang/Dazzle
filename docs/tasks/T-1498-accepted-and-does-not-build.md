---
id: T-1498
title: A type parameter used as a value, and a call after the last `return`, are accepted and do not build
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-28
---

Found on 2026-12-28 by `tools/fuzz_mutate.py`, in five thousand programs of `tests/run` with a word or a line changed:

- `x.cmp(&T)`, `takes(T)`, `let y = T`, `return T`: no error from `dz check`, and `dz build` said that "the C backend does not
  build this yet" (DZ0801), of a program that is wrong. Now `T` is a type parameter, not a value (DZ0503), as a struct's
  name was.
- `return x` and then `take(D{ … })`, a call that gives nothing, as the last line of a function that gives a value: its C
  ended in a `return` with no value, which clang and gcc refuse. What is after a `return` is never reached, and the C
  says so there, as it did after any other last line.

**Done 2026-12-28.**

| What | Where |
|---|---|
| A type parameter as a value | `check_path`, `crates/dz_check/src/check/paths.rs` |
| The end of the C | `Lower::value_into`, `crates/dz_c/src/lower/into.rs` |
| Tests | `tests/errors/type_parameter_as_a_value.dz`, `tests/run/after_a_return` |
