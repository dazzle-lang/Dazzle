---
id: T-1485
title: What an `impl Clone` starts from where a field's type has no default
milestone: M22
status: open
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

## Where the code is

| What | Where |
|---|---|
| the rule for a constructor | `DZ0590` in `crates/dz_check/src/check/function.rs` |
| the first assignment | `ctor_first` in `crates/dz_c/src/lower/calls.rs` |
