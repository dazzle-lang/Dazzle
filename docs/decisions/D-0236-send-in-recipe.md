---
id: D-0236
title: `send` in a recipe
status: decided
---

**The owner decided it, 2026-12-24**, on [GAME-32](../audit-game-2026-12-24.md#game-32).

**`send = ["Stream"]` in a library's section of `dazzle.toml` names the C types that may be given to another thread**, so a handle over one is `Send`. The recipe vouches for it, as `keeps` and `frees` do. A name that is no type of the library is an error.
