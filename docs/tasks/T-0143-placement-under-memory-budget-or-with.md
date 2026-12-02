---
id: T-0143
title: Placement under a memory budget, or with no heap
milestone: M22
status: done
kind: design
area: ownership
---

§14.6: "A memory budget or a program with no heap is not expressible yet." It needs a
decision file.

**Where the code is**

| Piece | Where |
|---|---|
| Each allocation's decision, and why it went to the heap | `Decision` and `Decision::label` in `dz_flow/src/placement.rs` |
| What a target has (M17) | §19's M17 row; `#if` on capabilities (§12.10) |

**What it is.** With placement, the compiler already knows where every allocation goes, and
why. A function, a module or a whole target could then ask that nothing go to the heap, and
be told at each allocation that would:

```dz
#[no_heap]
fn mix(out: &mut []f32, history: &mut List<f32>) {   // an audio callback
    let scratch = List<f32>()       // fine: in the scope's region
    history.push(out[0])            // error: `history` grows on the heap
}
```

**Why it matters.** Embedded is one of Dazzle's targets, and M17 needs "no heap" to mean
something. Real-time game code, such as an audio callback or a physics step, wants "no
allocation here" guaranteed. C++ cannot check this; placement can.

**What it would take.** A choice of spelling:

- **A. An attribute on a function or a module** (`#[no_heap]`): every placement that would
  be the heap is an error, with the reason the editor already shows.
- **B. A build setting**, `[build] heap = false`, for M17's targets.
- **C. A budget per region** (`#[region_budget(64 KiB)]`), checked at compile time where
  sizes are known and at run time otherwise.

A language change: a decision file, §14.6, and a §21 row.

## Done (2026-12-01): option A, `#[no_heap]` on a function or a method (r186, D-0144)

The user chose A, reaching into what the function calls, with no promise across releases:
placement may move a value back to the heap later, and marked code then needs changing.
`crates/dz_flow/src/no_heap.rs` reads placement's decisions for the marked bodies and every
body they reach: a summary per body says whether it allocates on the heap and which of its
parameters it allocates through (a container grows with the allocator it keeps), and which
function-valued parameters it calls. At a call the callee's parameters map to the caller's
arguments: a value of the caller's own, placed off the heap, is fine; one it was lent may be on
the heap and is refused (DZ0437); a function value is followed to what callers pass, so
`sort` handing on `ord_before` passes. The driver runs it only when something is marked, in
every mode, the editor and `dz check` included.

Tests: `tests/errors/no_heap_*.dz` (a lent list grown, a callee assigning a copy to a field,
function values handed on and kept in a field, the attribute on a static) and
`tests/run/no_heap` (a method building and sorting a list of its own, a map, `String`'s
`push_str` and `+=`, `format!`, printing, an assertion, a function value known by name),
which makes 5 heap allocations in all with regions on and 16 with them off. The module form
and option B are [T-0335](T-0335-module-with-no-heap-target-with.md), for the user to spell.
