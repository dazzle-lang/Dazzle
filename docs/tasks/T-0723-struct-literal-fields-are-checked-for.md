---
id: T-0723
title: Struct literal fields are checked for moves in declared order, run in written order
milestone: M5
status: done
kind: bug
area: flow
---

**Found 2026-12-16**, reading how a struct literal keeps its written order, for named
arguments (T-0068). A struct or union literal's fields run in the order they are written
(spec §7.2, D-0049): the C backend sorts them by where they are written (`as_written` in
`crates/dz_c/src/lower.rs`). The ownership check walked them in the order the type declares
them, which the HIR holds them in. The two disagreed whenever a literal was written out of
order:

```dz
struct Pair {
    pub a: String
    pub b: String
}

let s = String("hello")
let p = Pair{ b: s, a: s.clone() }   // accepted, and `a` was cloned from the moved-out `s`
```

It printed ` hello`: `a` empty, cloned from a `String` already moved into `b`. Safe code
that did the wrong thing. The other way round, `Pair{ b: s.clone(), a: s }`, which reads
before it moves as written, was refused (`DZ0401`).

**Fixed**: `dz_flow` walks a struct literal's fields and a union variant's payload in the
order they are written (`as_written` in `crates/dz_flow/src/lib.rs`), as the C runs them.
Held by `tests/flow/struct_literal_moves_in_written_order.dz` (refused, `DZ0401`) and
`tests/flow/struct_literal_reads_before_it_moves.dz` (accepted, a struct's and a union
variant's).

## Where the code is

| What | Where |
|---|---|
| The ownership walk | `crates/dz_flow/src/lib.rs`, `value`'s `StructLit` and `UnionVariant` arm, `as_written` |
| The C's order | `crates/dz_c/src/lower.rs`, `as_written` |
| Tests | `tests/flow/struct_literal_*.dz` |
