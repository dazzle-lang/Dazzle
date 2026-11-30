---
id: D-0052
title: A union variant that owns something
status: decided
revised: r135 (D-0106)
---

**Revised since, by r135 (D-0106):** the member is `clone`, not `copy` (§6.1). The rest is the decision as it was made; the spec is what the language is now.

**§7.5's proposal adopted: a union owns its active payload.** It is dropped with the union, dropped before another variant is assigned, and moved by moving the active payload. A union is copyable only when every variant is. This is also what lets a variant carry a struct with a constructor, `copy`, `drop`, base or `virtual` method (§7.5)
