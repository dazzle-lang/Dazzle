---
id: T-1130
title: Calling a function pointer that came from C is unsafe
milestone: M22
status: open
kind: bug
area: interop
filed: 2026-12-24
---

From [GAME-30](../audit-game-2026-12-24.md#game-30), answered by the owner on 2026-12-24.

Decided in D-0235: **A function pointer that C gave is called in `unsafe`.** Nothing says that it is of the type its declaration has, and every loader (`dlsym`, `SDL_GL_GetProcAddress`) returns one that is not. A Dazzle function, or a closure, given to C and called in Dazzle is as before. This breaks programs that call one in safe code.
