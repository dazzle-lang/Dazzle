---
id: T-1638
title: dz query does not find a name written with its dependency's
milestone: none
status: open
kind: bug
area: cli
filed: 2027-01-01
---

`rl` is what the manifest calls raylib's binding, and what the program writes: `rl::set_trace_log_level(.WARNING)`. Asked in that program:

```
> dz query references rl::set_trace_log_level
error: nothing in this project is called `rl::set_trace_log_level`
> dz query references rl
error: nothing in this project is called `rl`
> dz query references begin_drawing
src/main.dz:25:25  in window::on tick
```

So a name is found alone, and by its module's own name (`raylib::core::Window`), and not as the program that is asked about writes it. The name a manifest gives a dependency is to be read as one, alone too: `dz query rl` says what it is, and `dz query references rl` where it is
used. `dz rename` takes the same targets.

| What | Where |
|---|---|
| what a target names | `crates/dz/src/query.rs` |
| a dependency's name in the program | `crates/dz_project/src/dependencies.rs`, `alias` |
