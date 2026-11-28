---
id: T-0002
title: Skip the guard's count when nothing can drop the owner
milestone: M19
status: done
kind: feature
area: ownership
---

**What the guard is for.** Reaching an `Rc`'s or `Weak`'s value with `or` or `if let` must
not hand out a reference that something could then free underneath it, so spec §14.5
promises the opposite: *while the value is used, it cannot be freed*. The compiler keeps
that promise by taking a **strong `Rc` of its own** for the duration. The checker builds a
`_guard` local holding `h.guard()` and reads the target out of it with `ptr()`
(`nullable_guard`), and `dz_cpp` emits that local as a line of the enclosing C++ block
(`ExprKind::Guarded`), so it is constructed before the reference is used and destroyed when
the block ends:

```dz
if let &mut t = sprite.texture {        // _guard = sprite.texture.guard()  -> count + 1
    sprite.texture = null               // frees nothing: the guard still holds a share
    t.width = 64                        // safe
}                                       // _guard dropped                   -> count - 1
```

**What is wasted.** That is one increment and one decrement per `if let` or `or`, on every
pass, whether or not anything in the body could have freed the value. In the common case
nothing can:

```dz
if let &t = sprite.texture { draw(t.id, x, y) }   // t is read; the handle is untouched
```

Here the count goes up and straight back down for nothing. In a draw loop over a few
thousand sprites that is a few thousand pairs of pointer-chasing read-modify-writes on a
shared cache line, which is exactly the kind of cost a game notices and exactly the kind
this language promises not to impose silently.

**When it is safe to leave out.** The guard is needed only if the value could lose its last
other owner inside the body. It cannot if, for the whole of the body:

- there is **no assignment to the handle itself**, nor to any place it could be reached
  through (`sprite.texture = null`, `*p = null`, `sprites.clear()`);
- there is **no call the compiler cannot see into** — no call at all is the easy version,
  and a call to a function whose body is known not to touch a handle to this value is the
  version that actually helps;
- the handle is **not moved out of**, and nothing in the body drops a value that could
  transitively own it.

The first is cheap to compute: `dz_flow` already walks assignments and moves per block. The
third needs a may-own relation over types. The middle one is the whole difficulty: it is an
interprocedural question, and "no calls in the body" is restrictive enough that the loop
above — which calls `draw` — would still pay. A useful first step is therefore the
conservative one plus a whitelist: no assignment, no move, and only calls to functions that
take no handle of the relevant type and are in this project (so their bodies are available).

**Since ties (§6.7, r81–r88), the middle condition has an answer in signatures.** A call can
drop the value only through a place its `kills` clause names, since dropping or writing a
place kills every tie under it, and a call with no clause kills nothing. So the guard is
needed only when something in the body kills the handle's place: an assignment, a move, or
a call whose clause covers it. A C call kills everything its `&mut` arguments reach, and a
static changes only in `unsafe`, so neither hides a drop. That needs no whitelist of
project functions; it is `dz_flow`'s kill set for the body, read at the `if let` or `or`.
(Noted 2026-10-30, r90.)

**A compiler detail, not a language change.** §14.5's promise is unchanged either way; this
is only about not paying for it where it cannot be observed. So **no §21 row** — it belongs
in `docs/log/m12.md` — and it needs a test that pins the *behaviour* (the value still
outlives the body in every case §14.5 shows) plus a codegen snapshot showing the guard gone
in the elidable case, so the optimisation cannot silently stop applying.

## Done 2026-11-28, for an `Rc`

Since T-0266 the guard cost more in any program with a `parallel` block, loop or `spawn`: its
two count changes are atomic. So this went first, ahead of T-0278.

**The rule.** For `if let &t = h` and `h or …` on an `Rc` (a strong handle), the guard is left
out when nothing, while the reference can be used, can replace the handle: the handle's own
count then keeps the value alive, whatever happens to other `Rc`s to it. The `_guard` local
becomes a C++ reference to the handle, `auto&& _guard = s.texture;`, and no count changes.
The reference can be used to the end of the `if let`, which `dz_cpp` emits as a block of its
own, or for an `or`, to the end of the block it is in. The guard stays when, in that span:

