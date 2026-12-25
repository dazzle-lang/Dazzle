---
id: T-1232
title: A `virtual` method with a body cannot say `sends` for its overrides
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-24
---

Found by the audit of ownership and memory of 2026-12-24 (MO-Q1), and settled by the owner on 2026-12-25 (D-0271). `Shelf::keep(s)`, `virtual` with a body that keeps
nothing, could not say `sends s to self` (`DZ0422`), and without it a `Bookcase` that keeps `s` was `DZ0909`. Only an abstract base could have such an
override.

**Done** (2026-12-25): on a `virtual` method, `sends` is a promise for the overrides, and the body is not held to sending. An override and a plain
method are, as before, and an override may send only what its base's clause names. Where a body sends what the clause leaves out
(`DZ0421`), the fix keeps the pairs promised.

A caller reads the clause of the method it calls, never its body, which is what an abstract base relied on already: what a call keeps or lets go is
worked out from bodies only for methods with one (`placement.rs` and `release.rs` ask for `Dispatch::Static`).

Tests: `tests/run/virtual_sends` (through `&mut Shelf`, a `Box<Shelf>`, an `Rc<Shelf>` and a list of boxes; run under ASan, with regions and without),
`tests/errors/virtual_sends_held_to.dz`, and cases in `typed/` and `typeerrors/`.

## Where the code is

| What | Where |
|---|---|
| a body held to its `sends` | `crates/dz_flow/src/ties/report.rs`, `report_homes` |
| an override held to its base | `crates/dz_check/src/check/conformance.rs`, `clauses_within_base` |
