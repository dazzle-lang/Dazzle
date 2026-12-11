---
id: D-0163
title: Whether lends says what the lent threads may grow, so a world grown only by its owner stays in an ordinary region
status: decided
---

**Decided by the user, 2026-12-11 (T-0541): no change.** D-0119, D-0129 and D-0161 stand as
they are; nothing in the spec changes, so there is no §21 row.

**The question.** A value a function lends to a `parallel` block goes to the shared region
of the scope that makes it (D-0161) wherever the function's `kills` says it may be grown, and
`kills` counts the function's own thread too. An ECS whose world is grown on the main thread
and lent to systems that only write components in place therefore has its world in the shared
region, which its threads never needed: the langbench ECS's `physics` says `kills w lends w`
only to fit the systems' one stored type.

**The options put to the user.**

- **A. No change.** The shared region stays for every lent value whose lender may grow it. A
  program that wants its world in an ordinary region has its systems record what they would
  grow in a command buffer, which the world's owner applies, so nothing that lends the world
  also kills it.
- **B. Ties on `lends`**, `lends w@*` for "written, never grown" on the other threads.
- **C. Two clauses**, `lends w` for written in place and another for grown there.
- **D. A property of the type**, "grown only by its owner's thread", the user's idea: a
  `parallel` call that kills such a value is refused, and placement keeps it in its region
  whatever the lender's `kills` says.

**Why A.** The shared region was to cost something an ordinary region does not: a lock on
every allocation, and what it frees kept to its scope's end. Measured on Linux on 2026-12-10,
`ecs_frames` (T-0549's forms, after T-0551), it does not:

| The world | Per frame | Peak |
|---|---:|---:|
| lent, in the shared region | 1.110 ms | 11.1 MiB |
| in an ordinary region, its systems using a command buffer | 1.122 ms | 12.0 MiB |
| in an ordinary region, never lent | 1.147 ms | 10.4 MiB |

So B, C and D would each add to the language (a clause on every lending function, or a new
property of types, a check and a diagnostic) for a cost that is not there, and the command
buffer, the user's own way out (2026-12-10), already keeps a world in a region where a program
wants it. B and C also fail for a list of systems one of which grows in its block (its type
takes the widest clause); D does not, and is the one to take if this is reopened.

**When to reopen.** If the shared region is measured costing time or memory on Windows, the
main target, where the lock and the kept memory may cost more: `python
tools/bench_ecs_frames.py` there, `lent` against `buffered`. T-0480 holds that run. Then D
first.
