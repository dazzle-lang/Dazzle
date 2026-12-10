---
id: D-0162
title: Whether a call writes an Rc's value is worked out from the bodies it runs, over the whole program
status: decided
---

**Decided by the user, 2026-12-10 (T-0544), r253: spec §14.5, §22.4.** Revises D-0094 point 2
and T-0527's reading of it, and §22.4's, where a call given an `Rc` only through `&` was
taken to read its value and never write it.

**The problem.** `clone()` on a `&Rc<T>` gives an owned handle, and `if let &mut` on that one
writes the value every other handle of it shares. So did a handle kept in a
`#[thread_local]` static, which needs no `#[main_thread]` (§22.5) and is reached by name, not
through an argument. With no `unsafe`, the compiler accepted:

- on one thread, a view into the value used after a call given `&rc` that renamed it
  through a clone: a read of freed memory (T-0527's program, with `&` and a clone);
- two `parallel` calls given `&rc`, each adding to a field through a clone: 1,953,647 for
  2,000,000;
- a `parallel for` doing the same, in a call or in the pass itself: 841,136 for 1,600,000;
- four calls pushing to one list through clones: glibc's `realloc(): invalid old size`;
- a worker keeping a clone in its `#[thread_local]` and a later block writing the value from
  two threads, one through its static.

**The decision.** A call writes the value of an `Rc<T>` when the function it runs writes
through **any** handle whose value may be the same, however it came by it: given, cloned,
kept in a static, or built from a `Weak`; or when something that function calls, drops or is
given to call does. The compiler works this out from the bodies over the whole program, as
D-0154 works out which counts are atomic. Nothing is written in a signature.

- One thread: such a call ends the caller's views into what the value owns (DZ0413), as a
  call given the handle through `&mut` already did (T-0527).
- A `parallel` block: such a call writes the place every `Rc<T>` stands for, so it meets
  every other call that reaches an `Rc<T>` (DZ0424).
- A `parallel for`: a pass that writes through an `Rc`, itself or in a call, is refused
  (DZ0430), since every pass would write the one value.
- A call through a function value, one stored in a list of systems say, counts what every
  function and closure the program makes into a value of a type that fits writes: the same
  parameters, a result that converts. A function given another as an argument has it counted
  where it is given. `std`'s bodies write none.
- Atomics reached through any of these are not writes of the `Rc`'s value: an `Atomic` is
  changed through `&`, and synchronises.
- Calls that only read through `Rc`s stay side by side, as §22.4's `draw(&sprites)` beside
  `draw_ui(&panels)`.

**Why not a clause.** The other option was a clause in the signature naming the `Rc` types a
function writes through, held to the body and written by `dz fix`, as `kills` and `lends`
are. It would keep each check local, but writing through an `Rc` is common in game code and
spreads to every caller, as `#[main_thread]` does, and the compiler already reads bodies over
the whole program for atomic counts. The price of the choice: whether a call is accepted can
depend on a body its signature does not show, so a change inside a library can refuse a
caller; the message names the call and the `Rc` type.

**Not changed.** Every `Rc<T>` of one `T` is still one place (T-0543 is about telling two
apart), and a pass that makes its own `Rc` and writes it is refused as any other.
