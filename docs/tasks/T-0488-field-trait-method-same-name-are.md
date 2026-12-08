---
id: T-0488
title: A field and a trait method of the same name are not refused
milestone: M22
status: done
kind: bug
area: check
---

Spec §7.3 (r122, `DZ0585`): a field and a method may not share a name. The checker refused
a struct with a field `shape` and a method `shape` declared in the struct or its `impl`
blocks, but not when the method came from a trait's `impl`:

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
stack overflowed (found writing T-0486's `ByFunction`).

Done: `check_impl` refuses, with `DZ0585` at the method's name, every method a trait's
`impl` writes for a struct whose fields, its own or inherited from its bases, include one of
that name. A trait's default method the `impl` does not write is not checked: it is the
trait's, written where the struct's fields are not in scope, and a struct with a field
`count` may still implement a trait whose defaults include a `count`. Nothing in `std` or
`examples/` tripped it. `a_trait_method_may_not_share_a_fields_name` in
`crates/dz_check/tests/check.rs` holds it: a field of the struct, one inherited, and a field
of another name, which is accepted.

## Where the code is

| What | Where |
|---|---|
| The rule | `docs/spec/07-declarations.md` §7.3; changelog r122 |
| The check for a struct's own methods | `crates/dz_check/src/lib.rs` (`field_method_clash`, its callers in the struct's members and `flatten_bases`) |
| The check for a trait's | `crates/dz_check/src/check.rs` (`check_impl`) |
| The test | `crates/dz_check/tests/check.rs` (`a_trait_method_may_not_share_a_fields_name`) |
