---
id: T-1303
title: A literal's fields are checked in the order declared and run in the order written
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

Safe code, accepted, that reads freed memory (RV-10 of the audit of references and views):

```dz
struct P { a: i32  b: i32 }

let r = &list[1]
let p = P{ b: add(&mut list), a: r }      // `add` runs first, and `r` is read after it
```

Its mirror, `P{ b: r, a: add(&mut list) }`, valid, was refused. So for a union's payload.

A macro's literal, `P{ b: $x, a: say(1) }`, ran `say(1)` first: the C sorted the fields by where they are in the file, and what a macro
wrote is all at its invocation. A literal, or a call that names its arguments, in a pattern over a pack ran in the declared order too.

## Built

The checker records the order a literal's fields are written in beside the order a call's named arguments are, `Body::arg_orders`, and everything
that needs it asks `Body::in_turn`: the ties check, the move check and the C. A copy of a pattern keeps it.

The other walks of `dz_flow` over a literal's fields (`placement`, `release`, `no_heap`, `births`, `implicit`, `held`, `freed`, `given`) ask whether
any part does something, or collect the parts, and give the same answer in either order. What is kept per field while the walk goes on, homes and
guards, is kept by the ties walk itself.

## Where the code is

| What | Where |
|---|---|
| the order recorded | `field_values` in `crates/dz_check/src/check/aggregates.rs`, `mark_arg_order` in `build.rs` |
| read | `Body::in_turn` in `crates/dz_hir/src/lib.rs`; `StructLit` in `dz_flow/src/ties/body/exprs.rs` and `dz_flow/src/lib.rs`; `run_order` in `dz_c/src/lower/args.rs` |
| the tests | `tests/flow/literal_fields_held_as_written.dz`, `tests/errors/literal_by_a_macro.dz`, `tests/run/literal_fields_as_written` |
