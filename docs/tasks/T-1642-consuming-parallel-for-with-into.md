---
id: T-1642
title: A consuming parallel for with into
milestone: none
status: open
kind: feature
area: concurrency
filed: 2027-01-01
---

`parallel for name in names into all { all.push(name) }` of an array the function owns is refused (DZ0801, `check/for_loop.rs`). The loop is written out as one around another (`check/parallel_into.rs`), and the inner one would take the elements out of an array that the outer one is lent. Found with T-0443.
