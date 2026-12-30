---
id: T-1591
title: "`Random(42)`: a generator of one's own"
milestone: M12
status: open
kind: feature
area: stdlib
filed: 2026-12-30
---

Asked for by the user, 2026-12-30: "I may want to instantiate a custom random" (D-0283). `Random` is one generator per thread, called through its type. A game wants more than one: a level made from its number must come out
the same whatever the enemies drew in between, and a replay the same on every machine.

```dz sketch
let mut rng = Random(42)
let die = rng.range(1, 7)
```

`Random::range(1, 7)` stays, the thread's own. **To settle first:** a type may have a method and a function of one name, `rng.range` and `Random::range`, or it may not, and then one of them needs another name.

## Where the code is

| What | Where |
|---|---|
| `Random` | `crates/dz_project/src/std/random/random.dz` |
