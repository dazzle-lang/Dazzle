---
id: T-1480
title: A tie over two containers of different types refuses every method that changes the second
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-27
---

Found 2026-12-27 by the audit of large programs, writing an LRU cache. Refused, and the help asks for the clause that is
already written:

```dz
struct Index {
    m_at: HashMap<i32, i32>
    m_gone: HashSet<i32>
    tie @all = m_at, m_gone

    pub fn forget(&mut self) kills self@all {
        m_gone.clear()                // DZ0415: `forget` kills `self.m_at`…; the body needs `kills self@all`
    }
}
```

§6.7: a clause that names the tie says no more than a body that kills only one of its paths. The same with a `HashSet` first and
a `HashMap` second, and a `HashMap` first and a `List` second. Accepted: changing the **first** (`m_at.clear()`), and two
containers of one generic type even with other arguments (`HashMap<i32, i32>` and `HashMap<i32, i64>`).

The same mistake makes `m_index.remove(&m_slots[i].key)`, with one tie over both, `DZ0420` or `DZ0414`, as if one were the
other.

**Until then:** one `tie` for each container.

**Done 2026-12-28.** The check over simple instructions, which decides since T-1452, keeps each path of a tie as itself. `tests/run/ties_over_two_containers`.

## Cause

`rewrites` and `canonicalize` turn a path that starts at the second container, `self.m_gone…`, into the tie's first,
`self.m_at…`, and go on reading its later steps with the **first** path's type. So what a `HashSet` calls its own memory is
looked up among a `HashMap`'s ties, and what the clause expands to, under `HashMap`, does not cover it in `compare_ties`.

## Where the code is

| What | Where |
|---|---|
| a tie's paths made one | `rewrites`, `canonicalize`, `canonical_field` in `crates/dz_flow/src/ties.rs` |
| what a clause covers | `compare_ties`, `ties`, `collect_ties` in `crates/dz_flow/src/ties.rs` |
| the message | `crates/dz_flow/src/ties/report.rs` |
