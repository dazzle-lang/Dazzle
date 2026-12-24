---
id: T-1131
title: A recipe says which of a library's types may go to another thread
milestone: M22
status: open
kind: feature
area: interop
filed: 2026-12-24
---

From [GAME-32](../audit-game-2026-12-24.md#game-32), answered by the owner on 2026-12-24.

Decided in D-0236: **`send = ["Stream"]` in a library's section of `dazzle.toml` names the C types that may be given to another thread**, so a handle over one is `Send`. The recipe vouches for it, as `keeps` and `frees` do. A name that is no type of the library is an error.
