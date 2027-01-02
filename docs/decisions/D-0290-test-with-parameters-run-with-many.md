---
id: D-0290
title: A test with parameters is run with many values of each
status: decided
---

**The owner approved it, 2027-01-01** (T-1636), as it was sampled: a game has a `Player`, and a test calls what the game calls.

```dz
#[test]
fn damage(mut player: Player, amount: u32) {
    player.take_damage(amount)
}
```

Settled by the owner:

- The values are made field by field for the program's own structs, and nothing is added to the struct for it: no trait, no attribute.
- The edges come first, and then others. The same values on every machine and in every run; `dz test --seed N` gives others.
- When one fails, smaller values are tried until none that is smaller fails, and those are printed as a program writes them.
- **Taken as recommended** ("i think yes", unsure rather than firm): a type that cannot be made is an error at the parameter, which names the field in the way; a struct is made as the test could
  write it, so its private fields are left to their defaults; one with a constructor is made by it; values that make no sense are for the test to leave with `return`, which the run counts; the
  combinations of the edges while they are under 1,000, a sample of them above, then 1,000 others, and a second at most; and no NaN nor infinity.

**The list of types was not put to the owner in full.** It is the recommended one: every integer and float type, `bool`, `char`, `String`, `&str`, `&[]T`, `List<T>`, `[N]T`, `T?`, tuples, enums,
unions, and the structs whose fields can be made, each by value or lent as `&T` or `&mut T`. Not `HashMap`, `HashSet` or `Deque`.

**Chosen while building it**, each the plainest:

- A constructor that stops on what it was given fails the test, with what it was given and a word on what to do: take the constructor's arguments in the test, and return where they are wrong. Its
  `assert` is not taken for a rule of which values there are, since a sum that overflows in it stops in the same way, and is a bug to hear of.
- A struct of `std`'s is made only where all its fields are public, `Vec2`: the others are handles and collections, whose literal says nothing.
- A `#[flags]` enum is any combination of its variants. An array is of 4,096 elements at most, and a list of 20, lists within lists of three deep.
- One run that takes more than ten seconds and has not panicked is stopped and fails, with its values: else a loop that the biggest number makes endless would stop `dz test`.
- Smaller values are looked for during ten seconds at most.
- A `#[bench]` still takes nothing: what it is timed on is for it to say.

**Not taken:** a generator in the parameter list, an attribute with ranges, and a trait to implement: the test would be longer than what it tests, and the owner wanted it small.
