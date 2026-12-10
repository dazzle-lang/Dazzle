---
id: D-0161
title: Lent memory goes to a shared region of the scope it would be in, not the heap
status: decided
---

**Decided by the user, 2026-12-10 (T-0521), r252: spec §22.6, §22.12.** Refines D-0119's
"callers put what they give there on the heap" and D-0129's "the same values go to the
heap"; what `lends` means, what it keeps apart and how a function type carries it are
unchanged.

**The problem.** A region is grown by the thread that made it, and only that one: its
memory comes from the thread's own region stack and slots. So what another thread may grow,
a container lent to a `parallel` block's call or a `parallel for`'s passes, or given to a
function that `lends` it, went to the heap, which any thread may use. The heap had no other
advantage for it. An ECS whose world was lent to its systems' blocks ran every list made for
the world on the heap, and a 2 MB list rebuilt each frame took fresh pages from the system
every frame: on Windows 185,000 page faults over 200 frames, and 1.6 times Goose's time
(T-0525).

**The decision.** What is lent to another thread, and would otherwise be in a block's region,
is in that block's **shared region**: a second region of the same scope, opened with it and
ended with it, which any thread may grow. Everything else the scope makes stays in its
ordinary region, so only lent memory pays for sharing.

- The shared region's memory comes from the heap in chunks, not from any thread's region
  stack, so which thread grows what does not matter. Each operation takes a lock.
- What it frees is kept for what it allocates next, and a big block keeps its pages, so a
  list rebuilt each frame takes the same memory each frame. All of it goes back when the
  scope ends.
- It is chosen when the program is compiled, as every placement is: a scope that lends
  nothing has none, and a program with no `parallel` block pays nothing.
- What would be a result, a home or an arena, given by value to a call in `parallel`, or
  made by a pass of a `parallel for` is on the heap, as before.

**Measured on the prototype** (Windows, clang, whole process, median of 10): the langbench
ECS 0.578 s to 0.450 s serially and 0.473 s to 0.419 s with its systems in `parallel`, page
faults 184,714 to 15,056, peak commit 35.0 to 50.1 MiB; `ecs_frames` 0.276 s to 0.222 s,
faults 90,040 to 5,285, commit 12.1 to 18.2 MiB. It holds more because it keeps what it
frees until the scope ends, and rounds a big block up to a power of two.

**Not chosen.** Saying in `lends` what another thread may grow, so less went to the heap
(T-0521's first two options): with lent memory in a region, how much is lent matters little.
Per-thread lanes in the shared region, each bumping its own chunk without the lock, are the
optimisation for when a contended program shows the lock costs.
