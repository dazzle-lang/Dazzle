---
id: T-1444
title: S::make with a parameter of a generic impl is refused in a right body
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

The first check says `DZ0414` of a body that is right, `Kept::first` below, where the second says nothing (T-1441, T-1436):

```dazzle
fn first(self) -> S.Out in self {
    return S::make(&m_all[0])
}
```

`S::make` is of a type parameter that no value of is given, so nothing of it can be freed or kept. The second check was taught that; the first asks for a clause that says too much.

**What to do:** nothing in the first check. It stops deciding after 0.6, and this then goes with T-1374, T-1378, T-1380 and T-1381, which are the same: right code that only the first refuses.

**Done with T-1452**: the check over simple instructions decides, and accepts it. Held by `tests/run/right_references`.

## Where the code is

| What | Where |
|---|---|
| how the second decides it | `crates/dz_flow/src/steps/ties/handed.rs` |
| who asks both | `crates/dz_flow/src/lib.rs`: `decide` |
