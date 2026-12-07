---
id: T-0469
title: A static read by name dies through a parameter that points into it
milestone: M12
status: open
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

The other way round is caught: a callee that kills `SCORES.list@items` by name, given
`&SCORES.list[0]`, is `DZ0413` at the call, since its clause names the static.

**What a fix has to choose** (a design question, the user's call; D-0094 is where it was
settled):

1. **Kill through a parameter ends a static's views of its type, inside the body.** In
   `grow_and_read`, `xs.push` kills `xs@items`, and `xs` may be any `List<i32>` a static
   holds, so it ends `first`. Local to the body and no signature changes; refuses bodies
   that view a static while killing through a parameter of a type the static holds,
   which a caller could never make alias.
2. **A caller may not lend a static's memory as `&mut` to a function that kills through
   that parameter and names the static** — but a signature does not say which statics a
   body reads, only which it kills, so this needs a new summary (or `#[main_thread]`
   functions' statics read listed), against "a signature tells everything a call does".
3. **Lending a static's memory to a killing parameter is refused outright**, as a
   static's `&mut` must be: simplest, and refuses `grow(&mut SCORES.list)`, which
   `tests/flow/static_kills.dz` treats as fine with a clause.

Option 1 is the narrowest change that closes it without touching any signature. Whichever
is chosen, add the program above to `tests/errors/` with its code, the aliasing matrix row
for a static (`crates/dz_driver/tests/aliasing.rs` has none), and a `typed/` case of a
static viewed beside a kill through an unrelated parameter type.

The same reasoning applies to `#[thread_local]` statics, which are roots in the same way.

## Where the code is

| What | Where |
|---|---|
| The one-argument rule at a call (DZ0420) | `crates/dz_flow/src/ties/body.rs`, `AliasedKill`, found where calls are walked; `Analysis::lent_apart` is the same check for `lends` (§22.12) |
| Kills through a parameter, and how they end views | `crates/dz_flow/src/ties/body.rs`, `Origin::ended_by`, `Reach` |
| Paths and the aliasing test between places | `crates/dz_flow/src/ties.rs`, `Place`, `Step::may_alias` |
| Statics in clauses (D-0094 point 7) | `tests/flow/static_kills.dz` |
