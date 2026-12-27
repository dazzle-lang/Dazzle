---
id: T-1365
title: a call lets go of an `Rc` whose value an `if let` is using
milestone: M22
status: done
kind: bug
area: flow
---

Found with T-0888, by asking what a closure given to `retain` can do.

```dz
if let &b = h {
    run(fn() { h = null })
    println!("{}", b.items[0])
}
```

`if let` and `or` on an `Rc` hold a strong `Rc` of their own while the block runs (§14.5), and the C leaves it out where
nothing replaces the handle meanwhile (T-0002). Replacing an `Rc` is no kill, so no signature says a call may do it, and the
question was asked only of what the body itself writes and of a `&mut` given to the call. So the value was freed while `b` was
in use.

## The family

Not closures: whatever runs meanwhile. Each of these freed the value (`tools/fuzz_closures.py`, family `rc`, 2084 programs):

- **a closure that captured the handle**, called by name, in a loop, from another closure, from a tuple, an optional or a view struct, given to
  a function, `retain`, `sort_by`, `filter` or `map`, or run by a `drop` or a `defer`;
- **a `&mut` to it kept** in a view struct, a tuple or a closure and written through later;
- **what holds it** changed: a method on the struct, the struct written whole, `replace`;
- **in a function lent the handle**: by the closure, view struct or second `&mut` lent beside it, by a function that writes
  the static it is, or by another handle to the `Rc` whose value it is in;
- **by a function that a value of `std`'s keeps** and calls later: a `Filter` or a `Map` made before the block and walked in it,
  through an `I: Iterate` too, and a `Once`. No call there names a function, so the loop or the method counts as calling any
  function made into a value of the type kept (`kept_functions`). The same shapes hid a kill through another handle.

## What was done

The guard is kept. No program is refused that was not, and what a program means is what §14.5 always said.

- **A handle in the body's own local** is reached by nothing the body did not give a way to it. A `&mut` given to a call is seen
  at the call. One that is *kept*, by a closure, a view struct, a tuple or a list, is noted for the whole body, and the guard stays
  where anything runs in the block.
- **Any other handle** (a parameter's, a capture's, in another `Rc`'s value) keeps its guard where something run in the block may
  replace a handle of its type. That is worked out over the whole program, `RcWrites::of_handles`: which functions replace a handle
  that is not their own. A walk of a tree, or a draw loop, replaces none, and still keeps no guard.
- `std`'s own bodies keep theirs in the second case, as their C is made once for every program.
- **A build that keeps C** (T-0354) holds the answers for each module in its record: an edit in one module that starts to replace a
  handle makes the C of another again.

**What it cost.** `roguelike_frames` was 4% slower at first: a method that only reads, `a.is_peaceful()`, was taken to write what it is called on where the type has a union in it, so a guard stayed in a
closure run for every cell of a search. A `&` to a plain value is no way to write (`may_write` in `ties/body/replaced.rs`); the times are the same as before now (260.6 ms and 261.6, medians of 131 runs in turn). The C of the
other programs of the suite is as it was.

## Where the code is

| What | Where |
|---|---|
| which guards are left out, and why | `crates/dz_flow/src/ties/body/replaced.rs` |
| which functions may replace a handle | `crates/dz_flow/src/rc_writes.rs`, `of_handles` |
| what a loop or a method of `std`'s runs that it keeps | `crates/dz_flow/src/rc_writes.rs`, `kept_functions`, `kept_by_loop`, `kept_by_call` |
| what asks | `crates/dz_c/src/lower.rs`, `crates/dz_c/src/lib.rs` (`handle_writes`) |
| the records of a build | `crates/dz/src/reuse.rs`, `guards` |
| the tests | `tests/run/rc_replaced_by_a_closure`, `crates/dz/tests/incremental.rs`, `tools/fuzz_closures.py` |
