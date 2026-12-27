---
id: T-1384
title: `dz fix` writes an `in` that covers one of two references a result holds
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

Found 2026-12-26 by a newcomer's audit: sixteen programs written from the documents alone. `DZ0439`'s help and `dz fix` write `in l.clubs[*].squad@items`, which covers the `&i32` and not the `&Club`, and the next check refuses it (`DZ0414`). It should be both,
`in (l.clubs@items, l.clubs[*].squad@items)`, or `in l@*`.

```dz
struct Club {
    pub name: String
    pub squad: List<i32>
}

struct League {
    pub clubs: List<Club>
}

fn scorers(l: &League) -> List<(&Club, &i32)> {
    let mut all = List<(&Club, &i32)>()
    for &c in l.clubs {
        for &p in c.squad {
            all.push((c, p))
        }
    }
    return all
}

fn main() {
    println!("{}", scorers(&League{}).len())
}
```

Done: with more than one view in the result, an array is written beside a part of one of its elements, `in (l.clubs@items, l.clubs[*].squad@items)`. A result with one view is written as before.

## Where the code is

| What | Where |
|---|---|
| the clause that is written | `crates/dz_flow/src/ties/report.rs`: `narrowest_in` |
| whether a type holds two views | `crates/dz_check/src/ties.rs`: `holds_two_views` |
| the test | `crates/dz/tests/fix.rs`: `an_in_for_two_views_covers_both` |
