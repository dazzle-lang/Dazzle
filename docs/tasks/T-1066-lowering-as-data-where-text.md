---
id: T-1066
title: The lowering as data where it is C text
milestone: none
status: open
kind: feature
area: codegen
---

A stage of [T-0343](T-0343-cranelift-backend-faster-builds-inside-dz.md), whose plan says how the
stages follow each other.

`dz_c`'s tree has C text at its leaves, and the helpers are text from the start (T-0343's plan,
D-0220), so `dz_clif` reads C. Turned into data a kind at a time, the C printed from it unchanged,
which every snapshot and `dz c` over the corpus hold: types as an id into a table rather than a
name; casts, field paths and struct literals as nodes; then the drop glue and the arithmetic
helpers (`num.rs`, `glue.rs`); then statics, tables and `main`. Each kind done is a piece of
`dz_clif`'s `read.rs` gone.
