---
id: D-0289
title: "parallel for … into: each thread has its own, merged at the end"
status: decided
---

**The owner agreed to it, 2027-01-01** (T-0443), as it was shown:

```dz
trait Merge { fn merge(&mut self, part: Self) }

let mut all = Totals{}
parallel for &u in units into all {
    all.hits += u.hits
}
```

- In the body `all` is the thread's own, and starts at its type's default. The `all` outside is not reached from there.
- At the end each is merged into the `all` outside, in the order of the passes, so a list comes out as the plain loop's. What `all`
  held stays, first.
- `Merge` is a trait that any type implements. The compiler knows no type by name.
- Not for a number: whether a sum or a maximum is meant is not the compiler's to guess. Its message says to put it in a struct with
  a `merge` of its own.
- A sum of floats may differ a little with how many cores there are. The spec says so, and it is not refused.

**Chosen while building it**, each the plainest:

- `into` is a word of this loop alone, and not a keyword elsewhere.
- What follows it is a name, not any place: in the body the name has to mean the thread's own.
- A `HashMap` is `Merge` when its values are, and two equal keys keep the two values merged. One of numbers is not, as a number is
  not: taking the later value, as `insert` does, would lose counts without a word.
- A `SlotMap` is not: its keys are where its elements are, which a merge would change.
- A loop that consumes an array it owns is refused with `into` for now (T-1642), and so is a list of references (T-1641).

**Not taken:** an atomic or a lock shared by the passes, which is slower than one thread for a small body and gives a list in no order;
and a fold with a function for each step, which says in two closures what the loop's body says.
