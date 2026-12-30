---
id: T-1583
title: A state whose type changed is kept, its fields matched by name
milestone: M13
status: done
kind: feature
area: tooling
filed: 2026-12-30
---

The last part of D-0282. Any change to a type of the state started the program again.

Each build of a program that `dz dev` runs now says how to take each type of its state apart and make one: its fields by name, where each is, what drops it and what makes its default. The runtime puts the old code's
rows beside the new code's, finds what is to be done with nothing touched yet, and then writes the state anew. What is in memory only a container's own code finds is written by that container, `ReshapeItems`. What
cannot be moved is found the same way: a type that changed and is also behind a pointer, an `Rc`, a static or a map's key starts the program again, as before, with the reason.

The state stays at one address, with room to grow, since a C library that runs the program has it (T-1587).

| Where | |
|---|---|
| `crates/dz_c/src/shape.rs` | a row for each type: `hot_shapes` while functions can still be asked for, `hot_shape_rows` as C |
| `crates/dz_c/src/runtime/reshape.c` | `dz_hot_plan` decides, `dz_hot_convert` writes |
| `crates/dz_c/src/runtime/swap.c` | what new code is held to besides (`dz_hot_fits`), and when it goes in |
| `std/core/reshape.dz` | `ReshapeItems` for `List`, `Deque`, `HashMap` and `Box`; the others are made of these |
| `Reshapes` in `crates/dz_check/src/reload.rs`, `instantiate` in `dz_mono/src/lib.rs` | asked for in a `dz dev` build alone |

A function kept as a value that is lent a changed type, a button's `fn(&mut Game)`, has its address written anew too: the new code's function by that name. The old address stays good for code that goes on with old values, a thread's.

Tests: `a_state_whose_types_changed_is_kept_field_by_field` in `crates/dz/tests/dev.rs`, over `tests/dev/kept`.

Left to T-1588, each a program started again today: a static of a changed type; an `Rc` that shares one; a payload's new field in a union, which has no default to say.
