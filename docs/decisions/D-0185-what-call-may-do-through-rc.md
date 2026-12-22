---
id: D-0185
title: A call may not write, through an `Rc`, what one of its arguments views
status: decided
---

**Decided by the user, 2026-12-22.** Raised by the audit of that day, [LANG-08](../audit-2026-12-22.md#lang-08). Built by T-0794, which writes it into the spec and §21; until then the compiler does what it did.

A function given a view into an `Rc`'s value and another handle of the same `Rc` could free what the
view points into and then read it. The caller's views ended only after the call.

**What a call writes through an `Rc` is tested against its arguments and its receiver, at the call**
(`DZ0420`), as what its `kills` clause names is. What it writes is worked out from the bodies, as
D-0162 has it, and nothing is written in a signature.

- **By path, not by type**: a body that replaces `names` may still be given a view of `children`, so
  the compiler records which fields a body frees, not only which `Rc` types it writes. Without
  paths, a recursive walk over a tree of `Rc` would be refused.
- The receiver counts: an actor's `die(&self)` that clears the list it is in and then reads
  `self.name` is refused. The way out is to copy what is read afterwards first.
- **To be tried on the roguelike and the other examples before it lands.** If it refuses reasonable
  code there, it comes back to the user with that code, and is not landed as it is.

T-0817 is the same check being too strict, and is done with it.

**Built** in r325. It refused none of the examples, the roguelike included.
