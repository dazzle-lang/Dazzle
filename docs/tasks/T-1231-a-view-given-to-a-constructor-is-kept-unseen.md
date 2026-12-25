---
id: T-1231
title: A view a constructor keeps through its base or a `view T` field is followed by nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-25
---

**Critical.** Found while fixing T-1221. Each of these was accepted and read freed memory:

- `struct B : A<&str>`, or `: Name` with `Name` a `view struct`: a plain struct that is a view by its base, placed and returned as any value.
  So was a generic struct with a field that holds a view whatever its `T` is.
- `view struct B : A { pub B(l: String) : A(l.as_str()) {} }`: a view kept by the base's constructor needed no `into`, so the
  caller was told nothing, and one of memory the constructor's own parameter owns was kept past its end.
- `Kept<&str>(names[0].as_str())` with `struct Kept<view T> { value: T; pub Kept(value: T) { … } }`: a plain struct that is a view because
  its `T` is. Its constructor has no `into` to say, and the caller took the value to hold nothing.

**Done** (2026-12-25):

- A base that holds a view makes the struct one, so it must be a `view struct` (`DZ0517`), as with a field. A generic struct is held to it for what does
  not depend on its `T`.
- What the base's constructor keeps, by its `into`, is kept in this struct: it needs an `into` too, and may not be in memory that the parameter owns (`DZ0414`).
- What a constructor is given of a type that names a `view T` given a view, with no `into`, the value is in, all of it, since it may keep any.

Tests: `tests/errors/constructor_keeps_a_view.dz`; `typeerrors/`, `inherits a view`, and its pair in `typed/`. Twenty-eight shapes tried.

## Where the code is

| What | Where |
|---|---|
| a base stored as a view | `crates/dz_check/src/collect.rs`, `check_base_view`, `always_a_view` |
| what a constructor keeps | `crates/dz_flow/src/ties/body/regions.rs`, `base_init`, `kept_in_base`, `keep` |
| what its caller ties | `crates/dz_flow/src/ties/body/calls.rs`, `given_of_a_view_param` |
