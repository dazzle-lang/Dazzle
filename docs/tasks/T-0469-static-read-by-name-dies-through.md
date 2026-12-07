---
id: T-0469
title: A static read by name dies through a parameter that points into it
milestone: M12
status: done
kind: bug
area: ownership
---

A use of freed memory in safe code, which the checker accepts. Found writing the soundness
argument for ties (T-0468, `docs/soundness-ties.md`, section 6).

```dz
pub struct Scores {
    pub list: List<i32> = List<i32>()
}

static SCORES: Scores = Scores{}

#[main_thread]
fn grow_and_read(xs: &mut List<i32>) kills xs@items {
    let first = &SCORES.list[0]
    for i in 0..100000 {
        xs.push(i)
    }
    println!("{}", first)       // reads the array `xs.push` freed
}

#[main_thread]
fn main() {
    SCORES.list.push(5)
    grow_and_read(&mut SCORES.list)
}
```

`dz check` says nothing, and `dz run` prints `15892688` where the program meant `5`.

**Why.** A body is checked once, for every caller, with its roots taken as separate places:
its parameters and the statics it names. D-0094 point 1 keeps the parameters apart at the
call: memory the callee's clause kills may be reached through the argument the clause names
it by, and no other (DZ0420). It compares arguments only with each other. A static the
callee reads by name is a root of the callee too, and nothing at the call keeps an argument
from pointing into it, so inside `grow_and_read` the kill of `xs@items` leaves `first`
alive though both are `SCORES.list@items`.

A second shape was accepted too, the other way round: a callee that kills
`SCORES.list@items` by name and reads its parameter `xs: &List<i32>`, given `&SCORES.list`.
The call kills memory under `SCORES.list`, and the argument points at `SCORES.list` itself,
which a kill strictly inside does not end, so the caller saw nothing; inside, `xs` and
`SCORES` were apart. (Given `&SCORES.list[0]`, an element, the caller's own view was ended,
and that was `DZ0413`.)

**What was done** (2026-12-07). Each shape is closed where its facts are, and no signature
changes; this is D-0094's "a static is checked as a parameter is", not a new rule.

- **A static the clause kills by name names that kill**, at the call, as a parameter does:
  an argument reaching what it loses is `DZ0420`, "this call kills `SCORES.list@items`
  through `SCORES`, and `xs` reaches it".
- **A kill through a `&mut` parameter ends the body's views into any static that may hold a
  value of the parameter's type**, as a kill of that static whole with the same reach
  would. No signature says which statics a body reads, so the caller cannot keep them
  apart, and the body assumes the worst of the types that could meet. A static that cannot
  hold the parameter's type keeps its views. The `DZ0413` says why: "a caller may give `xs`
  memory of `SCORES`…".

Of the three ways the task first listed, this is the first, plus the caller-side half,
which needs no summary because the clause already names the static. Tests:
`tests/errors/static_read_by_name_killed_through_a_parameter.dz` (DZ0413),
`tests/errors/static_killed_by_name_beside_an_argument.dz` (DZ0420), and `add_name` in
`tests/flow/clean.dz`, a static of `List<i32>`s viewed beside a push through a
`List<String>` parameter, which stays accepted. `#[thread_local]` statics are statics here
too.

## Where the code is

| What | Where |
|---|---|
| The one-argument rule at a call (DZ0420) | `crates/dz_flow/src/ties/body.rs`, `AliasedKill`, found where calls are walked; `Analysis::lent_apart` is the same check for `lends` (§22.12) |
| Kills through a parameter, and how they end views | `crates/dz_flow/src/ties/body.rs`, `Origin::ended_by`, `Reach` |
| Paths and the aliasing test between places | `crates/dz_flow/src/ties.rs`, `Place`, `Step::may_alias` |
| Statics in clauses (D-0094 point 7) | `tests/flow/static_kills.dz` |
| The static's kill at a call, and a kill through a parameter ending static views | `crates/dz_flow/src/ties/body.rs`: the `naming` check before `AliasedKill`, `Analysis::statics_a_parameter_may_be`, `may_hold` |
| The `DZ0413` help for it | `crates/dz_flow/src/ties/report.rs`, the `static_of(u.tie.local)` arm |
