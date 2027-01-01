---
id: T-1645
title: on tick has to write lends state to hand its state to another thread, and need not write kills
milestone: none
status: open
kind: feature
area: language
filed: 2027-01-01
---

```dz
on tick(app: &mut App) -> Flow lends app {
    draw(&mut app.world)        // which has a `parallel` block
    return .Continue
}
```

Without `lends app` it is refused (DZ0425, spec §22.12), while what an event's handler ends of its state nobody writes (§3.1): it may
end all of it. `examples/roguelike` has one. The clause is not idle, though: what reads it puts the state where another thread may
grow it. So leaving it out needs the placement of the state to know what the handler does, which no signature says, or every program's
state to be placed as if it were lent, which is slower for most. A question for the user, with what it costs: whether to infer it.

| Where the code is | |
|---|---|
| The clause asked for | `crates/dz_flow/src/ties/report.rs`, DZ0425; `crates/dz_flow/src/steps/ties/together.rs`, `lends_as_said` |
| What a handler ends, unwritten | `crates/dz_check/src/signatures.rs`, `entry_point` |
