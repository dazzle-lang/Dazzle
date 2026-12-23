---
id: D-0194
title: Whether a text hash is seeded
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22,
[AUD-57](../audit-2026-12-22.md#aud-57), and left out of T-0867.

A `HashMap` hashes text with FNV-1a and no seed, so a program that keys a map by text a stranger
sends (a server, §22) can be sent keys that all land together, and each lookup then reads them all.

- **Seed it once a run.** Such keys cannot be prepared. A loop over a map with text keys then goes
  in another order every run, which §14.6 allows (the order is no particular one) but which makes a
  game or a test harder to repeat.
- **Leave it, and say so** in §14.6. The order stays the same every run, and a server keys by
  something else or takes a limit.
- **Leave it, with a seeded hasher to choose** for a map that needs it.

**Claude suggests the last**: most programs here are games and tools, where runs that repeat matter more.
