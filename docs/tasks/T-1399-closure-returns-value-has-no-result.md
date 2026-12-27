---
id: T-1399
title: A closure that returns a value and has no result type is told the value is wrong
milestone: M22
status: open
kind: bug
area: checker
filed: 2026-12-27
---

Found by a critical review of the compiler, and still so at r503. `let f = fn() { return xs[0] }` has nothing to take a result type from, so it is `void`, and the error is `DZ0501`, "expected `void`, found `i32`", at `xs[0]`, then another where `f` is handed on. The help should say to write
the type, `fn() -> i32 { … }`, and the second error should not follow from the first.

Beside it: `DZ0907`'s help says "(spec 5.6)", where every other says "(spec §5.6)".
