---
id: T-1132
title: A tagged C union is imported as a Dazzle union
milestone: M22
status: open
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-37](../audit-game-2026-12-24.md#game-37), answered by the owner on 2026-12-24.

Decided in D-0237: **A recipe names a C union's tag, and it is imported as a Dazzle union**, read with `switch` and no `unsafe`. The recipe says which value of the tag means which member. A value the recipe does not name has a case of its own, since C may add one.
