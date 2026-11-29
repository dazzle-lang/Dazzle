---
id: T-0286
title: A system cannot grow a list inside a component its query is walking
milestone: M19
status: open
kind: feature
area: checker
---

`for &mut t, &a in query { t.points.push(x) }` is refused (DZ0413, "the loop goes on over memory
its body killed"): a query hands out items tied to itself, so growing an element's own list ends
the query. A system that takes `&mut List<Trail>` directly can. Found attacking placement on
2026-11-28.
