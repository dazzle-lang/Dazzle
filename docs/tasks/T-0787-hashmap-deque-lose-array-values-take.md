---
id: T-0787
title: `HashMap` and `Deque` lose array values, and `take` on an array does not build
milestone: M6
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-04](../audit-2026-12-22.md#aud-04): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0874 (TEST-03).

**What was done (2026-12-22).** The checker had it right: `p[i]` on a `^mut T` is a `T`, and that is
the type its node keeps when `T` is an array. The C backend looked at the pointer alone, which in
that instance reads as a pointer to an array, and indexed the array. `Body::steps_by_pointee`
in `dz_hir` asks the node's type, so a generic body steps by whole arrays and a pointer written
`^[N]T` is still indexed as its array, an owned one (`own ^mut [N]T`) too.

Test: `tests/run/generic_arrays`: a map and a deque of arrays, of `[2]String` as well, `take` and
`replace` of an array, and both meanings of `p[i]` side by side. `tools/matrix.py`'s array types
pass.

## Where the code is

As of `7667dfba`:

- `hash_map.dz`, about line 431
- `deque.dz`, about line 219
- `replace.dz`, about line 11
- `crates/dz_c/src/lower.rs`, about line 5727
- `crates/dz_check/src/check/exprs.rs`
