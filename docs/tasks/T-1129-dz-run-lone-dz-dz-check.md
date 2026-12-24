---
id: T-1129
title: `dz run lone.dz` and `dz check lone.dz`
milestone: M22
status: open
kind: feature
area: tooling
filed: 2026-12-24
---

From [GAME-17](../audit-game-2026-12-24.md#game-17), answered by the owner on 2026-12-24.

Decided in D-0234: **`dz run lone.dz` and `dz check lone.dz` take a file that is in no project**: it is a project of that one file with `std` open, and its build goes in the user's cache folder, never beside the file. Other commands take a project's folder, as before.
