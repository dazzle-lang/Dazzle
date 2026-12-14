---
id: D-0170
title: A virtual method may name its receiver's home whatever its base owns
status: decided
---

**Decided by the user, 2026-12-14 (T-0634), r278: spec §6.7, §7.3.** Refines D-0097's "what
owns no allocator memory has no home" for a receiver a derived type's value may be behind.

**The problem.** `Fixture` is a base that owns no memory, kept as `Box<Fixture>`; its
`Chest` adds `contents: List<String>`, and `open` hands them back. The override's result is
in the chest's home, `in self@home` (DZ0421 without it), and an override may promise no more
than the method it overrides (§7.3, DZ0909), so the base's `virtual fn` must say it too. On
`Fixture` that was refused, since it owns no memory (DZ0582). Nothing could be written that
both accepted.

**The rule.** On a `virtual` or `override` method, or a method of an abstract type, `self@home`
is accepted whatever the base owns. The value behind a base reference may be a derived type's,
which may own memory, so through the base the result is wherever that value was placed. It is
the rule a trait's `self` already has (`owns_memory` takes a trait's `self` as owning memory,
since an implementation may), given to the other kind of method a call reaches by dispatch.
A plain method of a type that owns nothing, and any path past `self` (`self.at@home`), are
DZ0582 as before.

**A base's own body.** A base that owns nothing can return nothing of its own, so on a
`virtual` method with a body, `self@home` is a promise for the overrides as much as a clause
of the body, and the body is not held to returning there (DZ0422), as a body-less one never
was. An override is held to its own clause, and one that does not need `self@home` leaves it
out, since an override may promise less than its base.

**Why it is sound.** `self@home` is a promise about where a result is placed, checked at
both ends as a trait's is: a caller through the base places the result in the home of the
value it holds, which it knows from where that value was placed, not from the value's
fields; each body is held to returning memory there (DZ0421, DZ0422), and an override to no
more than its base (DZ0909). Nothing reads a home out of a value that owns nothing.

Rust has no homes: its methods hand back owned values on one heap, so it never meets this.
