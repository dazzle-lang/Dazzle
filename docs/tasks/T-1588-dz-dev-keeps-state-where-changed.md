---
id: T-1588
title: dz dev keeps the state where a changed type is shared or a static's
milestone: M13
status: done
kind: feature
area: tooling
filed: 2026-12-30
---

T-1583 kept the state where one of its types changed, and started the program again where such a type was held by a static or shared by an `Rc`. **Done** (2026-12-30, r545):

- **a type shared by an `Rc`**: written once, and every `Rc` and `Weak` of it given the new address. All of them are counted first, against the counts the block has: where they differ, something else shares it, and the program starts again.
- **a static**: moved to the room the new code has for its own. Code from before would go on with the old one, so where any may still run and use it, the program starts again.
- **a field more in a union's variant** has no default to say, as a variant's fields take none. It starts the program again only where a value is of that variant, and so do a struct's field with no default and a variant that is gone: the values there are say it, not the types.

What is gone is dropped first, everywhere, while all the state is still as the code that made it knows it. A drop may lead through an `Rc` to anything.

Found on the way: a static taken out, put back a version later, while the state had its type changed in between, was written in the room it had had, of its old size. It now starts the program again.

What stays: a map's keys, a raw pointer, and what C or C++ holds. A static used only inside `unsafe` by code from before on another thread is not known of.

| Where | |
|---|---|
| `dz_hot_look`, `dz_hot_looks_good`, `dz_hot_static_stays` in `crates/dz_c/src/runtime/reshape.c` | what is found before anything is moved |
| `dz_hot_join` in `crates/dz_c/src/runtime/swap.c` | which room a static has, and the byte that says it is built |
| `look_items` and `reshape_items` for `Rc` and `Weak` in `std/core/reshape.dz` | the block, counted and moved |
| `StaticHeld` in `crates/dz_c/src/shape.rs` | which statics may be moved |

Tests: `what_is_shared_or_a_static_s_is_kept_where_its_type_changed` and `what_cannot_be_moved_starts_the_program_again` in `crates/dz/tests/dev.rs`.
