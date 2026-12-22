---
id: T-0895
title: `return v.clone()` leaks where the caller skips the result's drop
milestone: M22
status: open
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

## Where the code is

- `crates/dz_flow/src/placement.rs`, `copied_by_value` and `fate_as`
- `crates/dz_flow/src/release.rs`, `Whole::value`
- `crates/dz_flow/src/ties/body.rs`, `ExprKind::Return`
