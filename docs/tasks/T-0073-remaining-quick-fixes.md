---
id: T-0073
title: The remaining quick fixes
milestone: M9
status: done
kind: feature
area: editor
---

**Quick fixes** — the mechanism and the first two (fill a `switch`'s missing arms,
implement a missing trait method) are **done**; see `docs/log/m9.md`. The rest are the ones the compiler already works the answer out for, and
each is now a few lines at the diagnostic's own site — attach a `Fix`, and it appears in
the editor: insert `move()` where a value was implicitly copied, add the missing
`override`, add `: Base(…)` to a constructor that needs one, add a missing `impl Drop`.

**Done 2026-11-28.** What is left of the list, now that `move()` is gone (r135) and a copy
is written `.clone()`:

- `: Base()` written after a constructor's `)` where the base has a constructor that
  takes nothing it cannot default (`DZ0543`, certain; `after_params`). With arguments to
  choose, the help says it and no fix is offered.
- `override` before a method that redeclares a base's `virtual` one, or in place of its
  `virtual` (`DZ0542`), and an `override` of nothing dropped (`DZ0544`): suggestions, since
  each changes which method a `&Base` calls and a rename may be what was meant
  (`dispatch_keyword_edit`).
- `&` before a `for`, `if let` or `case` binding that would copy what is not plain data
  (`DZ0403`, a suggestion; `suggest_reference`).

All in `crates/dz_check/src/check.rs`; tests in `crates/dz/tests/fix.rs`. A missing
`impl Drop` (`DZ0412`) has no fix: its body would have to free what the `own` field holds,
which the compiler cannot write.
