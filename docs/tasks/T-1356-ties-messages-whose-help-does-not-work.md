---
id: T-1356
title: Four messages about ties whose help cannot be followed
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

RV-31 of the audit.

- `DZ0421` for a closure said to write `sends v to p`, which a closure cannot (`DZ0201`). It says to write a `fn` that takes `p` as a `&mut` and has the clause.
- `DZ0436` for `in (a@home, b@home)`, in the function and at each call, said that there was "no unambiguous declared tie". It says that a result in either is `in (a, b)`, which is accepted.
- `DZ0436`'s general help said to bind a temporary to a `let`, which helped in no case met. It says to keep the value, or the owner and an index, and `dz explain DZ0436` with it.
- `o[0] += 2` on a `List<&mut i32>` was right before this: T-1341 made it valid.

## Where the code is

| What | Where |
|---|---|
| the texts | `report` in `crates/dz_flow/src/ties/report.rs`; `crates/dz_diag/explain/flow.md` |
| several homes | `SEVERAL_HOMES`, `Analysis::several_homes` in `crates/dz_flow/src/ties/body.rs`, used in `body/exprs.rs` and `body/calls.rs` |
| the tests | `tests/errors/{closure_hands_on_a_view,result_in_two_homes}.dz`, whose `// says:` lines hold the words |
