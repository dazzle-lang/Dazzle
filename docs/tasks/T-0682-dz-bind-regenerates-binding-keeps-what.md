---
id: T-0682
title: "dz bind regenerates a binding: keeps what a person wrote, adds what is new, marks what changed"
milestone: M7b
status: done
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

## Done (2026-12-15)

`dz bind` on a binding that exists reads it instead of refusing. Each generated function's
doc comment now ends with the declaration it was written from, ``The library's `add`:
`int add(int a, int b)`.`` (`c_signature`), which the review reads and a second run
compares; there is no side file. `read_have` collects, from every `.dz` file of the
binding, the C functions it calls (a doc comment of that form above a `fn`, in an `impl` or
not) and every name it declares or exports; `generate` then skips those, so what is left is
what is new, written to `src/added.dz` (appended to if one is there) with its types and
constants, and its exports added to the manifest's list. `again` marks a function whose
declaration changed with `#[review("the library changed …: it was …, it is now …")]`,
rewriting its doc comment to the new declaration, and one the header no longer has with
`#[review("the library no longer has …")]`; a function already under review gets the text
put in front of its own. A marked function's body still calls the old declaration, so the
binding itself does not check until it is fixed, which is what a library upgrade should do
to it.

`a_binding_follows_its_header` reviews one function (a rename), then changes the header (one
added, one changed, one gone, a new struct) and checks each case; the first draft's test
checks a second run on the same header changes nothing. Run over the reviewed raylib binding
(`Image` and the rest moved into methods), it adds and marks nothing and leaves every file
as it was. raylib's binding was regenerated so its doc comments carry the declarations.

## Where the code is

| What | Where |
|---|---|
| the generator; a binding that exists | `crates/dz/src/bind.rs`: `read_have`, `again`, `c_signature` |
| the tests | `a_binding_is_generated_from_a_header`, `a_binding_follows_its_header`, `crates/dz/tests/run.rs` |
