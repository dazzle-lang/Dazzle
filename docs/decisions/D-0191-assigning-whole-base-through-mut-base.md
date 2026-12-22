---
id: D-0191
title: Assigning a whole base through `&mut Base`
status: open
---

**Open: the user has not decided it.** Raised by the audit of 2026-12-22, [LANG-14](../audit-2026-12-22.md#lang-14). T-0807 waits for it.

Behind T-0807 (AUD-24). It could be refused as slicing, or defined. **The audit suggests: define it** as "the base's own fields are written, and nothing else", in §7.3. Setting an actor's position this way is useful, and the reader expects exactly that.
