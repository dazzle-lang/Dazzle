---
id: T-0895
title: `return v.clone()` leaks where the caller skips the result's drop
milestone: M22
status: done
kind: bug
area: ownership
---

Seen (2026-12-22) by `tools/fuzz_place.py --seed=22 --cases=12`, in 0.4 and since:

```dz
fn copied(i: i32) -> String {
    let v = text(i)
    return v.clone()
}
```

The copy is on the heap, and a caller that keeps `copied`'s result in a region skips its drop, so
the copy leaks. `v.clone()` is a read of `v` marked as copied (`Body::is_clone`, D-0106), and three
places that take `return v` for a move did not ask for the mark: the proposer
(`copied_by_value`, `fate_as`), the region check and the homes (`ties/body.rs`, `Return`), and
`release.rs`, which then called the result built whole in the caller's placement.

**Done** (2026-12-22): each asks. The copy is now a site of its own, built where the caller keeps
the result, and `v` is in the body's region where it was in the caller's. The same mistake refused
valid code, `DZ0421` on `return given.clone()` of a by-value parameter: a copy owns what it holds, so
nothing of the parameter's is returned.

Tests: `tests/run/region_skipped_drops`, and `a_returned_clone_is_built_where_the_caller_keeps_it`.

**Measured** with `bench_ab`: the generated C of all 16 programs is the same, so none was timed.

## Where the code is

- `crates/dz_flow/src/placement.rs`, `copied_by_value` and `fate_as`
- `crates/dz_flow/src/release.rs`, `Whole::value`
- `crates/dz_flow/src/ties/body.rs`, `ExprKind::Return`
