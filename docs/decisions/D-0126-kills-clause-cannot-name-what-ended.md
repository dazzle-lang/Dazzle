---
id: D-0126
title: A kills clause cannot name what is ended through a view taken by value
status: decided
---

**Decided, 2026-11-28, r166: spec §6.7.** The user's call: keep it refused.

**The question.** A view taken by value views the caller's memory, and a function could end
that memory through it and declare nothing, a use after free. It could not have declared it:
a `kills` clause goes only through a `&mut` or `^mut` parameter, `self` or a static
(DZ0564).

**Decided.** Ending anything through a view taken by value is an error (DZ0415). The
function takes the view as `&mut`, `w: &mut Write`, and names what dies through it.

**Not taken.** Letting a clause name a path through a by-value view, `kills
w.items@items`, which would be a new rule for one more spelling of what `&mut` already
says. A system that takes its query by value therefore ends nothing through it.
