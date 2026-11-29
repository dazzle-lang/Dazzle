---
id: T-0293
title: An optional of a type that owns memory was taken for plain data
milestone: none
status: done
kind: bug
area: checker
---

Found 2026-11-29 as a struct holding `Box<i64>?` that the C++ compiler rejected. It was neither
about `Box` nor about `Nullable`: `TypeTable::needs_drop` and `trivially_copyable` had no case
for `T?`, so both answered for a `String?` as for an `i32`. In safe code:

- a `List<String?>` on the heap never dropped its elements;
- `extend` and `insert_slice` copied them byte by byte, and two lists freed one text;
- any struct with such a field failed with `DZ0803`.

In 0.1 and 0.2 as well. Fixed with both cases, held by `tests/run/optional_owned`.
