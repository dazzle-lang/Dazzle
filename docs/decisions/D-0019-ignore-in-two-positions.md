---
id: D-0019
title: `ignore` in two positions
status: decided
---

**Decided: keep both** (2026-11-30, by the user, with T-0305). `ignore` is a clause,
`f() or ignore`, and a bare statement in a block clause, `or { ignore; return }`. Checked
against real code first: the bare form is used nowhere in `examples/`, `tests/run/` or `std`,
and the clause twice; dropping the bare form was offered and not taken. No language change.

**And it is checked** (2026-12-06, by the user, with T-0433, r208). The spec had kept the
bare form `[PROPOSED]` and the parser refused it. Asked again, the user kept it, for a reason
found then: in a `!->` function `f() or { return }` returns success and drops the error,
where `f() or return` passes it on, and nothing said so. So a block clause given an `Error`
that leaves by `return`, neither binding the error nor saying `ignore`, warns (`DZ0912`), and
`ignore` is what says the drop is meant. `ignore` outside an `or` clause is `DZ0911`.

It is a clause (`f() or ignore`) and a bare statement (`or { ignore; return }`). Probably fine, possibly one word doing two jobs. Decide against real code after M12
