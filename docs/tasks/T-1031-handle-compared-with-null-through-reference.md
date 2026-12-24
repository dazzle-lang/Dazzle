---
id: T-1031
title: A handle is compared with `null` through a reference
milestone: M12
status: done
kind: feature
area: checker
filed: 2026-12-24
---

D-0181: `children[i] == null` on a `List<Box<Node>>`, and through any other reference to a handle.

## Where the code is

| What | Where |
|---|---|
| `h == null`, on a handle or a reference to one | `crates/dz_check/src/check/operators.rs`, `handle_is_null` |

**Done** (2026-12-24). The handle is asked before the two sides are compared by type, which is where a
reference was refused; `null == h` too. A `^Box<Node>` is still a pointer, whose own address is
compared.

Tests: `tests/run/handle_null_through_reference` on tcc, clang, gcc and cl, `null_through_references`
in `tests/workspace/typed/`, `orders_a_handle_with_null` in `typeerrors/`.
