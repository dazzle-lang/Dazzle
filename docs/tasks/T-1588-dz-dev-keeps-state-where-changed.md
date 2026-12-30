---
id: T-1588
title: dz dev keeps the state where a changed type is shared or a static's
milestone: M13
status: open
kind: feature
area: tooling
filed: 2026-12-30
---

T-1583 keeps the state where one of its types changed, and starts the program again where such a type is anywhere its values cannot be written anew. From the likeliest to the least:

- **a static** of a changed type: it has room for its own size alone, `dz_hot_static`. Its place could be other memory, as each library reaches it through a pointer.
- **a type shared by an `Rc`**: written once, and every `Rc` and `Weak` of it given the new address, so the walk has to find them all before any is written.
- **a field more in a union's variant**, which has no default to say.

What stays: a map's keys, a raw pointer, and what C or C++ holds.

| Where | |
|---|---|
| `dz_hot_stuck` in `crates/dz_c/src/runtime/reshape.c` | each reason to start again |
| `shape_behind` in `crates/dz_c/src/shape.rs` | what is met behind a pointer |
