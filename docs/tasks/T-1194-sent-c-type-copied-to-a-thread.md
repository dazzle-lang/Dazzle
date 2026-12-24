---
id: T-1194
title: A C struct named in `send` is copied to another thread with its pointers
milestone: M22
status: done
kind: bug
area: interop
filed: 2026-12-24
---

Found by the audit of 2026-12-24 (`t4/block_copied`), and critical. A recipe's `send = ["Block"]` made a `Block` held by value
`Send`. It is a C struct, so it is copied, and a copy's pointers are the first one's: a thread given one and the function that
gave it both wrote through the same `data`, and counts were lost, 35,904,192 of 40,000,000 left, with no `unsafe`.

## Where the code is

| What | Where |
|---|---|
| a field that owns one crosses | `crates/dz_check/src/threads.rs`, `field_crosses`, `owns_sent` |
| any other way of holding one | `threads.rs`, `named_crosses`, which asks its fields as of any struct |
| the help that says to own it | `threads.rs`, `own_it_help`, `sent_unowned` |

**Done** (2026-12-24). `send` lets a type cross only in a struct's field that owns one, `own ^mut c::Block`: such a field takes
only what an `owns` function made, so no copy shares its pointer (§6.3). Held any other way, bare, in a tuple, a list, an array,
an optional, a union, or lent to a pass, it crosses as its fields do, so a struct of plain numbers still does. A `Box<Block>`
does not cross: `std` fills it from a value, which may be a copy.

The strict reading is recorded in D-0236 as open to be relaxed.

Tests: `tests/run/foreign_send`; `tests/run/interop.rs`, `a_sent_c_type_held_by_value_stays`.
