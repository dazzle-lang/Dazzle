---
id: D-0239
title: A C typedef of a number has its name
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-46](../audit-game-2026-12-24.md#game-46).

**A typedef of a number is imported as an alias of the type it is on the target**: `gl::GLsizeiptr` is `i64` on a desktop and `i32` on the web, and `n as gl::GLsizeiptr` is right on both.
