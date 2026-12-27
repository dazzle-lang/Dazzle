---
id: T-1370
title: What is got from a list in an element is not ended by a change to that list
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

**Critical.** Found 2026-12-26 by the same audit as T-1369. Safe code that reads freed memory.

```dz
for &p in clubs[0].squad.filter(fn(p) { return p > 3 }) {
    clubs[0].squad.push(1)
    println!("{}", p)
}
```

What a call gives that is somewhere in its input was tied to what the input is tied to. For a local that is the list. For a list in an element it is the memory of the
outer list, which is what holds the element, so a change to the inner list ended nothing. `filter`, `map` and every function `in (a, b)` given a value with no
place (a closure written there) went that way. A view struct over such a list had the same fault by another path, which `fuzz_walks.py` found.

## Built

- `Origin::anywhere_in`: a result somewhere in an input is said twice, by what holds the input and by the input itself, and whatever is got from it keeps both.
- `through_view_field`: the memory a clause goes on to is said beside what holds it.
- `tools/fuzz_walks.py`: 20 places for a list, 21 ways to walk or view it, 6 ways to change it. The compiler before accepted 300 of its bad functions, and this one none;
  the good ones gave the same on both.

## Where the code is

| What | Where |
|---|---|
| the rule | `crates/dz_flow/src/ties/body.rs`, `anywhere_in`, `ended_within` |
| the uses | `ties/body/calls.rs`, `parallel.rs`, `stored.rs`, `views.rs` |
| the tests | `tests/errors/list_in_an_element_walked.dz`, `tests/run/lists_in_elements_walked`, `tools/fuzz_walks.py` |
