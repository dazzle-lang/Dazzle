---
id: T-0611
title: A string literal returned as a (const &str)? is refused as text that may die
milestone: none
status: open
kind: bug
area: checker
---

A string literal is a `const &str` (spec §5.3): static text that nothing kills. Returned from
a function whose result is a `(const &str)?`, it is refused, as if it were a `&str` that may
view a `String`. The same literal returned as a plain `const &str` is accepted.

```dz
fn word(n: i32) -> (const &str)? {
    if n < 0 {
        return none
    }
    return "positive"       // DZ0501: expected `const &str`, found `&str`
}
```

The literal seems to lose its `const` on the way into the optional, where `T` into `T?`
coerces. Check it in every place a literal meets a `(const &str)?`: a `return`, a `let` with
the type written, an argument, a field, a list's `push`; and add them to
`tests/workspace/typed/`.

| Where | |
|---|---|
| `crates/dz_check/` | the coercion of a value into an optional, and how a literal's type is read there (not yet located) |

Found on 2026-12-12 while writing T-0568's run test, which uses a `(&str)? in text` instead.
