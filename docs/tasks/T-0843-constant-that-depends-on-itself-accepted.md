---
id: T-0843
title: A constant that depends on itself is accepted
milestone: M3
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-50](../audit-2026-12-22.md#aud-50): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23 (r341). `crates/dz_check/src/cycles.rs` follows, over each layer's checked bodies, what a
constant and the default of a parameter or a field need: the constants they name, the defaults a call or
a literal in them leaves out. A circle is DZ0929, once, with the way round. What a function's body does
is not followed: that is recursion like any other.

The walker it uses, everything under an expression with each node once, is `dz_hir::walk`, moved there
from `dz_flow/src/storing.rs`, where the one it replaces listed what is inside nested blocks again for
each block around it.

Tests: `tests/errors/value_needs_itself.dz`; `tests/workspace/typed/src/values_in_any_order.dz` holds what
is still allowed.
