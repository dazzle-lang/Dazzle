---
id: D-0183
title: A macro's captured expression should be one group
status: decided
---

**Decided by the user, 2026-12-23: spec §12.3.** Raised by the audit of 2026-12-22, [LANG-06](../audit-2026-12-22.md#lang-06). Built by T-0932.

**An `expr` capture is emitted as one value, as if in brackets**, each element of a repeated one
included. Any other kind is emitted as it was written, and an `expr` is still evaluated once for
each time it is written.

**What it changes.** Only an expansion that took a capture apart: `$a * $a` of `1 + 2` was 5 and is
9. A macro whose author wrote the brackets, `!($cond)`, means what it did.

**The question.**

With `pattern { ( $a: expr ) }` and `expand { $a * $a }`, `sq!(1 + 2)` is 5, because a capture is emitted "exactly as it was written" (§12.2). `2 * add!(3, 4)` is right, so only captures are affected.

The audit suggested this, as Rust does it: nobody wants the other result, and it was silent.
