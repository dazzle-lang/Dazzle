---
id: T-1119
title: What a guard lends is used after the guard has dropped
milestone: M22
status: done
kind: bug
area: checker
filed: 2026-12-24
---

From [GAME-51](../audit-game-2026-12-24.md#game-51), answered by the owner on 2026-12-24.

Decided in D-0226: **Nothing got from a view struct that has a `drop` is used after that value ends.** Its `drop` is what gives back the right to what it views: a texture unlocked, a buffer unmapped. A use after it is an error, whether the reference was read from a field or returned by a method, and however the value ended: its scope, a move, `let _ = l`. A view struct without a `drop` stays as it is: what it views may outlive it.

Run on 2026-12-24: the audit's way round does not hold. With the slice in a private field, a method that says `in self`, or `tie @lent = m_pixels` and `in self@lent`, or slices it again, is accepted as well and writes after `unlocked`. So today no safe guard over a slice can be written.

## Built

A value got from a view struct with a `drop` carries that struct's place as an origin of its own, a *lender*, beside where it points. A lender goes wherever the value's views go and ends when the struct is moved, dropped or written over. `DZ0413` then says what it was got from. `docs/soundness-ties.md` section 7 says why that is all of it.

- `tests/flow/guard_lends.dz` holds 33 ways round it, each refused: by field, method, part, element, calls away, reference, view struct, trait, generic, base, iterator, closure, list and optional, ended by scope, move, `let _`, assignment, `break`, `return`, a method, a call.
- `tests/flow/guard_handed_on.dz` holds the generic functions that take one by value and hand on what it lent, reached by a call, a method, a type's function, a value and another generic function.
- `tests/run/guard_lends` holds what stays: uses while it lasts, numbers read out, two in `parallel`, a list of them, and a view struct with no `drop`.
- `std` needed no change: its one view struct with a `drop`, `MutexGuard`, was already tied to a field of its own. The first form of the rule refused a generic `fn last<view T: Iterate>(it: T) -> T::Item in it@*` for every `T`, which D-0093 allows and three fixtures use: it is asked of each call now.

Found on the way, and closed with it, all safe code that read freed memory with no guard anywhere:

- what `if let v = f()` and `for v in it` took by value was never ended, so `s = v.name.as_str()` outlived it;
- the parts of a struct or array literal were not held while the next was evaluated, `Two{ a: &xs[0], b: grow(xs) }`;
- a closure with an inferred result, `fn() -> &[]i32 { return xs[..] }`, gave a view tied to nothing.

## Where the code is

| What | Where |
|---|---|
| a lender: what makes one, what counts as a guard | `crates/dz_flow/src/ties/body/guards.rs` |
| when an origin ends | `Origin::ended_within` in `crates/dz_flow/src/ties/body.rs` |
| fields, calls, loops that add them | `Analysis::field` (`body/places.rs`), `invoke` (`body/calls.rs`), `StmtKind::For` (`body/stmts.rs`) |
| a `T` taken by value and handed on | `handed_on` in `guards.rs`, `Signature::handed` in `body.rs` |
| the message | `got_from_ended` in `crates/dz_flow/src/ties/report.rs` |
| a write over one asks for `kills` | `collect_ties` in `crates/dz_flow/src/ties.rs` |
