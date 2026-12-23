---
id: T-0926
title: A struct with a list of its own optional does not compile in C
milestone: M10
status: done
kind: bug
area: codegen
---

What is wrong or missing, why it matters, and where in the code it lives.

Done 2026-12-23. `struct Node { kids: List<Node?> }` was a C error, "field has incomplete type": what a
pointer points at needs only a declaration, and only a named struct was given one, so the list's element,
an optional, was defined first, with a `Node` in it not yet defined. The same with a tuple or an array of
itself. `is_a_c_struct` (`crates/dz_c/src/types.rs`) now says it of each. Found while testing T-0837.

Test: `tests/run/recursive_types`, on TCC, clang, gcc and cl.
