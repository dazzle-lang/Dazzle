---
id: T-1134
title: A C typedef of a number is imported by its name
milestone: M22
status: open
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-46](../audit-game-2026-12-24.md#game-46), answered by the owner on 2026-12-24.

Decided in D-0239: **A typedef of a number is imported as an alias of the type it is on the target**: `gl::GLsizeiptr` is `i64` on a desktop and `i32` on the web, and `n as gl::GLsizeiptr` is right on both.
