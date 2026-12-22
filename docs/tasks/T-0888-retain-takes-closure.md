---
id: T-0888
title: `retain` takes a closure
milestone: M12
status: open
kind: feature
area: stdlib
---

From the audit of 2026-12-22, [part 8](../audit-2026-12-22.md#part-8), number 5.

**Closures for `retain`.** `List`, `HashMap`, `HashSet` and `SlotMap` take a plain `fn`, so `xs.retain(fn(e) { return e.id != id })` is refused, while `sort_by` takes a closure.
