---
id: T-1636
title: A test with parameters is run with many values
milestone: none
status: done
kind: feature
area: testing
filed: 2027-01-01
---

**Done 2027-01-02** (r568, D-0290): `dz test` runs a test with parameters with many values of each, and prints the smallest that fails.

How: the project is analysed as it is, and then once more with text added at the end of each file that has such a test, which nobody's file holds: a function that makes a value of each type,
by a literal or a constructor, and a test with no parameters that calls the one written in a loop. So what makes a value is the program's own code to the compiler, private fields and all. A value is
made from whole numbers, 0 the simplest of each, which the program says before each run. Smaller values are smaller numbers, given to the program in another run of it, since a panic ends one.

What is only in a project that has such tests: a second analysis. A project without them is built as before, and `dz run` and `dz build` leave these out as they do every test.

What was found on the way: on Windows a pipe got what `eprintln!` writes only when the program ended (T-1655, done).

Not run on Linux or macOS here.

What follows is the task as it stood.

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
| which types are made, the error at a parameter, and the text that is added | `crates/dz_check/src/test_values.rs` |
| the numbers, the edges, and how each simple type is made of them and written | `crates/dz_check/src/test_values.dz` |
| the second analysis, and what is printed | `cmd_harness` in `crates/dz/src/main.rs` |
| the runs, and the search for smaller values | `crates/dz/src/test_values.rs` |
| which function is such a test | `check_test_attribute` in `crates/dz_check/src/collect.rs`, `TypeTable::value_tests` |
| the tests | `crates/dz/tests/harness.rs`; `tests/workspace/typeerrors/src/errors.dz` for what is refused |
| the spec | §17.3, §12.8's table |

**2027-01-02, from the full suite on a busy machine:** a run that had panicked and was slow to end was called "still running after 10 seconds". The ten seconds now count from when the run's values were said,
and not once it has panicked. The tests of `dz test` no longer depend on the machine's speed: with `DZ_TEST_PATIENT` set, every value is made, and not those of one second.
