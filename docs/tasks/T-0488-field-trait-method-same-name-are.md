---
id: T-0488
title: A field and a trait method of the same name are not refused
milestone: M22
status: open
kind: bug
area: check
---

Spec §7.3 (r122, `DZ0585`): a field and a method may not share a name. The checker refuses
a struct with a field `shape` and a method `shape` declared in the struct or its `impl`
blocks, but not when the method comes from a trait's `impl`:

    trait SortOrder<T> {
        fn before(&self, a: &T, b: &T) -> bool
    }
    struct ByFunction<view T> {
        pub before: view fn(&T, &T) -> bool
    }
    impl<view T> SortOrder<T> for ByFunction<T> {
        fn before(&self, a: &T, b: &T) -> bool {
            return (self.before)(a, b)    // calls the method, not the field
        }
    }

This was accepted, and `(self.before)(a, b)` called the method itself, recursing until the
stack overflowed (found writing T-0486's `ByFunction`). It must be `DZ0585` at the trait
method, as for any method.

To do:

- Extend the `DZ0585` check to a trait impl's methods on a struct (and on its bases, as
  for inherited fields), at the impl's method.
- A case in `tests/errors/` (or `typeerrors/`) with this program, expecting `DZ0585`, and
  check that nothing in `std` or `examples/` trips it.

## Where the code is

| What | Where |
|---|---|
| The rule | `docs/spec/07-declarations.md` §7.3; changelog r122 |
| The check | `crates/dz_check/src/` (search `FIELD_METHOD_SAME_NAME`, `DZ0585`) |
