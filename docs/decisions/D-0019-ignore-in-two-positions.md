---
id: D-0019
title: `ignore` in two positions
status: decided
---

**Decided: keep both** (2026-11-30, by the user, with T-0305). `ignore` is a clause,
`f() or ignore`, and a bare statement in a block clause, `or { ignore; return }`. Checked
against real code first: the bare form is used nowhere in `examples/`, `tests/run/` or `std`,
and the clause twice; dropping the bare form was offered and not taken. No language change.

It is a clause (`f() or ignore`) and a bare statement (`or { ignore; return }`). Probably fine, possibly one word doing two jobs. Decide against real code after M12
