---
id: D-0132
title: A literal leaves out what has a default, an optional equals a value it holds, and a range reads its bounds
status: decided
---

**Decided, 2026-11-30, r172: spec §7.3, §9.4 and §5.2.** The user's call, on three rows of
[T-0308](../tasks/T-0308-dz-fix-writes-clauses-one-call.md) that the roguelike
([T-0138](../tasks/T-0138-game-ten-thousand-lines-test-ties.md)) met. Rows 6 and 7, `len()`
on a slice and `signum()` on integers, were left for later.

**Row 3: a struct literal leaves out any field that has a default.** Until now only a field
with an `= …` of its own could be left out (`DZ0512`), though `let x: T` and a constructor
build every other field at its type's default (§6.2). The window's `Ui{}` was refused for
leaving out `cursor: Point`. Now a literal leaves a field out when it has a default where the
literal is written: its own, or its type's, by §6.2's rule for `let x: T`. A reference, a
view struct, and a type whose constructors all take arguments have none, and must be given.

**Row 5: an optional equals a value of what it holds.** `hero.wielded == slot`, a `usize?`
against a `usize`, was refused: an optional compared only with `none`, so every program
wrote a `holds(opt, v)` helper. Now `opt == v` is true when `opt` holds `v`, `false` when it
is empty, and `!=` is its opposite. Only where the payload compares as the machine does: a
number, `bool`, `char`, an enum or text. A struct's `Eq` may do anything, and an empty
optional would have to answer for it, so its value is taken out first, with `or`. Both
operands are evaluated, left first, as for every operator (§18.49).

**Row 11: a range's bound that refers to a number is the number.** `0..counts[0]`, where an
element read from a `List<i64>` is a `&i64`, was `DZ0501`, "range bounds differ", while
`counts[0] + 1` and `counts[0] != 1` already read it (§5.2). A bound is read as an operand
is. The rest of T-0213's question, a `let` of an element, is unchanged.
