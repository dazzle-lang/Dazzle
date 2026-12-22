---
id: D-0189
title: `or` with a plain fallback for a lookup
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-12](../audit-2026-12-22.md#lang-12).

`m.get(&1) or 0` and `xs.first() or 0` are DZ0523, because the left side is a reference. Counting words in a map needs three lines instead of one.

T-0003 settled this for handles: `or` would copy silently, "which this language does not do elsewhere", and its type would follow its right side. D-0140 has since made `let x = xs[i]` copy plain data, so the first reason no longer holds.

**The audit suggests: allow it when the value is plain data**, giving a copy, for lookups and handles alike. `const &str` values belong here too: `m.get(&k) or "none"` is refused now.
