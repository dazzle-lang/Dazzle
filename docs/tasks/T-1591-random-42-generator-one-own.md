---
id: T-1591
title: "`Rng(42)`: a random generator of one's own"
milestone: M12
status: done
kind: feature
area: stdlib
filed: 2026-12-30
---

Asked for by the user, 2026-12-30: "I may want to instantiate a custom random" (D-0283). `Random` is one generator per thread, called through its type. A game wants more than one: a level made from its number must come out
the same whatever the enemies drew in between, and a replay the same on every machine.

```dz sketch
let mut rng = Rng(42)
let die = rng.range(1, 7)
```

`Random::range(1, 7)` stays, the thread's own.

**Settled by the user, 2026-12-31: a type of its own.** `Random(42)` would have needed a type to have a method and a function of one name, `rng.range` and `Random::range`,
which Dazzle refuses (DZ0537). The other way was to allow that everywhere, for every type. `Rng` changes nothing in the language.

It gives the numbers `Random::seed` with the same seed does, which `tests/run/random` holds them to.

## Where the code is

| What | Where |
|---|---|
| `Random` | `crates/dz_project/src/std/random/random.dz` |
| `Rng` | `crates/dz_project/src/std/random/rng.dz` |
