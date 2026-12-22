---
id: D-0183
title: A macro's captured expression should be one group
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-06](../audit-2026-12-22.md#lang-06).

With `pattern { ( $a: expr ) }` and `expand { $a * $a }`, `sq!(1 + 2)` is 5, because a capture is emitted "exactly as it was written" (§12.2). `2 * add!(3, 4)` is right, so only captures are affected.

**The audit suggests: emit an `expr` capture as if in brackets**, as Rust does. Nobody wants the other result, and it is silent.
