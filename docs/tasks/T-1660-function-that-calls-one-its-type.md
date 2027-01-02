---
id: T-1660
title: a function that calls one of its type parameter's, in o@*, cannot return what it gives
milestone: none
status: done
kind: bug
area: flow
filed: 2027-01-02
---

Valid code refused, in 0.6.0 too. Found by T-1656's fuzzing.

```dz
fn asked<view T>(f: fn(o: &T) -> &i32 in o@*, o: &T) -> &i32 in o@* {
    return f(o)         // error[DZ0414]: `asked` returns a view of `o`, and its `in` clause does not say so
}
```

A body can get no `&i32` out of a `T` whose bounds have no method that gives one, so `in o@*` was taken to name none. A function it is given for a `T` gives one as well. Without `view` it was accepted.

| What | Where |
|---|---|
| whether a body is given such a function, in a struct's field too | `is_asked`, `crates/dz_flow/src/steps/ties/handed.rs` |
| what it changes | `views_from`, `crates/dz_flow/src/steps/ties/clauses.rs` |
| the tests | `tests/workspace/typed/src/function_of_a_type_parameter.dz`, `tests/errors/function_of_a_type_parameter.dz` |