- a place **at or above** the handle's is written, `s.texture = …` or `s = …`; one under it,
  `t.width = 64` or `s.frames += 1`, writes the value or a sibling and leaves the handle;
- the handle, or what holds it, is moved, or killed by a call's clause;
- a call is given a `&mut` that reaches it, as a `&mut self` receiver or an argument. **This
  was the surprise**: replacing an `Rc` is no kill to the ties check, since guards are what
  keep a view of its value valid, so `fn reset(s: &mut Sprite) { s.texture = null }` has no
  `kills` clause (writing one is DZ0416, "never kills"), and the clause alone, which the
  proposal relied on, would have missed it;
- an `unsafe` block runs, or the walk loses track of a place (`unchecked`, `incomplete`, or a
  write through unknown storage), since a write may then be where it did not look;
- the handle is not a place the walk can name without running anything: a temporary `Rc`,
  one in a `List`'s element (`sprites[i].texture`, an `index` call), a static.

A drop is not counted: one at a scope's end drops what that scope declared, which holds the
handle only if something moved it there, itself a kill; one at a `return`, `break` or
`continue` leaves the code that could use the reference. Another thread cannot replace the
handle meanwhile, since §22.3 refuses a block or loop that writes what another call or pass
reads, and `spawn` takes no `Rc`; two parameters that may be one place are kept apart by the
caller (D-0094 point 1).

**A `Weak` keeps its guard**: it holds no strong count, so the value lives only while some
`Rc` does. Leaving that one out needs the body to replace nothing that may hold any `Rc` of a
meeting type, a second step if a program shows it matters. A `Box`'s guard was free already
(`Unguarded`, a copy of the pointer).

**How it is built.** The checker still emits `Guarded`; the ties walk keeps a watch per guard
on an `Rc` (`GuardWatch`: the handle's places, canonical, and its block's depth), closed when
the `if let` or the block ends, and every kill, write, `&mut` given to a call and loss of track
is checked against the open watches (`guards_meet`). `dz_flow::ties::unguarded` runs the walk
for a body that has a guard on an `Rc` and returns the guards no watch kept; `dz_cpp` asks it
per body, as it asks `loop_views`, so it holds with regions on and off. Nothing else about the
walk changes: what `t` is tied to (the shared root of the `Rc`'s type, D-0094 point 2) does
not depend on the guard.

**Measured** the same day, against `02e8ac6` built the same way: 1,000 sprites sharing ten
`Rc<Texture>`s, each read by `if let &t = s.texture` in a draw loop run 2,000 times, in a
program with one `parallel for` so the counts are atomic; clang++, `--release`. Instructions
(callgrind) **64.1 M → 21.1 M**, −67%, the same output; wall time about 18 ms → 15 ms, noisy on a
busy machine and mostly start-up. The loop's body is now the read and the add.

**Tests.** `tests/run/rc_guards`: three functions that keep no guard and five that do, its
drops printed, the same on clang++ and g++, with regions on and off and under the sanitizers;
`a_guard_is_left_out_only_where_nothing_replaces_the_handle` in `crates/dz/tests/run.rs` checks
which functions take one, on the C++.

## Where the code is

| Piece | Location |
|---|---|
| The guard built | `guarded_handle` in `crates/dz_check/src/check.rs`; `ExprKind::Guarded` in `dz_hir` |
| The watch | `crates/dz_flow/src/ties/body.rs`: `GuardWatch`, `rc_handle`, `guards_meet`, `guards_meet_origins`, the `Guarded`, `IfLet` and `Assign` arms, `call_inner`, `block`, `block_scope`, `unguarded` |
| The guard left out | `Emitter::unguarded` and the `Guarded` arm of `expr` in `crates/dz_cpp/src/lib.rs` |
| The tests | `tests/run/rc_guards`; `a_guard_is_left_out_only_where_nothing_replaces_the_handle` in `crates/dz/tests/run.rs` |

Related: [T-0003](T-0003-handle-or-with-value-fallback.md),
[T-0004](T-0004-generational-handles-pool-t-handle-t.md).
