---
id: D-0287
title: A tuple has == and a hash where its parts have
status: decided
---

**The owner decided it, 2027-01-01** (T-1620), so that a place on a grid, `(x, y)`, can be a map's key. Changes spec §11.2, which said that a tuple has no `==`.

- `==` and `!=` of two tuples of one type ask each part in order, up to the first that differs, as an array's elements are (D-0230). A part with no `==` is `DZ0531`.
- A tuple is `Eq` where each part is, and `Hash` where each is.
- It has no order, `<`.
- **Not asked, so as it was**: a slice has no `==`, an array is not `Eq` for a bound and so no map's key, and neither is an optional.
