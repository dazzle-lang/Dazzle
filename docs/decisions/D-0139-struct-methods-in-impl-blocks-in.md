---
id: D-0139
title: A struct's methods in impl blocks in other files of its module
status: decided
revised: r535 (D-0280)
---

**Revised since, by r535 (D-0280):** an enum has methods too, in `impl` blocks. The rest is the decision as it was made.

**Decided, 2026-11-30, by the user: spec §7.3, r180.** From
[T-0325](../tasks/T-0325-large-type-methods-cannot-be-written.md), row 9 of T-0308: the
roguelike's `World` has rules that fill five files, and with every method written in the
struct's body they became free functions taking `world: &mut World`.

**Decided**, each point the user's answer to the question asked:

- **Where: any file of the module that declares the struct.** `impl World { … }` in another
  module is `DZ0320`. Another module adds methods to a type through a trait, as it can
  already: the user's words, "same module. We can extend with a trait though". So a type is
  still read in one module, and its privacy means what it said.
- **What a method there sees: everything a method in the body sees.** Private fields bare,
  the other methods, `self`: it is the type's own method, written elsewhere. Its names are
  resolved through its own file's imports.
- **What a block holds: plain methods and associated functions.** Fields, ties,
  constructors, constants, associated types, and `virtual` and `override` methods stay in
  the body (`DZ0322`), since they shape what the type is and how it is laid out.
- **Spelling: `impl World { … }`**, as `impl Trait for World` with the trait left out. A
  generic struct's block repeats its parameters by the same names and in the same order,
  `impl<T> Grid<T> { … }`, with no bounds of its own: the struct's hold (`DZ0323`).

**Also, not asked:** only a struct's methods are written this way; a union's stay in its body
(`DZ0321`). (This said "and an enum's" until T-1372: an enum's body has never held a method,
§7.4 and §20, and a trait gives it one.) A struct may have any number of blocks, in any files of its
module. A method declared twice, in the body and a block or in two blocks, is `DZ0537` as
before.

**Not chosen.** Methods anywhere that can name the type (extension methods, as Swift, Kotlin
and C# have): a dependency's types would grow methods its author never saw, and a type would
be read in no one place. A file's methods seeing only what that file could see anyway: the
methods are the type's own, and the free functions they replace already had to make fields
`pub(module)` for no reason but this.
