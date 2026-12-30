---
id: T-1593
title: "A number `on start` gives back is not the exit code, and nothing says so"
milestone: M12
status: open
kind: feature
area: checker
filed: 2026-12-30
---

What `on start` gives back is the program's state (spec §3.1, D-0282). A program written as `main` is in C, with no `on tick`, builds with no word said and always ends with 0:

```dz sketch
on start() -> i32 {
    return 3
}
```

Met 2026-12-30 in a test of our own (T-1590), whose checks of its exit code passed whatever it did. `Process::exit(3)` is what gives a code.

Proposed, the owner's to decide: a warning where `on start` gives back a number and there is no `on tick`, which says to write `Process::exit(code)`. A state that nothing uses is otherwise harmless, and one with a `drop` has a use.

## Where the code is

| What | Where |
|---|---|
| the rules of the two events | `crates/dz_check/src/check/events.rs` |
