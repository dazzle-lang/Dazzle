---
id: T-0529
title: A lent struct goes to the heap whole, though the lending call may grow only one of its lists
milestone: M19
status: open
kind: bug
area: threads
---

**Found on 2026-12-10**, looking into T-0521; the user asked for it to be fixed later. Needs
no input: the spec already says what is right.

Spec §22.12: "A caller puts what it gives there on the heap **where the function may grow
it, which its `kills` clause says**." Placement puts everything the lent local holds on the
heap instead. `dz placements` on this program:

```dz
struct World {
    pub units: List<Unit>
    pub names: List<String>
}

fn add_names(names: &mut List<String>) kills names@items {
    names.push(String::from("new"))
}

fn age(units: &mut List<Unit>) {
    for &mut u in units {
        u.hp -= 1
    }
}

fn frame(w: &mut World) kills w.names@items lends w {
    parallel {
        add_names(&mut w.names)
        age(&mut w.units)
    }
}

fn main() {
    let mut w = World{ units: List<Unit>(), names: List<String>() }   // both lists: heap
    frame(&mut w)
}
```

Both of `w`'s lists are "heap: lent to another thread". Only `names` may grow on another
thread; `units` is written in place and should stay in `main`'s region. The same world
lent where nothing grows stays in the region, correctly: a `parallel for` changing values
in `main`'s own body, or a call of `fn tick(w: &mut World) lends w` that kills nothing.

**What to change.** The ties walk records what is lent as whole locals
(`BodyAnalysis::lent: Vec<(LocalId, Span)>`, filled by `lend_to_thread`), and placement
sends every allocation site under a lent local to the heap (`escape_of_all`, the
"lent to another thread" arm). Record instead, for each lending call, the places its `kills`
clause binds in the caller, as the call's kills are bound (`signature.effects`), and for a
`parallel` block or `parallel for` in the body itself, what each call or pass may grow
(its own `kills`, as the §22.8 checks read it). Then a site goes to the heap only when the
place it is stored into is under one of those: `w.names`'s list, not `w.units`'s. What
`lends` keeps apart from other arguments (DZ0434) stays the whole parameter, as now.

A stored function type that says `kills w lends w` still sends all of `w`: that is what the
type says, and T-0521 is the question of whether it should say less.

**Tests.** `tests/run` or a placement test (`crates/dz_flow/tests/placement.rs`) with the
program above: `units` in the region, `names` on the heap; the program's output unchanged
under `tsan` (CI's rows), since a list grown on another thread must still never be in a
region.

## Where the code is

| What | Where |
|---|---|
| What is lent, as whole locals | `lend_to_thread`, `record_lends`, `BodyAnalysis::lent`, `crates/dz_flow/src/ties/body.rs` |
| Placement reading it | `cx.lent` in `place_body`, and `escape_of_all`, `crates/dz_flow/src/placement.rs` |
| The rule | spec §22.12, D-0119 |
