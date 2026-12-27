---
id: T-1409
title: A method takes another's own pointer and says no kills
milestone: M22
status: done
kind: bug
area: ties
filed: 2026-12-27
---

Found 2026-12-27 by the new reference checker (T-1394), which refuses it; today's accepts it. `from` takes the `own ^mut T` of `other`, by `take(&mut other.m_slot)`, and the pointer goes with the new value. What the caller got by `a.get()` is freed as `_b` ends, and nothing
said that `from` kills it: heap-use-after-free under AddressSanitizer. The one in `tests/workspace/typed` (`Owner::from`) has to say `kills other` too.

Done 2026-12-27: the second reference checker refuses it, and decides in `dz check` beside the first (T-1434). Test: `tests/errors/container_by_hand_frees_unsaid.dz`.
