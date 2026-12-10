---
id: D-0001
title: Default type of an unsuffixed float literal
status: decided
---

**`f64`**, matching every other language. Context still wins, so `f32` code is unaffected (§2.5)

**Context includes a binding's first use** (T-0475, 2026-12-10, the user's call, r250): `let x
= 1.5` is `f32` when `x` is first used as one. The default holds where no use types it.
