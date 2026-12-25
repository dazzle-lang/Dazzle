---
id: T-1144
title: A callback given to C loses its kills clause
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-25
---

Finding CT-11 of the C interop audit. Safe code, accepted, that reads freed memory:

```dz
#[main_thread]
fn on() kills XS@items { for i in 0..1000 { XS.push(i) } }

XS.push(7)
let r = &XS[0]
c::call(on)
println!("{}", r)      // heap-use-after-free
```

So did one kept for a later call, one in a C struct's field, in a C global, and a comparison function that grew the list it was
sorting. The same function given to a Dazzle `fn()` was `DZ0568`.

## Built

A function that kills a static does not fit a C function pointer: `DZ0568`, with a help that says what to do. It is asked
wherever one is converted, so through a local, an optional, a generic function, a field of the program's own and a function's result
too. A callback that kills through its parameters is given as before, since what C hands it is what the recipe answers for.

What a callback writes through an `Rc` needs no clause and is followed by the walk of the whole program (T-0544).

Not looked into: a module that builds a library may have C of its own call one of its `#[export]` functions, which is a function
C has without being given it.

## Where the code is

| What | Where |
|---|---|
| the rule | `kills_within`, `kills_no_static` in `crates/dz_hir/src/ty.rs` |
| the message | `expect` in `crates/dz_check/src/check/coerce.rs` |
| the tests | `tests/c_soundness/c/callback_kills_*.dz`, run by `crates/dz/tests/run/c_soundness.rs` |
