---
id: T-1636
title: A test with parameters is run with many values
milestone: none
status: open
kind: feature
area: testing
filed: 2027-01-01
---

**The owner approved it, 2027-01-01**, as sampled: a game has a `Player`, and a test calls what the game calls.

```dz
pub struct Player {
    pub hp:    u32 = 100
    pub armor: u32 = 0

    pub fn take_damage(&mut self, amount: u32) {
        hp -= amount - armor
    }
}

#[test]
fn damage(mut player: Player, amount: u32) {
    player.take_damage(amount)
}
```

Today this is `DZ0546`, "a test takes no arguments". It is to be run with many values of each parameter, and to fail as any test does, by stopping. With overflow an error (T-1640) the test above needs no check of its own:
`amount - armor` stops the program when `amount` is 0 and `armor` is 1.

Settled:

- A test with no parameters is as it is today.
- The values are made field by field for the program's own structs, and nothing is added to the struct for it: no trait, no attribute.
- The edges come first, 0, 1, the smallest and the biggest of each type, and then others. Random values alone missed the bug that the biggest value found (the programs the samples came from: `hp`, `armor` and `amount` each of 0, 1, 2, 99, 100 and
  the biggest is 216 runs, and `hp` above what it was before is only found with the biggest).
- The same values on every machine and in every run. `dz test --seed N` gives others.
- When one fails, smaller values are tried until none that is smaller fails, and those are printed as a program writes them: `player = Player{ hp: 0, armor: 1 }, amount = 0`.

## The questions, and what was settled

**The owner took the recommendations of 2 to 7, 2027-01-01** ("i think yes": unsure rather than firm). So each "Recommended" below is the rule to build, and if building shows one to be a bad idea, the work stops there and the owner is sent the program that shows it. **Question 1,
the list of types, was not put to the owner in full**: its recommended list is what is built, and the answer that says it is done names the list.

1. **Which types can be made?** Recommended: every integer and float type, `bool`, `char`, `String`, `&str`, `&[]T`, `List<T>`, `[N]T`, `T?`, tuples, enums, unions, and the structs whose fields can. A `&T` and a `&mut T` of one, which is lent to the test. Later, if
   asked for: `HashMap`, `HashSet`, `Deque`.
2. **What does a type that cannot be made get?** A `File`, a `Mutex`, an `Rc`, a function, a `^T`. Recommended: an error at the parameter, which names the field that is in the way: "`Save` cannot be made for a test: its `file` is a `File`".
3. **Private fields.** A test in the module of the struct sees them, as any code there does. Recommended: made where the test could write the struct's literal itself, and otherwise an error that says so. Filling what the test may not write would test states the
   program cannot be in.
4. **A struct with a constructor**, which may keep a rule between its fields: `Range(low, high)` with `low <= high`. Recommended: made by its constructor, with made arguments, since a program cannot make it otherwise (a struct that declares a constructor has no literal from
   outside). With several constructors, each in turn.
5. **Values that make no sense for the test**, an `armor` of 4294967295. Recommended: the test says `if player.armor > 1000 { return }`, and nothing new in the language. A run says how many of the values returned at once.
6. **How many values?** Recommended: every combination of the edges while that is fewer than 1,000, a sample of them above, then 1,000 others, and no longer than a second for one test.
7. **Floats.** Recommended: 0, 1, -1, the smallest, the biggest, and not a NaN nor an infinity unless asked for, which most game code does not expect.

| What | Where |
|---|---|
| the refusal of parameters, and what runs a test | `DZ0546` in `crates/dz_diag/src/codes.rs` and who uses it in `crates/dz_check/src`, `crates/dz/src` |
| the spec | §12.8's table, §17.3, §19 M14 |
