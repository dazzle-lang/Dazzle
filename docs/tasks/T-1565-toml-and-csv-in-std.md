---
id: T-1565
title: TOML and CSV in `std`, with JSON's names
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29, after T-1564, in modules inside `std` as it is, `toml` and `csv` (D-0283): the same `read` and `write`, so one is learnt once. A row of a CSV file is a struct, by the names of its first line.
