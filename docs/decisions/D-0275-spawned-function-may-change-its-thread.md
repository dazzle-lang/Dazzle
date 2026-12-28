---
id: D-0275
title: A spawned function may change its thread's own statics
status: decided
---

**Yes, what its own `#[thread_local]` statics own** (the user's call, 2026-12-28). A thread's static is built for it and dropped with it, so
nothing outside the thread can refer to what the function ends, and nothing called it in that thread that could. It is one more entry
point, beside `main`, a `#[test]` and a `#[bench]`, for those kills alone: a plain static is every thread's, and `DZ0592` or
`unsafe`. The rule is of `std`'s `spawn`; another function that takes one is held to its parameter's type. (§6.7, §22.11)

Rejected: a clause written in `spawn`'s own type, which cannot name statics that it does not see.
