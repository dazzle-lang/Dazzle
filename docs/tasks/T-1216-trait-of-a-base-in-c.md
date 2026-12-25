---
id: T-1216
title: A trait inherited from a base gives C that GCC 14 refuses
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-24
---

Found in the review of T-1200 to T-1215, 2026-12-25, and older than them. `impl Shape for A`, `struct B : A`, and
`let s: &Shape = &b`: the table's function for a `B` was `return A__Shape__area((B*)self);`. A `B*` where an `A*` is
taken is a warning in clang and MSVC (C4133) and an error in GCC 14 (`-Wincompatible-pointer-types`), so valid code did not
build there. It ran right where it built, since a base's fields begin its derived struct.

Every place that calls an implementation a type inherits was looked at, and three had it:

- the table of a trait object, for `&Shape`, `&mut Shape`, `^mut Shape` and `(&Shape)?`;
- `for` and `parallel for` over an iterator whose base has the `Iterate`. A part of a `parallel for` is what `part` gives,
  the base, and was declared as the derived struct, which no C compiler takes;
- the right of `==` and `<`, where it is a reference already: `xs[0] == xs[1]` in a `List`, and `a == b` of two `&T`;
  or a value made there, `a == Named{…}`, which no C compiler took.

**Done** (2026-12-25). `Gen::implementer` gives the type an implementation is written for, and each passes a pointer to
that. `coerce` goes on converting after it has read one reference of two, and lends a derived value as its base. The C
of 368 other programs, the run tests, the examples and the bench suite, is what it was.

**A base is always at offset 0 here**, so the cast is the right address. A Dazzle struct's fields are its base's and then
its own, the table of a `virtual` struct is at the same place in every struct of its chain, and a struct with an owner
arena has no base and no derived struct (§7.3). `Allocator`, whose table is a hidden first field, is `std`'s alone, and
nothing derives from what implements it (`DZ0587`). A C++ class's second base is elsewhere in it, but a Dazzle struct
does not inherit a C++ class (`DZ0541`), and a C++ class does not have the traits a program implements for its base.

`what_the_corpus_sends_out_of_a_region_is_pinned` gains one line, of T-1202's test `trait_lent`: its `Box<Derived>` is
kept as a `Box<Base>`, which is always on the heap. No line it had moved.

**Seen and left**, each older and not of a base: an argument given where a trait's method takes a `&Other`, a trait's
object, is not converted when the call is through a `&Shape`; and a `&Shape` written in `trait Shape` itself is read as
`&Self` in a default body. Both give C that no compiler takes.

## Where the code is

| What | Where |
|---|---|
| the type an implementation is for, and a trait object's table | `crates/dz_c/src/dyns.rs`, `implementer`, `vtable` |
| an iterator's functions | `crates/dz_c/src/glue.rs`, `iterate_fns`, `parallel_iterate_fns` |
| the loops | `crates/dz_c/src/lower/loops.rs`, `crates/dz_c/src/lower/parallel.rs` |
| a reference to a derived struct where the base's is wanted | `crates/dz_c/src/lower/coerce.rs`, `coerce` |
