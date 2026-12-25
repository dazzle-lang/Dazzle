---
id: T-1233
title: What a program's own `Index` hands back outlives the list it is in
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** Found while testing the fix of MO-09, a `Box` in a list. With `impl Index<usize> for Rows` whose result is `in self.items@items`,
`let a = &r[0][0]`, `r.items.clear()` and `a` was accepted, and read freed memory.

- `xs[i]` was spelt as `xs[i]` whatever `xs` is, so a view of what the element owns was in `r[0]@items`, and no kill of `r.items` reached it.
- `r[0]` and `r[2]` were taken as apart, as a `List`'s are, though `index` is any function: `&items[i % 2]`.

**Done** (2026-12-25, D-0272): the element's place is spelt so, and two known indices are apart, only for `std`'s own containers. What a
program's own `Index` hands back is where its signature puts it, `r.items[*]`.

Tests: `tests/errors/own_index_ends.dz`, five programs that read freed memory.

## Where the code is

| What | Where |
|---|---|
| where `xs[i]` is | `crates/dz_flow/src/ties/body/calls.rs`, `call_inner`, after `invoke` |
| when two indices are apart | `crates/dz_flow/src/ties/body/elements.rs`, `index_key` |
