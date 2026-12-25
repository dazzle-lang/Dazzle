---
id: D-0251
title: The type wanted of an `if` or `switch` reaches its arms
status: decided
---

**The owner decided it, 2026-12-24**, on the audit of valid programs (VS-10).

**The type wanted of an `if` or a `switch` that gives a value is wanted of each arm**, which converts to it as a `let` would:
`let c: &Shape = if k { &square } else { &circle }`. So it is in a `return`, an argument, a field, an assignment and nested
ones. With no type wanted the arms must agree, as before.

**As built** (T-1213, spec §10.1). Every conversion a `let` makes. An argument's own, `ImplicitAs` (§7.2), is not one of
them, so an arm that needs it writes `as`.
