---
id: D-0164
title: Two Rcs hold one value only if they may come from one birthplace, worked out over the whole program
status: decided
---

**Decided by the user, 2026-12-11 (T-0543), r255: spec §14.5, §22.4.** Revises D-0094
point 2, which took the value of every `Rc<T>` as one place, and refines D-0162, whose writes
it keeps but counts per birthplace. The user asked whether the language could track the
`Rc`s, chose the whole program over one function, and settled it once compile time was
measured.

**The problem.** Two handles made by two `Rc<Counter>(…)`s, never copied into each other,
were refused side by side in a `parallel` block (DZ0424), and on one thread a write through
one ended a view through the other (DZ0413). Any two `Rc<T>`s may hold one value, so every
`Rc<T>`'s value was one place. Two handles of one type, each written by its own call, is
the normal case in a `parallel` block, and the only way out was to not use `Rc`.

**Ruled out by the user.** A two-handle guard (`Rc::apart(a, b)`, like Rust's
`get_disjoint_mut`): "very Rust-y". A `Mutex` inside every `Rc`: a lock on every write,
single-threaded code too, and a deadlock where one function holds two handles of one value.

**The rule.** Every `Rc<T>(…)` written in the program is a *birthplace*. The compiler works
out, over the whole program, which birthplaces each handle may come from, and two handles
whose birthplaces have none in common hold different values: what is written through one is
apart from what is read or written through the other, in a `parallel` block and on one
thread. Nothing is written for it, and nothing runs for it.

A handle's birthplaces are followed through locals, through fields of the program's structs
(every instance of a field shares one set, so `player.sprite` and `enemy.sprite` are apart
when made apart, whatever `Player` or `Enemy` value holds them), through the parameters and
results of functions, constructors and non-virtual methods called by name, `clone`, `guard`
and `Weak`. A handle that goes anywhere else, into a `List` or another container, a tuple, a
static, a type parameter, a function value, a closure, a `virtual` or trait method, is in a
*pool*, and any handle read from such a place may come from every birthplace in the pool and
from one the compiler cannot see. So two elements of one list, or two handles one helper
made, still count as possibly one value.

**What it costs.** One pass over the program's bodies and a fixpoint, beside D-0162's. On
Linux, `dz check` of the roguelike took 188.0 ms before and 188.7 ms after, every example and
benchmark within 1.5%, and a generated program that is all `Rc`s (37,800 lines) 16% longer,
in proportion to its size. T-0543 has the table.

**What it does not cover.** Context: a helper given `&rc` and writing through it writes the
birthplaces of every handle any caller gives it. Telling callers apart is the next step if
programs need it.
