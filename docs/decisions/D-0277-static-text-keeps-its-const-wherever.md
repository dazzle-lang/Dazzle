---
id: D-0277
title: Static text keeps its const wherever its type is worked out
status: decided
---

**Yes: in an element of a tuple or an array, the value of an `if` or `switch`, and a type parameter worked out from an argument or
from what a closure returns** (the user's call, 2026-12-28), as a `let` with no type does. Where one of several is a `&str`, that is the
type of all. A literal with nothing wanted stays a `&str`, so `let mut label = "none"` takes any text later, and beside a `const &str`
it is one. (§5.3)

It costs a program that writes `let mut row = [named(0)]` and later puts other text there: it writes the type, `[1]&str`.

Rejected: only a `let` keeps it, with the type to be written everywhere else, since the message says that text may die which may not.
