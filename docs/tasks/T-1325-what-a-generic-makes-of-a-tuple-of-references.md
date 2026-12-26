---
id: T-1325
title: What a generic function makes of a tuple of references is tied to nothing
milestone: M22
status: done
kind: bug
area: flow
filed: 2026-12-26
---

What T-1343 left of the audit of references and views' RV-22. Safe code, accepted, that read freed memory:

```dz
fn wrap<view T>(a: T) -> W<T> in a@home { return W<T>{ v: a } }
let g = wrap((&l[0], 1))
l.reserve(1000)
println!("{}", g.v.0)
```

So for `[&l[0]]`, a `(&i32)?`, a nested tuple and a `List<&i32>`, for a `W<T>` and a `List<T>`, given straight or from a local,
through an associated function, a trait's, and a function value; returned out of the body that owns the list; and beside a
write in a `parallel` block. Given a reference, a slice or a view struct it was right. A constructor and `sends a to w` were right.

**Cause.** Not that the views were in the argument's parts, which T-1343 mended: the result. With no `in` but `@home`'s, which is of
memory, a result is in its one view input, and a tuple is none (`view_input`), so that was not known. A case for a view struct's
constructor with a body, which keeps what it says `into` of and else nothing, took every function without a `self`.

**Done.** That case is a constructor's alone. Any other call is in each input that is a view or holds one. `-> (T, i32)` and `-> T?`
were `DZ0436` given a tuple, safe programs included; they are followed now.

**Left**, as it was: `both(&l[0], &l[1])`, for a result in the two, sends `l` to the heap, plain references included; and a method with a `self` that says `in a@home` and no `in a` is `DZ0436` in its own body, whatever it is given.

## Where the code is

| What | Where |
|---|---|
| What a result with no `in` is in | the `ReturnTie::Unknown` arms of `invoke`, and `holds_some`, `crates/dz_flow/src/ties/body/calls.rs` |
| Which one input a result is in | `call_effects_known`, `crates/dz_flow/src/ties.rs` |
| Tests | `tests/errors/views_wrapped_by_a_generic.dz`, `tests/run/views_wrapped_by_a_generic` |
