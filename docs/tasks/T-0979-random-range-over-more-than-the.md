---
id: T-0979
title: `Random::range` over more than the largest `f64` always returns the low end
milestone: M22
status: done
kind: bug
area: stdlib
filed: 2026-12-23
---

From the audit of 2026-12-23, B23: **low**. The programs that show it and the cause, where it was found, are in [the audit](../audit-2026-12-23.md).

**Done** (2026-12-23). Where `hi - lo` is past the largest `f64`, each end is scaled apart. The span was
infinite, so every draw was past `hi` and handed back as `lo`.

## Where the code is

| What | Where |
|---|---|
| a float drawn from a range | `crates/dz_c/src/num.rs`, `uniform` |
| tests | `tests/run/random`, `ranges` |
