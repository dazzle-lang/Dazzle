---
id: T-0636
title: A `null` default argument for a Box or Rc parameter is emitted as C NULL
milestone: none
status: done
kind: bug
area: backend
---

Found growing the roguelike (T-0138, 2026-12-13). A parameter of type `Box<T>` whose
default is `null` checks clean, but a call that leaves it out passes C's `NULL`, a `void *`,
where the function takes the Box's struct, and the C compiler refuses it: a C error in
generated code, which invariant 7 says is always a compiler bug.

```dazzle
fn value(a: Box<i32> = null) -> i32 {
    let v = a or return 0
    return v
}

fn main() {
    println!("{} {}", value(), value(Box<i32>(7)))
}
```

```
error: incompatible type for argument 1 of 'boxdef__value'
note: expected 'std_Box_1_i32' but argument is of type 'void *'
```

The `null` written in the call it stands for, `value(null)`, is presumably fine, since
`null_of` makes a `Box` or an `Rc` a compound literal `{0}` from the type it is given: the
default's `null` seems to reach `null_of` with the null type itself, or another that is not
`Ty::Named`, rather than the parameter's, so it falls to the last arm, `NULL`. An `Rc<T> =
null` default is likely the same.

The roguelike works around it: `first` in `examples/roguelike/game/src/tactics.dz` takes
exactly two children, where one taking up to four, the last three `= null`, was meant.

**Fixed (2026-12-14).** A written `null` was lowered by `null_of` from its type, a `Box`'s
or an `Rc`'s struct zeroed; a default argument inlined at a call that leaves it out
(`default_arg`) wrote C's `NULL` whatever the type. It asks `null_of` too now.
`tests/run/null_defaults` holds a `Box`, an `Rc` and four children of which three default,
and the game's tactics `first` takes two to four children, the last two `= null`.

## Where the code is

| What | Where |
|---|---|
| A `null` lowered from its type | `ExprKind::Null` in `crates/dz_c/src/lower.rs`, in the body and in `default_arg`; `null_of` in `crates/dz_c/src/glue.rs` |
| A parameter's default, recorded | `param_default` in `crates/dz_check/src/build.rs` |
