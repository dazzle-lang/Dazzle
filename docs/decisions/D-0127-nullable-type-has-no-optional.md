---
id: D-0127
title: A Nullable type has no optional
status: decided
---

**Decided, 2026-11-29, r167: spec §5.6.** The user's call.

**The question.** `Box<T>?`, `Rc<T>?` or a `?` over any other `Nullable` type had two ways to
be empty, `null` and `none`, and took a flag beside the value.

**Decided.** A written `T?` whose `T` implements `Nullable`, or is a parameter bounded by it,
is an error (`DZ0907`). The trait decides, not a list of `std`'s types: what has it is already
the type that may hold nothing, which is why `if let` and `or` take it as it is.

**Kept.** A generic's own `T?` given a `Nullable` type is an optional as every instance's is,
so a generic body means one thing for every instance (D-0033), and a container still tells
"nothing there" from "there, and `null`".

**Not taken.** Taking `Nullable` off `Box`, so that `Box<T>` is never `null` and `Box<T>?` the
only way to be without one, as Rust has it: a far larger change. Reading `T?` of a `Nullable`
type as `T` everywhere, generics included: a generic could then not tell a missing entry from
a stored `null`.
