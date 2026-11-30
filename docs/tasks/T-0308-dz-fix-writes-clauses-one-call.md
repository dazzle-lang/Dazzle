---
id: T-0308
title: dz fix writes clauses one call deep a pass, and a struct literal wants every field: what the roguelike met
milestone: M20
status: done
kind: feature
area: tooling
---

Met 2026-11-29 in the first two thousand lines of the roguelike
([T-0138](T-0138-game-ten-thousand-lines-test-ties.md)). Small things, each a compile error
or a second look for someone who had read the primer; collected here so they are not lost,
and to be split when one is taken. The larger findings are in T-0138 itself.

**What it is.**

| # | What was written | What happened |
|---|---|---|
| 1 | A chain of calls five deep with no clauses, then `dz fix` | Six runs to settle: each run writes the clauses one call further up. One run should go to the top, or say how many more it needs |
| 2 | `pub fn hero_mut(&mut self) -> &mut Actor`, then `world.log.add(…)` while holding the hero | Seven `DZ0413`s, "points into `world`". The result is tied to all of `self` when no `in` says less, so a kill of anything in the world ended it. The message does not say that `in self.actors@items` on `hero_mut` is the cure |
| 3 | `Level{ map: Map(w, h) }`, leaving out a `List` and two `Point`s | `DZ0512`: a literal wants every field with no written default, though a constructor leaves them to default. A reader of "every value is initialised" expects the literal to do the same |
| 4 | `look(self)` in a `&mut self` method, for a function taking `&mut World` | `DZ0501`, "expected `&mut World`, found `World`". The receiver is written `&mut self` and is not a `&mut`; the help could offer `&mut self` |
| 5 | `if hero.wielded == slot`, a `usize?` against a `usize` | `DZ0514`: an optional is compared only with `none`. Every program then writes the same three-line helper |
| 6 | `actors.len()` on a `&[]Actor` | "`usize` is not callable". A slice's length is a field and a `List`'s a method; the message could say `actors.len` |
| 7 | `(to.x - x).signum()` | "`i32` has no field `signum` — not a struct", for a method call; and integers have no `signum` |
| 8 | `dz fmt` on a `const` array of eight struct literals, one to a line | Joined into one line of 280 columns |
| 9 | A `World` whose rules fill five files | Not an error met, since it was not tried: a struct's methods are written in its body, and `impl World { … }` is a habit [T-0059](T-0059-diagnostics-for-habits-from-rust-c.md) lists as refused. So the rules of a large type became free functions taking `world: &mut World`, as `examples/ecs` writes its systems |
| 10 | A three-line helper that calls `world.act(…)`, then `dz fix` | Seven `DZ0415`s, and a clause of seven paths: `kills world.log@lines, world.loot@items, world.loot[*], world.actors[*], world.actors@items, world.map, world.scent@items`. Written by hand, `kills world` is accepted as exact, since those are everything the world owns. The help and the fix should offer the shortest clause that is exact |
| 11 | `for _ in 0..counts[0]`, a `List<i64>`'s element as a bound | `DZ0501`, "range bounds differ: `{integer}` and `&i64`": an element read from a list is a reference here and a value in `counts[0] as i32` and `counts[0] != 1`. [T-0213](T-0213-let-x-list-i-binds-reference.md)'s question, met again; `0..counts[0] as i64` was the way out |

**Done 2026-11-29: rows 1 and 10.** `dz fix` runs its pass until one applies nothing (at most 32), so a chain of calls is settled in one run: every clause stripped from the roguelike, nineteen of them, came back from one `dz fix`. And the clause the help and the fix offer names a parameter whole, `kills world`, where four or more paths under it cover everything it owns. Rows 2, 4, 6, 7 and 8 are still to do, each a help line or the formatter's width; rows 3, 5, 9 and 11 are the user's.

