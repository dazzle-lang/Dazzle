---
id: D-0194
title: Whether a text hash is seeded
status: decided
---

**Decided by the user, 2026-12-24: spec §14.5.** Raised by the audit of 2026-12-22,
[AUD-57](../audit-2026-12-22.md#aud-57), and left out of T-0867.

A `HashMap` hashes text with FNV-1a and no seed, so a program that keys a map by text a stranger
sends (a server, §22) can be sent keys that all land together, and each lookup then reads them all.

- **Seed it once a run.** Such keys cannot be prepared. A loop over a map with text keys then goes
  in another order every run, which §14.6 allows (the order is no particular one) but which makes a
  game or a test harder to repeat.
- **Leave it, and say so** in §14.6. The order stays the same every run, and a server keys by
  something else or takes a limit.
- **Leave it, with a seeded hasher to choose** for a map that needs it.

**The last.** Text keeps today's hash, the same every run, since most programs here are games and tools, where
runs that repeat matter more. A map that needs a seed is to be given one: a `HashMap` cannot take a hasher
today, and how it could is [D-0216](D-0216-hasher-a-map-may-choose.md), open.
