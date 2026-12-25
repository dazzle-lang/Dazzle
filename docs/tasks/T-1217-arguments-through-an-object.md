---
id: T-1217
title: An argument is converted whatever the call goes through
milestone: M12
status: done
kind: bug
area: codegen
filed: 2026-12-25
---

Seen while T-1216 was made. `s.go(&x)` on a trait object `s`, where `go` takes a `&Other` and `x` is a struct that
implements it, gave C that no compiler takes: the call through a table passed each argument as it was. So did every
argument whose conversion changes how it is held. A direct call, a bound and a `virtual` method converted each.

| Conversion | A function, a method, a bound, `T::f` | Trait object | `virtual` | Function value |
|---|---|---|---|---|
| `&X` to `&Other`, `&mut` and in a `T?`, an array or a slice too | yes | **bad C** | yes | yes |
| `&Derived` to `&Base`, to `^mut Base` | yes | **bad C** | yes | yes |
| an array, a literal, a `&mut []T` to `&[]T` | yes | **bad C** | yes | yes |
| a value to `T?`, `none` to one | yes | **bad C** | yes | yes |
| a plain function to a `view fn` | yes | **bad C** | yes | yes |
| `ImplicitAs`, `String` to `&str` with it | yes | yes | yes | **refused** |
| `&mut T` to `&T`, a closure to a `view fn`, a number's literal | yes | yes | yes | yes |

`(1, &x)` where a `(i32, &Other)` is wanted, a `&String` where a `(&str)?` is, a `&Feet` where a `&Metres` is and a
`&List<T>` where a `&[]T` is are refused by all of them alike.

**A trait's own name in its default bodies was the second half.** There `Self` was spelled as the trait, so `&Shape` in
`trait Shape` was `&Self`: `s.both(s)` passed an object where a body took an `A*`, and an object could be given to a
method taking `&Self`, which then read one type as another.

**Done** (2026-12-25):

- a call through an object's table converts each argument to the slot's parameter;
- `Self` in a trait's default body is `Ty::own_self`, which has one marking argument more than the trait. It converts to
  an object of the trait, and of one it requires; no object converts to it (`DZ0501`), and any `Self` may call what the
  required traits have, not `self` alone;
- a function value's arguments convert by `ImplicitAs`, as §7.2 says of every argument. The refusal said that it
  "converts on its own only where it is passed as an argument", of an argument.

The whole table was run with clang, GCC and MSVC, warnings asked for.

**Left:** a trait with a method that takes a `&Self` or gives a `Self` has no object: `&Shape` of one is `DZ0801`, a gap
the compiler reports as its own. The spec does not say what such a method is through an object.

## Where the code is

| What | Where |
|---|---|
| a call through an object's table | `crates/dz_c/src/lower/dyn_calls.rs`, `dyn_call` |
| `Self` in a default body | `crates/dz_hir/src/ty.rs`, `Ty::own_self`; `dz_check/src/instances.rs`, `self_type_of` |
| what converts to an object | `crates/dz_check/src/check/coerce.rs`, `base_convertible` |
| the implementer's copy says itself | `crates/dz_mono/src/lib.rs`, `impl_default` |
| a function value's arguments | `crates/dz_check/src/check/packs.rs`, `fn_value_args` |
