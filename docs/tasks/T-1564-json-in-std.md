---
id: T-1564
title: JSON in `std`: read into a struct, written from one, and a value of any shape
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-29
---

Agreed 2026-12-29, first of the `std` plan after T-1563. In a module inside `std`, `json` (D-0283): `json::read<Config>(text)` gives the struct, or an error that says where in the text; `json::write(&config)` writes one; a `json::Value` holds what is not known in advance.

`tests/run/reflect` writes structs as JSON through the type table (§13), and `tests/bench_programs/json` reads and writes it: start from them. The names it takes, how a field is renamed (its tag, as there) and what a missing or unknown field does are
the owner's to see before it is built.
