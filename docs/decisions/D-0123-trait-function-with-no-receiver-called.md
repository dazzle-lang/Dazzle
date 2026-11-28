---
id: D-0123
title: "A trait's function with no receiver is called on a type"
status: decided
---

**Decided, 2026-11-28, r163: spec §7.6.** The user's choice, from T-0279.

**The question.** A trait could declare a function with no receiver, `fn zero() -> Self`, and
an `impl` could define it, but no spelling called it: `T::zero()` and `Self::zero()` read as
type queries (§5.5), `Small::zero()` found only the members the type's own body declares, and
`Zeroed::zero()` asked for a value to call it on. Either such a function is callable, or a
trait refuses to declare one.

**Decided: callable, on a type.**

- `T::zero()` on a type parameter bounded by the trait, and `Self::zero()` in the trait's
  default bodies, reach the implementer's function; a generic body calls each instance's.
- `Small::zero()` on a type that implements the trait. A function, method or variant the
  type itself declares with the name wins, as a type's own method wins over a trait's.
- `Self::zero()` in an implementation is that implementation's type.
- `Zeroed::zero()` stays refused (DZ0504): the trait alone does not say which
  implementation is meant. Its help now says to name the type.
- Two traits that both give a type a function of one name are ambiguous at
  `Small::zero()` (DZ0538); unlike a method, there is no receiver to pass to
  `Trait::name(&v)`, so one of them is renamed.
- A trait object still refuses such a trait (DZ0801, T-0049): there is no value whose
  vtable could hold it.

**Why.** It is how a trait says "every implementer can make one": a default value, a
constructor of a generic container's element, `Self::zero()` in a default body. Rust has it
as associated functions; refusing the declaration would have taken the pattern away.

**Not decided here.** Calling one through a trait's arguments, `Describe<i64>::f()`, which
needs an implementation solved from them (T-0280).
