---
id: T-1582
title: "`Reload`: what a type does after its program's code was swapped"
milestone: M13
status: open
kind: feature
area: language
filed: 2026-12-30
---

The third part of D-0282, agreed with the user on 2026-12-30: `impl Reload for Device { fn reload(&mut self) { … } }`, run after a swap and before the next tick, for the state's
fields top to bottom, a list's items first to last, and then for their owner; `drop` is the reverse. Most types need none, as what a C library holds stays.
