---
id: D-0237
title: A C union with a tag
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-37](../audit-game-2026-12-24.md#game-37).

**A recipe names a C union's tag, and it is imported as a Dazzle union**, read with `switch` and no `unsafe`. The recipe says which value of the tag means which member. A value the recipe does not name has a case of its own, since C may add one.
