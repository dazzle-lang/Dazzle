---
id: T-1241
title: A hook read from a C global and put back asks for `same_thread`
milestone: M22
status: open
kind: feature
area: interop
filed: 2026-12-25
---

Saving a C library's hook and restoring it is refused (`DZ0594`), though it gives C nothing but what C had:

```dz
let old = c::g_tick
c::g_tick = mine
c::g_tick = old     // DZ0594
```

A hook reads as a `#[main_thread]` function, since C may have been given one, and putting such a function into a global asks for
the recipe's word (D-0260). The rule is right as it stands: the checker does not know that `old` came from the same global.

**The way round it**: `same_thread = ["g_tick"]` in the recipe, which says the library calls the hook on the thread that set it up.
Then all three lines are accepted.

**To build**, if it is wanted: a value read from a hook and not changed may go back to the same hook without `same_thread`. It is
C's own function, so storing it gives C nothing new; it is another hook's, or another library's, that may be called elsewhere.

## Where the code is

| What | Where |
|---|---|
| the check of a function given to C | `crates/dz_check/src/check/`, where `DZ0594` is reported (T-1195) |
