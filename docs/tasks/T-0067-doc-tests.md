---
id: T-0067
title: The examples in the documents dz ships are valid Dazzle
milestone: M20
status: done
kind: feature
area: llm-tooling
---

**Done, 2026-12-06**, as a check in the compiler's own suite, not as a feature of `dz test`
(the user's call that day: a program's documentation comments are its own business, and few
languages compile them). What `dz` ships, an agent copies without a second look, so every
` ```dz ` block in it is held to the compiler:

- the primer's, by `crates/dz/tests/primer.rs` (T-0064): whole programs, checked and
  formatted;
- the agent's guide's, the specification's and `std`'s `///` comments', by
  `crates/dz/tests/doc_examples.rs`: a program checks unless it names a library (`rl::`) or
  elides something with `…`; anything else parses, as declarations or as statements;
  ` ```dz error=DZ0401 ` must be refused with that code; ` ```dz sketch ` is notation (a
  table of type spellings, a desugaring, two columns side by side) and is not checked.

It found three examples that were wrong, and fixed them: §9.1's `return ^p` for a
reference (`&p`, which converts to `^Player`), §7.6's `struct TraitPtr` with its fields
separated by a comma, and §7.6's `Allocator` impl, whose signatures were older than `std`'s.

Two blocks are marked `sketch` because they show what the compiler does not accept, and
which is right is a question for the user, T-0433: §9.5's `or { ignore; return }`
(`ignore` as a statement is `[PROPOSED]`) and §15.2's `own rl::Texture2D` (`own` is only
ever written on a pointer, §6.3).

## Where the code is

| What | Where |
|---|---|
| The check | `crates/dz/tests/doc_examples.rs` |
| The primer's | `crates/dz/tests/primer.rs` |
| Where the guide's raylib program must match the example | `crates/dz/tests/doc.rs` |
