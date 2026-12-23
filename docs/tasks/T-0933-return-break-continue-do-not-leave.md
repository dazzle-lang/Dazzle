---
id: T-0933
title: `return`, `break` and `continue` do not leave a `defer`
milestone: M12
status: done
kind: bug
area: checker
filed: 2026-12-23
---

`fn f() -> i32 { defer { return 5 }  return 1 }` returned 5, and a `break` in a `defer` ended a loop
from code that ran because the loop was being left. The rule is D-0184's.

## Done (2026-12-23)

r356. A `return`, a bare `or return`, and a `break` or `continue` of a loop around the `defer` are
`DZ0931` (§10.5). The checker's `deferred` is now the number of loops open where the innermost
`defer` began, so a jump to one of those is known to leave it (`leaves_defer`,
`crates/dz_check/src/check/stmts.rs`); a closure's body starts without it. A refused `return` is
checked no further, so there is one error for it.

Tests: `tests/errors/defer_leaves.dz`, `tests/run/defer_runs_to_its_end`, and three rows of the
feature matrix.
