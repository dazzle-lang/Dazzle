---
id: T-1367
title: a closure's locals and the function's are taken for each other
milestone: M22
status: done
kind: bug
area: checker
---

Found with T-0888, as a panic of the compiler (`index out of bounds`, `dz_check/src/build.rs`):

```dz
let a = 1
let b = 2
let c = 3
let d = 4
let f = fn() -> i32 {
    let r = &d
    return r
}
```

A closure's body is a body of its own, and its locals are numbered from 0 as the function's are. The help for a write through `r`
looked `d` up in the function and then asked the closure's body about that number.

## The family

What the checker remembers of a local was kept by its number, for the function and its closures together:

- **a bare literal's type** (§2.5): `let n = 3`, a closure with a `let k = 7` in it, and then `wide(n)` was refused, as the use was put
  down to `k`;
- **a saved reference** (`DZ0927`): not warned of in a closure, or warned of by the number of another;
- the help of a write refused through a `&`, or in an `if let`;
- a second write refused to a name, said of another's first;
- a spread of a tuple that holds a pack, whose first node was looked for in the other body;
- which closures write what they capture, for a `parallel for`: two closures at one depth shared their numbers.

## What was done

Each body has a number, and what is remembered of a local is kept by that and the local's own (`OwnLocal`). A name around a closure is
looked up in the body it is in. The reverse was looked for as well, an id of a closure used in the function around it: the state
above was all of it.

## Where the code is

| What | Where |
|---|---|
| the numbers, and what is kept by them | `crates/dz_check/src/check.rs`, `OwnLocal`, `Body::at` |
| a closure's body begun and ended | `crates/dz_check/src/check/closures.rs` |
| a name around a closure | `crates/dz_check/src/check/places.rs`, `slot_of`, `body_at` |
| the tests | `tests/run/closure_and_outer_locals`, `tests/errors/closure_and_outer_locals.dz` |
