---
id: T-0313
title: A local list of views
milestone: none
status: open
kind: design
area: language
---

A proposal from the review of 2026-11-29, for the user to decide. Not urgent.

**What it is.** A view lives only where a reference does (D-0093), so `List<&str>` is
refused (`DZ0517`). The first program written in the review split a line into words and
wanted them in a list to index; the roguelike's save reader walks its iterators by hand
for the same reason.

```dz
let mut parts = List<&str>()          // DZ0517 today
for part in line.split(" ") {
    parts.push(part)
}
switch parts[0] { … }
```

A fixed array, a tuple and an optional of views are already views themselves: they live in
a local, and a kill of what any part views ends the whole value (T-0275). The proposal is
the same rule for a growable list, and nothing more: a list of views is a view. It could
not be put in a field, returned past the text it views, or stored in another container.

**Why it matters.** Parsing is where every program meets this rule, in its first hour.
What the rule protects, no lifetime on any struct, is untouched by a list that never leaves
its scope.

**Why it is this way.** `List<T>`'s parameter is a plain `T`, which is never a view, so its
body is checked once with no view in it (D-0093, point 8). Whether a list can take a `view
T` was not looked into.

**What it would take.** A language change: a `D-NNNN`, a §21 row. The choices:

- **A. A second list in `std`**, `view struct Views<view T>`, with `push`, `len`, indexing
  and a `for`. No change to `List`. Whether a view struct may own the memory of its array
  and drop it needs checking against §6.7's rule for a view struct with a `drop`.
- **B. `List<view T>`**: one list, its body checked as if `T` were a view. Every method of
  `List` must then pass a `T` only to `view` parameters, which may refuse some of them.
- **C. No change**, and `std` hands back places instead: a `split` that gives byte ranges,
  kept in a `List<Range>` and cut from the text when a piece is wanted. No language change.

The review's lean: try A on the two programs above; fall back to C. It needs a prototype
before a decision, since nobody has checked that A can be written.
