---
id: T-0324
title: A view taken through a result with no in is named as the input's own field, so a kill misses it and no clause fits
milestone: M20
status: done
kind: bug
area: ownership
---

**Done 2026-11-30**, at the user's word. A view that may be anywhere under a value, a
result with no `in` or one `in` a value, is that view still through a field, an element, a
loop's elements, a `Box`'s value and what a call returns through it (`Origin::anywhere`);
and a kill a call makes through it is a kill of the value whole, though it is still the
call's own argument it goes through, so the call is not refused for it. So the first
program below is `DZ0413`, and the second is accepted with `kills world`, which `dz fix`
writes. A result `in` a type's part stays exact: a part is a value of its type, a path goes
on into it, and a body naming it is held to that (§22.8), which `TypeMap`'s `get_mut<T>`
and `examples/ecs` rely on. No program in the suite or the examples was refused by it;
`tests/flow/view_through_unsaid_in.dz` has both faces, through an elided result and through
one `in` a value, beside their valid twins. No language change: §6.7 already said the result
is in its input whole; the check now does what it says.

Found 2026-11-30 while writing the help for
[T-0308](T-0308-dz-fix-writes-clauses-one-call.md)'s row 2, and on `master` as it was
(r179): not that change's. Two faces of one mistake, and the first is safe code reading
memory a list has left, which D-0094 says it never does.

**What is wrong.** A result whose signature says no `in` is in its one view input, whole
(spec §6.7): `hero_mut(&mut self) -> &mut Actor` gives a hero that may be anywhere in the
world. The walk follows a field of that hero as if the hero *were* the world: `hero.pack`
is the place `world.pack`, a field `World` does not have. So:

1. **A real kill misses a view taken through it.** Accepted, and prints `7` where the
   element is `99`: `p` still points into the array the list grew out of.

   ```dz
   struct Actor {
       pub hp: i32
       pub pack: List<i32>
   }

   struct World {
       pub actors: List<Actor>

       pub fn hero_mut(&mut self) -> &mut Actor {
           return &mut actors[0]
       }
   }

   fn hole(world: &mut World) -> i32 kills world.actors[*].pack@items {
       let hero = world.hero_mut()
       let p = &hero.pack[0]               // tied to `world.pack@items`, which is nowhere
       for i in 0..100000 {
           world.actors[0].pack.push(i)    // kills `world.actors[*].pack@items`
       }
       world.actors[0].pack[0] = 99
       return p                            // accepted: should be DZ0413
   }

   fn main() {
       let mut w = World{ actors: List<Actor>() }
       w.actors.push(Actor{ hp: 3, pack: List<i32>() })
       w.actors[0].pack.push(7)
       println!("{}", hole(&mut w))
   }
   ```

   With `in self.actors@items` on `hero_mut` it is refused, as it should be.

2. **A kill made through it fits no clause.** `hero.pack.push(1)` is a kill of
   `world.pack@items`, shown as `world`, and `DZ0415` says the clause does not name it
   whatever the clause says, `kills world` included. Its fix writes `kills world` over
   `kills world`, so `dz fix` runs all 32 passes and reports 96 fixes applied for three
   functions.

   ```dz
   fn arm(world: &mut World) kills world {
       let hero = world.hero_mut()
       hero.pack.push(1)                   // DZ0415: `arm` kills `world`, and its clause does not say so
   }
   ```

   This second face is what keeps most programs with the first from compiling: a function
   that kills through such a view is refused, for a reason that is not the real one.

The same holds for a result `in` a value rather than a tie, `in self.boss`, which may be
in any tie beneath the boss (`Origin::broad`).

**Why it matters.** The first is a use of freed memory in safe code. The second sends
someone to write a clause that is already there; the way out is the `in` on the function
the view came from, which T-0308's help now names on the `DZ0413` beside it, but not on the
`DZ0415`.

## Where the code is

| Piece | Where |
|---|---|
| A call's result with no `in`: `target` and `tie` both the input's place, `broad` | `invoke`, the `ReturnTie::Elided` arm, `crates/dz_flow/src/ties/body.rs` ~2450–2500 |
| A field of a view: `Origin::field` extends `target`, and `tie` too where the two are equal, which they are here | `crates/dz_flow/src/ties/body.rs` ~310 |
| A call's kills and results, bound to each argument's `target` (`Bindings`), so `List::push`'s `self@items` lands under `world.pack` | `invoke`, the `variants` loop, and `super::call_effects` in `crates/dz_flow/src/ties.rs` |
| Whether a kill is in the clause: the clause's leaves by the root's type, which `world.pack@items` is not among | `report`'s `promised` and `needed`, `crates/dz_flow/src/ties/report.rs` ~440; `Mismatch::Missing` in `crates/dz_flow/src/ties.rs` |

**What it took**, as planned below. **What it would take** was: A view that may be anywhere under a value has no path of its own
below it. So a field, an element or a call's result reached through a `broad` view whose
`target` is its `tie` stays that view (same `target`, same `tie`, `broad`), and a kill
made through it is a kill of the value whole: `kills world`, which a clause can say and
which ends every other view into the world, `p` above among them. That is what "in its one
view input, whole" already means, so it is the compiler catching up with §6.7 and not a
new rule; but it refuses programs that are accepted today (the first face, and an entry
point that kills through such a view), so the wording of what they are told matters: the
help should name the `in`, as T-0308's does. Add both programs to `tests/flow/`, each
beside a valid twin with the `in` written.
