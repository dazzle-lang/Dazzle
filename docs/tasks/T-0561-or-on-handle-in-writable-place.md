---
id: T-0561
title: An or on a handle in a writable place, only read through, counts as writing the Rc's value
milestone: M19
status: done
kind: feature
area: threads
---

**Met on 2026-12-11** in the roguelike (T-0138, "Breeds and gear from data"). Where an actor
is `&mut`, `(me.breed or unreachable).erratic` only reads the breed, but the `or`'s result is
a `&mut Breed`, since the handle is in a writable place (§14.5), and
`rc_writes::guard_writes` takes any guard of `&mut` type as a write of the value. So
`advance` was found to write every `Breed`, and the sim's two `parallel` blocks were DZ0424
and its tournament DZ0430 again, after T-0558 had made them valid. The game lends the
handle as `&` first, `&me.breed or unreachable`, at the five places that need it; tested one
by one, each is needed and the other thirteen readers are not.

**What to do.** Count a guard as a write only where its reference is used to write: a field
assigned through it, a `&mut` taken from it, passed to a `&mut` parameter, or a method with
`&mut self` called on it, or anything the reference flows into that the walk cannot follow.
The places walk in `crates/dz_flow/src/ties/body.rs` already sees the writes made through a
reference; `guard_writes` reads only types, which is why it is coarse. Then take the `&` out
of the roguelike's five places (`combat.dz` three, `ai.dz` one, `world.dz` one), check the sim
still builds, and add a case to `tests/workspace/typed` (an `or` on a `&mut`-reached handle,
only read, inside a `parallel` call beside another) with its pair in `tests/errors` (the
same, written through), DZ0424.

Not a language change: §22.4 already says a call writes an `Rc`'s value where its body writes
through a handle (D-0162, D-0165); this makes the compiler see fewer writes that are not.

**Built (2026-12-13).** An `or` whose `&mut` is only read through no longer counts as a
write of the `Rc`'s value. `only_read` climbs from it through fields, elements and
dereferences, and takes as reads: a value copied out, compared or computed with, a `&`
borrow, an `if let` binding by value or `&`, an argument to a `&` parameter (the
callee's signature, from the type table), and a `let` whose `&mut` local is in turn only
read (followed four deep). Anything else, a `&mut` taken, an assignment, a method called
on it, is a write as before. The roguelike's five `&`s are gone and the game checks clean;
each one alone would still be enough to fail it before, so all five needed the change.
`typed`'s `parallel_handles.dz` (`puppet_look`, every form above, which the old compiler
refused with DZ0424) and `tests/errors/parallel_rc_or_written_through.dz` (a `let`'s
`&mut` written through) pin it.

## Where the code is

| Piece | Location |
|---|---|
| Which guards write | `crates/dz_flow/src/rc_writes.rs`, `guard_writes`, `only_read`, `local_only_read`, `param_ty` |
| Its two callers | `rc_writes.rs` (the whole program's writes), `crates/dz_flow/src/ties/body.rs` (`rc_guard_writes`) |
| A body's writes through `Rc`s, whole program | `crates/dz_flow/src/rc_writes.rs` |
| The game's five `&` | `examples/roguelike/game/src/combat.dz` (`me`, `victim`, `dead`), `ai.dz` (`me` in `think`), `world.dz` (`monster`) |
