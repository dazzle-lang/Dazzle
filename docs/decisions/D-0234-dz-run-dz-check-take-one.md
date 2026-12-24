---
id: D-0234
title: `dz run` and `dz check` take one file
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-17](../audit-game-2026-12-24.md#game-17).

**`dz run lone.dz` and `dz check lone.dz` take a file that is in no project**: it is a project of that one file with `std` open, and its build goes in the user's cache folder, never beside the file. Other commands take a project's folder, as before.
