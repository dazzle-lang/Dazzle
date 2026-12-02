---
id: D-0144
title: "#[no_heap]: a function, and everything it calls, allocates nothing on the heap"
status: decided
---

**Decided, 2026-12-01, by the user: spec §12.8, §14.6, r186.** The question of
[T-0143](../tasks/T-0143-placement-under-memory-budget-or-with.md), which §14.6 left as "not
expressible yet".

**The question.** Placement already decides where every allocation goes, and why (§14.6). Real
time code (an audio callback, a physics step) and embedded targets (M17) want to be told that
something allocates nothing on the heap, which C++ cannot check. How is that asked for?

**The options put.**

- **A.** An attribute on a function (or a module), `#[no_heap]`: every placement that would be
  the heap is an error, with the reason the editor already shows.
- **B.** A build setting, `[build] heap = false`, for a whole target.
- **C.** A budget per region, `#[region_budget(64 KiB)]`, checked at compile time where sizes
  are known and at run time otherwise.

**The user chose A**, and two things about it:

1. **It reaches into what the function calls.** A call to a function that allocates on the
   heap, itself or in anything it calls, is an error in the marked function, pointing at the
   call and at the allocation it leads to. Otherwise `#[no_heap]` would promise nothing at run
   time.
2. **No promise across releases.** `#[no_heap]` makes placement visible: a function that
   compiles today could stop compiling if a later release placed something on the heap that it
   placed in a region before. Before 1.0 that is allowed, and the error says what moved and
   why; people fix their code.

**What it means.**

- **On a function or a method** with a body (DZ0315 elsewhere). Nothing the function does,
  and nothing anything it calls does, allocates on the heap (DZ0437, at each allocation).
- **What is the heap.** A placement decided as `heap: …` (a value stored where a region cannot
  follow, assigned to a field, `Rc`, given to another thread), a copy that is not placed (one
  assigned to a field), an allocation through `Allocators::Global` or an allocator kept in a
  static, a call to C's `malloc` and its kin, and a project with regions off
  (`[build] regions = false`), where every value is.
- **What the function is lent may be on the heap.** A container a caller lends grows wherever
  the caller put it, so growing one (`history.push(x)` on a `&mut List` parameter, a field of
  `self` in a method) is refused. A value the function builds and keeps is in its region, and
  growing it is fine.
- **A function value must be known.** A call through a function the marked code is handed
  resolves to what its callers pass, `sort` handing on `ord_before`, and that is held to the
  same rule; one kept in a field or computed could be any, and is refused.
- **What it does not look into:** what C and C++ code allocate inside themselves, which the
  compiler cannot see; and a path that panics, since the program is ending. Freeing is not
  allocating.
- **A module** has no attribute of its own: a module is its `dazzle.toml` (§3.1). How a whole
  module is marked is left for the user, as is B for M17's targets.

`DZ_REGIONS=0`, the test switch that turns placement off in one build, is not seen by the
check, which reads the program; `[build] regions = false` is.
