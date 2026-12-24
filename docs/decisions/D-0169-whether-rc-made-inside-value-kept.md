---
id: D-0169
title: Whether an Rc made inside a value, and kept only there, is that value's own
status: open
---

**Left open by the user, 2026-12-14 (T-0633): spec §14.5, §22.4.** The rule stays D-0164's,
and DZ0430's and DZ0424's help names the ways out a program has today.

**Asked again on 2026-12-24, the user left it refused for now**, and may look at it later. It stays open, and
nothing changed.

**The question.** A war band is an `Rc<Band>` its members share, made inside a `World` by
its constructor and never leaving it. Two worlds played in one `parallel for`, each writing
through its own bands, are refused (DZ0430): every handle made by one `Rc<Band>(…)` may hold
one value (D-0164), and both worlds' bands are made by the same line. Nothing in the program
can say that a handle made inside a value, and kept only there, is that value's own.

**The idea, not taken.** An `Rc` made in a body reached through a `&mut` parameter and stored
only below it, never returned, sent out, or put in a static, could be taken as that
parameter's own, so two passes given two elements write two values. It is D-0164's
birthplaces given a root to belong to, the "context" its last paragraph names as the next
step. Against it: it is a property of the whole program, so one line anywhere that moves a
handle from one world into another makes a `parallel for` far from it refused, with the
error nowhere near that line; and what it buys, a program can already have.

**What a program does instead**, which DZ0430's and DZ0424's help now names: keep what the
passes write in the values themselves, reached by an index into a list each holds (a
`List<Band>` in the world, and a band's index in each member), as Rust code does; or put it
behind a `Mutex` in the `Rc`'s value, as the roguelike's `Band` does
(`examples/roguelike/game/src/band.dz`). Rust refuses the program outright: `Rc` is not
`Send`, so a `World` holding one cannot cross threads at all.

**What would reopen it.** Programs that need many values each holding handles of their own,
written from parallel passes, for which neither an index nor a lock serves.
