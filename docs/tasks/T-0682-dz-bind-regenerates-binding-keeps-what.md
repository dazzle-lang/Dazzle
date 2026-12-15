---
id: T-0682
title: "dz bind regenerates a binding: keeps what a person wrote, adds what is new, marks what changed"
milestone: M7b
status: open
kind: feature
area: interop
---

Part 5 of T-0679, D-0173's last point: regeneration never overwrites a person's work. Today
`dz bind` refuses when the binding's `src/` is there ("has a binding already"), which keeps
the work but gives a reviewed binding no way to follow a new version of its library.

What it should do on a binding that exists:

- **A function the binding has is kept as it is**, reviewed or not, found by the C name its
  doc comment ends with (`/// The library's `DrawText`.`), which every generated function
  carries: the Dazzle name may have been changed by the review.
- **A function the header has and the binding does not is added**, plain or under
  `#[review]` by the same rule as a first draft, in a file of its own
  (`src/new_in_<version>.dz` or similar), so the review sees what is new in one place.
- **A function whose C signature changed** keeps the person's version, and gets a
  `#[review("the library changed its signature: was …, is now …")]`, so the binding does not
  compile in a program that calls it until it is looked at.
- **A function the header no longer has** is marked the same way, since calling it would not
  link.
- The manifest's `export` list is extended with new types and constants; nothing is removed
  from it without a person's say.

A test generates a binding from a small header, edits one function as a review would,
changes the header (one function added, one changed, one removed), runs `dz bind` again,
and checks each of the four cases.

## Where the code is

| What | Where |
|---|---|
| the generator, and the refusal to overwrite | `crates/dz/src/bind.rs`, `bind()` |
| the test of a first draft | `a_binding_is_generated_from_a_header`, `crates/dz/tests/run.rs` |
