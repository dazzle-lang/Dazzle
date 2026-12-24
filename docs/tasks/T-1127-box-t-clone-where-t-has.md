---
id: T-1127
title: A `Box<T>` is `Clone` where `T` is and has no `virtual` method
milestone: M22
status: done
kind: feature
area: stdlib
filed: 2026-12-24
---

From [GAME-05](../audit-game-2026-12-24.md#game-05), answered by the owner on 2026-12-24.

Decided in D-0232: **A `Box<T>` is `Clone` where `T` is `Clone` and has no `virtual` method**: a new box with a copy. With a `virtual` method the box may hold a type derived from `T`, and a copy made as a `T` would cut it, so it stays refused, and the error says why. Rust draws the line in the same place, at `Box<dyn Trait>`.

## Where the code is

| What | Where |
|---|---|
| The copy | `impl Clone for Box<T>` in `crates/dz_project/src/std/memory/box.dz` |
| What it asks of `T` | `Unextended`, `crates/dz_project/src/std/core/unextended.dz`; answered by `unextended` in `crates/dz_check/src/lib.rs`, from `implements` in `impls.rs` |
| Why one is refused | `may_be_cut` in `crates/dz_check/src/lib.rs`, said by `move_only_because` and, for a bound, by `handle_not_cloned` in `bounds.rs` |
| Where the copy is built | `placed_copy_kind` in `crates/dz_flow/src/placement.rs` |
| A copy's drop is kept | `Whole::value` in `crates/dz_flow/src/release.rs` |
| A copy of a call's result, in C | `let_stmt` in `crates/dz_c/src/lower/stmts.rs`, `lower/returns.rs` |

**Done** (2026-12-24). `impl<T: Clone + Unextended> Clone for Box<T>`. `Unextended` is a trait of
`std`'s own that a program can neither name nor give a type: the compiler works it out, as it does
`Reference`, and a struct has it when neither it nor a base has a `virtual` method. A trait does not
have it, so a `Box<Speak>` is not cloned either. Everything that reads bounds then needs nothing
more: `Play`, which holds a `Box`, is cloned by the derived `clone`, and so are a `List<Box<T>>`, an
array and a union with one.

**In generic code** a type parameter never has `Unextended`, so `fn f<T: Clone>(b: &Box<T>)` that calls
`b.clone()` is refused where it is written (`DZ0403`) and never where it is used, by principle 4: the
instance with a `virtual` method would be wrong, and nothing in `T: Clone` says it cannot be asked
for. The help says what to write, the bound on the whole handle, `fn f<H: Clone>(h: &H)`, which a
`Box<World>` meets and a `Box<Shape>` does not. A bound that says "no `virtual` method" for programs to
write can be added later; it would only allow more.

**The copy is built where it lives**: a `Box` keeps its allocator in its allocation and not in a field,
which `placed_copy_kind` looked for, so the first form built every copy on the heap while placement had
said the region.

**Two bugs of any `make().clone()`, from before, found by this one's tests**:

- `let b = mk(1).clone()` and `return mk(1).clone()` were C that did not compile, for a function that
  writes its result into its caller's place: the call was told to write the local, which the copy then
  had no value for.
- The drop of a copy of a value made there was skipped as the made value's would be, since the region
  frees it whole. What the copy holds is on the heap, though: `Box(Box(s)).clone()` leaked the inner box
  and its text. A copy is never whole now, which keeps its drop.

Tests: `tests/run/box_clone`, `tests/run/clone_made`, `tests/errors/box_not_cloned.dz`; `tools/fuzz_mix.py`
writes copies of boxes, and of boxes and lists made there.

**Measured** on Windows with `tools/bench_ab.py`, T-1125's compiler against this one: all sixteen programs
have the same C, so none was timed and none can have moved.
