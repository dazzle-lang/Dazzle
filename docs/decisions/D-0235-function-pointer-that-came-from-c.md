---
id: D-0235
title: A function pointer that came from C
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-30](../audit-game-2026-12-24.md#game-30).

**A function pointer that C gave is called in `unsafe`.** Nothing says that it is of the type its declaration has, and every loader (`dlsym`, `SDL_GL_GetProcAddress`) returns one that is not. A Dazzle function, or a closure, given to C and called in Dazzle is as before. This breaks programs that call one in safe code.
