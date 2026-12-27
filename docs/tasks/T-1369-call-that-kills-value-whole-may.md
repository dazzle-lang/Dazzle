---
id: T-1369
title: A call that kills a value whole may be given what is inside it
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

**Critical.** Found 2026-12-26 by the audit that writes real programs: an event bus kept in the world it is run on. Safe code that reads freed memory.

```dz
fn step(b: &Bus, w: &mut World) kills w {
    let first = &b.items[0]
    w.bus.items.reserve(1000)
    println!("{}", first)
}
step(&w.bus, &mut w)
```

With `kills w.bus` it was `DZ0420`. An argument was compared with what dies only if it pointed at the owner of it, or if its address went; one that points into a
value the clause ends whole has an address that stays, and owns memory that does not.

## Built

- `ties/body/calls.rs`: `inside`, an input at a place that owns memory, under the place the clause ends. A field that owns none may still be given.
- The method, the function value and the trait object go through the same function, and are refused too.

## Where the code is

| What | Where |
|---|---|
| the check | `crates/dz_flow/src/ties/body/calls.rs`, `inside`, `owning` |
| the tests | `tests/errors/argument_inside_what_is_killed.dz`, `tests/run/lists_in_elements_walked` |
