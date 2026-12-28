---
id: T-1485
title: What an `impl Clone` starts from where a field's type has no default
milestone: M22
status: done
kind: bug
area: language
filed: 2026-12-27
---

Found 2026-12-27 beside T-1484. For the owner to decide.

```dz
struct Window {
    pub handle: Handle                       // `Handle` has no default, and a `drop`

    pub Window(id: i32) { handle = Handle(id) }
}

impl Clone for Window {
    fn clone(&mut self, other: &Self) {
        handle = Handle(other.handle.id)     // drops a `Handle` of zeros that no one made
    }
}
```

§6.2 says a `clone` "always runs on a value at its defaults, so an early `return` out of it leaves a valid empty value". `Handle`
has no default, so there is no such value: the field is all zeros, its `drop` runs on them at the assignment, and again at the
end of the copy's life if `clone` returns early.

**Recommended:** the rule a constructor has. A `clone` assigns, at its top level and before any `return`, each field whose type
has no default, `DZ0590` if it does not, and that first assignment builds the field. It refuses a program that is accepted now,
so it is a change of the language. The other way, no refusal and only the first assignment changed as T-1484 does, leaves the
early `return` as it is.

**Done 2026-12-28**, as recommended (D-0276, r524). `tests/errors/clone_gives_a_field_no_value.dz` has the three ways to be refused, all accepted
before, and `tests/run/clone_without_defaults` prints each `drop`: `closed 0`, of a handle that no one made, is gone. A `clone` calls no
constructor of its base, so it gives the base's fields too.

## Where the code is

| What | Where |
|---|---|
| the rule for both | `builder` and `fields_to_give` in `crates/dz_check/src/check/function.rs` |
| the rule for a constructor | `DZ0590` in `crates/dz_check/src/check/function.rs` |
| the first assignment | `ctor_first` in `crates/dz_c/src/lower/calls.rs` |
