---
id: D-0165
title: A handle lent as &mut, or in an element a pass writes, is written only where a body writes through it
status: decided
---

**Decided by the user, 2026-12-11 (T-0558), r257: spec §22.4.** Revises T-0266's two rules for
handles in parallel code, which D-0162 had left standing beside its own.

**The problem.** Since T-0266 (r157), a call in a `parallel` block wrote the value of every
`Rc` its arguments reached unless lent as `&` ("`&mut` puts a handle in the writable place
`&mut` of its value needs, and a handle given may be the last"), and the passes of a
`parallel for` that writes its elements were given no handle at all (DZ0599). Both were
judged from types alone, before anything read the bodies. Since D-0162 (r253) the compiler
works out from the bodies, over the whole program, which `Rc` values each call writes, so the
two rules refused only programs that write no value. The roguelike met it (T-0138's fourth
feature): with an `Rc<Breed>` in every `Actor`, two games played side by side, the sim's
`advance(&mut first)` beside `advance(&mut second)` and the window's eight games in a
`parallel for`, were refused. The same games each made and played inside a pass were accepted,
since nothing in `advance` writes a `Breed`.

**The decision.** A call in a `parallel` block, or a pass of a `parallel for`, writes the
value of an `Rc` only where the function it runs writes through a handle (D-0162): a handle it
is lent as `&mut`, given, or holds in its element is read otherwise. What else such a call
can do to a handle changes no value another thread may hold:

- **Replacing a handle** writes the place that holds it, which is the argument's own: the rule
  between calls already keeps that apart from every other call (§22.3).
- **Dropping a handle**, the last one included, lowers a count, which is atomic for a type
  parallel code reaches (D-0154). The value is freed only when no handle anywhere is left, so
  no other thread holds one; a `Weak` takes a count only if it is not zero.

So DZ0599 no longer refuses a pass's element for holding a handle, and a pass that writes
through any handle, its element's included, is DZ0430, as D-0162 has it. What crosses still
crosses as its value does: lent as `&mut` or given, `T` is `Send` (DZ0599).

**Not changed.** On one thread, a call given a handle through `&mut` still ends the caller's
views into every value of that `Rc` type (§14.5, T-0527): a view taken there may have its
guard left out (T-0002), and the rule is the one this decision would revise next if a program
is refused by it. The places rule between calls, `Send` and `Share`, and DZ0433 are as they
were.
