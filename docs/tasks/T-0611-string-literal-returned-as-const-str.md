---
id: T-0611
title: A string literal returned as a (const &str)? is refused as text that may die
milestone: none
status: done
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

## What was done (2026-12-12)

Every one of those places refused it. Not the coercion: a literal is a `const &str` only where a
`const &str` is expected, and `expr` turns a `const &str` read where none is expected into a
`&str`; both looked at the expected type and not inside an optional of it. `wants_const_str`
says whether a `const &str` or a `(const &str)?` is wanted, and both ask it, for a literal, a
raw literal and a constant. A view of a `String` given for a `(const &str)?` is still DZ0501.

The mismatch spelt the type `const &str?`, which reads as text to an optional: an optional of
`const &str`, `&cstr`, `const &cstr` or `const &[]T` is parenthesised now, as `(&T)?` is.

`typed` has the five places and a constant; `typeerrors` a `String`'s view returned as one.

| Where | |
|---|---|
| `crates/dz_check/src/check.rs` | `wants_const_str`; `expr`'s decay; `ExprKind::Str` and `RawStr` in `expr_inner` |
| `crates/dz_check/src/lib.rs` | `type_name_at`: how an optional is written |

Found on 2026-12-12 while writing T-0568's run test, which uses a `(&str)? in text` instead.
