---
id: D-0015
title: May `?` wrap a pointer or reference?
status: decided
revised: r179 (D-0138)
---

**Half reversed by D-0138 (r179, 2026-11-30):** `?` may wrap a reference. `(&T)?` is a
reference or nothing, what a safe lookup hands back, and `^T` is C's pointer and no longer
the optional one. Still true: `(^T)?` is not a type, since a pointer already says it may be
absent (§5.6). What follows is the answer from before r179, kept as it was given.

**No.** `?` applies to value types only. `^T` is already the optional pointer; `(&T)?` would need lifetimes to be a library type and buys nothing as a builtin (§5.6)
