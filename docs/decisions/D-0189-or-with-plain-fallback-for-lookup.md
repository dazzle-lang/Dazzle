---
id: D-0189
title: `or` with a plain fallback for a lookup
status: decided
---

**Decided by the user, 2026-12-24: spec §9.4.** Raised by the audit of 2026-12-22,
[LANG-12](../audit-2026-12-22.md#lang-12). Built by T-1032.

**`or` with a plain fallback, where the left side gives a reference, gives a copy**, for plain data
only: `m.get(&1) or 0`, `xs.first() or 0`, and `m.get(&k) or "none"` where the values are `const &str`.
Handles and pointers alike: `e.health or 7`. They were `DZ0523`, because the left side is a reference,
and counting words in a map took three lines instead of one.

T-0003 had kept the refusal for handles: `or` would copy silently, "which this language does not do
elsewhere", and its type would follow its right side. D-0140 has since made `let x = xs[i]` copy plain
data, so the first reason no longer holds.

A value that is not plain data keeps the error, whose help says to clone it. A fallback that is a
reference, or a clause that leaves, gives the reference as before.