**Done 2026-11-30: rows 3, 5 and 11**, the user's call (D-0132, r172): a literal leaves out
any field whose type has a default, an optional equals a value of what it holds, and a
range's bound read from a list is the number (`tests/run/small_conveniences`). Row 8 is the
formatter's, with the compact layout (D-0133). **Rows 6 and 7 done the same
day** (D-0134, r173): a slice answers `len()` and `is_empty()`; integers already had `sign()`,
which `n.signum()` now points to, and `(3 - 3).sign()` takes `let`'s type.

**Done 2026-11-30: rows 2 and 4**, a help each, and the task with them. Row 9 is a question
for the user and is [T-0325](T-0325-large-type-methods-cannot-be-written.md) now.

- **Row 2.** A `DZ0413` on a view that came from a function with no `in` says so, and names
  the clause: "`hero_mut` says no `in`, so its result is tied to all of `world` … write `in
  self.actors@items` after its result's type". The clause is what the function's body
  returns, and it is offered only where the calling function, checked again as if the
  clause were written, no longer has this error: so not where the hero's own list grew, nor
  through a private field, nor where the function hands on another's result with no `in`.
  The editor offers the edit; `dz fix` does not write it, since an `in` is a promise its
  author makes. With `hero_mut`'s clause taken out of the roguelike, all eleven `DZ0413`s
  name it.
- **Row 4.** `DZ0501` for a value where a reference to it is wanted says what to write,
  `&mut self`, `&w`, and the editor offers it; for `self`, that it is the value whatever the
  receiver is written as.

Writing row 2 found [T-0324](T-0324-view-taken-through-result-with-no.md): a view taken
*through* such a result is named as a field of the input, so a real kill misses it, and a
kill made through it fits no clause.

## Where the code is

| Piece | Where |
|---|---|
| Row 2: the call a view came from, when its signature says no `in` (`Unsaid`, on `Origin` and `InvalidUse`) | `invoke`, the `ReturnTie::Elided` arm, `crates/dz_flow/src/ties/body.rs` |
| Row 2: what a body's returns point into (`BodyAnalysis::returned`), and a body walked as if a callee said an `in` (`analyse_body_assuming`, `Analysis::assumed`) | `crates/dz_flow/src/ties/body.rs` |
| Row 2: the help and the offered edit (`narrower_in`) | `crates/dz_flow/src/ties/report.rs` |
| Row 4: a value where `&T` or `&mut T` is wanted | `expect`, before the numeric mismatch, `crates/dz_check/src/check.rs` |
| Both, tested | `an_unsaid_in_is_offered_where_it_mends_the_use`, `a_value_where_a_reference_is_wanted_is_offered_one`, `crates/dz/tests/fix.rs` |
| Rows 1 and 10: `dz fix`'s passes, and `kills world` for four paths or more | `crates/dz/src/` `fix`; `report`'s `needed`, `crates/dz_flow/src/ties/report.rs` |

**The review's lean on the rows that are the user's** (2026-11-29): row 3, a literal leaves out any field whose type has a default; row 5, an optional compares with a value of its type; row 6, a slice has `len()` as a `List` does; row 7, integers have `signum`; row 11, an element read where a value is wanted is the value (T-0213); row 9, `impl World { … }` in another file of the same module only, the largest of them. Each is a §21 row.

**Why it matters.** None stops a program. Together they were most of the errors met once
the two real bugs were out of the way, and an agent meets them at the same rate. Rows 1 and
2 are about ties, and are the ones a large program pays for every day.

**Why it is this way.** Each is a rule working as written, with a message that states the
rule and not the way out; row 8 is the formatter having no width at which an array literal
breaks; rows 3, 5 and 9 are the language.

**What it would take.** Rows 1, 2, 4, 6, 7 and 8 are compiler work only: `dz fix` run to a
fixed point (`crates/dz/src/` `fix`), and a help line each. Rows 3, 5 and 9 are language
changes, the user's call, and belong with
[T-0305](T-0305-six-spellings-that-do-two-jobs.md) if they are wanted at all.
