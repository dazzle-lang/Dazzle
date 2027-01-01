---
id: D-0288
title: parallel(n) says how many threads may run one loop or block
status: decided
---

**The owner decided it, 2026-12-31** (T-0474). What was proposed first was a `DZ_WORKERS` variable for a whole run; the owner: "we may want to limit specific parallel operations to a certain number of threads, not the entire app".

- `parallel(n) for …` and `parallel(n) { … }`. `n` is any integer expression, worked out once before the operation starts, and counts the thread that started it. Less than 1 counts as 1.
- It changes how fast, never what the program gives.
- A nested `parallel` is not held to the outer number.
- Nothing for the whole program: no variable, and no call in `std`.
