---
id: T-1454
title: A result anywhere under a tie over fields of different types could not be written
milestone: M12
status: done
kind: bug
area: ownership
filed: 2026-12-28
---

Found writing the test of T-1480. **Valid code refused**, with a help that sent the programmer in a circle:

```dz
struct Index {
    m_at: HashMap<i32, i32>
    m_order: List<i32>
    tie @all = m_at, m_order

    pub fn first(&self) -> (&i32)? in self@all {     // DZ0414: write `in self@all@*`
        return m_order.get(0)
    }
}
```

`in self@all@*` was `DZ0562`: "a tie path ends at `@all`, which ties fields of different types". A path cannot go on into them, for
there is no one type to go on into, but `@*` goes into none: it is anywhere under all of them.

**Done 2026-12-28 (r515).** `@*` is taken there. `tests/run/ties_over_two_containers`, and
`tests/errors/anywhere_under_a_tie.dz` for what must still be refused after it.

## Where the code is

| What | Where |
|---|---|
| a path walked, and where it ends | `Walker::walk` in `crates/dz_check/src/ties.rs` |
| what the clause names | `ClauseStep::Anywhere` in `crates/dz_flow/src/steps/ties/clauses.rs` |
