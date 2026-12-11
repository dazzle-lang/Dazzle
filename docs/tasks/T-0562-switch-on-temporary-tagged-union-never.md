---
id: T-0562
title: A switch on a temporary tagged union never drops it
milestone: M8
status: done
kind: bug
area: codegen
---

**Found on 2026-12-11**, probing the siblings of T-0559 and T-0560 after the roguelike's
fourth feature (T-0138). `switch holder() { case Has { … } default {} }`, where `holder()`
returns a tagged union whose payload has a drop (`Has { r: Res }`, `Res` with `impl Drop`),
never drops the value: no arm form drops it (no binding, `Has(&r)`, a `default` that
matches, the switch used as a value). The same value switched on from a local is dropped at
the end of its scope. It leaks silently: a `String` or an `Rc` in the payload is never given
back. It predates T-0559 (a `dz` built before it does the same).

**Why, most likely.** `dz_c`'s `fn switch` puts a subject that is not a place into a
temporary, `temp_of(&sty, s)`, and never queues that temporary's drop, where a call's other
temporaries go to `stmt_drops`.

**What to do.** Queue the temporary's drop glue on `stmt_drops` (dropped after the switch,
or after the statement that holds a switch used as a value), unless an arm moves its
payload out: check first whether an arm may bind a temporary's non-plain payload by value
(`case Has(r)` on `holder()`), and if so drop only what is left. Test in
`tests/run/hazards_drops`, a `Res` payload switched on as a temporary in each arm form above,
each printing its `drop` once, and run it under `--track-memory`.

**Also seen, smaller:** `case Has(_)` on a payload holding a `Res` is refused, DZ0403 "`_`
would be a copy of a payload", though `_` copies nothing; `case Has { … }` is the way round.
`_` there should bind nothing and be accepted.

**Done 2026-12-11.** No arm can move a payload out, since one that is not plain data is
bound by reference (DZ0403), so the switch's temporary is dropped whole: its drop glue goes
on `stmt_drops` as the temporary is made, before the arms are lowered, so it runs when the
statement ends and, through `drop_temps_on_exit`, when a `return`, `break` or `continue`
leaves an arm. `case Has(_)` is accepted: `case_binding_type` skips the copy check for `_`,
whose C copy nothing drops. `tests/run/hazards_drops` switches on a temporary in each arm
form and returns from one, each payload dropped once, `--track-memory` clean;
`tests/workspace/typed/src/payload_ignored.dz` has `case Taken(_)`, paired with
`tests/errors/case_copy_of_move_only_payload.dz`.

## Where the code is

| Piece | Location |
|---|---|
| A `switch`'s subject in C, its temporary | `crates/dz_c/src/lower.rs`, `fn switch` |
| A statement's temporaries dropped | `crates/dz_c/src/lower.rs`, `stmt_drops`, `flush_stmt_drops` |
| The DZ0403 for a payload copied, and `_` | `crates/dz_check/src/check.rs`, `case_binding_type` |
| The tests | `tests/run/hazards_drops` (`switched_temporaries`), `tests/workspace/typed/src/payload_ignored.dz` |
