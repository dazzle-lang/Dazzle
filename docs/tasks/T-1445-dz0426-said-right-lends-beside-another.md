---
id: T-1445
title: DZ0426 is said of a right lends beside another mistake
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

The first check does not see what a closure writes through a `&mut` that it captured, so it says `DZ0426`, more than the body lends, of a `lends n` that is right. `decide` drops that where the second check does not say it
too, but it leaves before asking the second when the first has found another mistake. A right `lends` is then refused beside that mistake, and is no longer when the mistake is fixed.

**What to do:** drop `DZ0426` before leaving too: it is said again, by the second, once the other mistake is gone. Some of `tests/errors` may expect both at once.

**Done with T-1452**: `DZ0426` is the second check's alone, whatever else the first says.

## Where the code is

| What | Where |
|---|---|
| the early return | `crates/dz_flow/src/lib.rs`: `decide`, `is_overstated` |
