---
id: T-0340
title: Skip the drop of a value built by a function value, or by a trait default an implementation inherits
milestone: M22
status: open
kind: feature
area: ownership
---

The two cases [T-0147](T-0147-skip-more-drops-value-lent-as.md) left, split off on 2026-12-02
when 0.3 was prepared: a value in a region whose drop only frees, built by a call whose body
is not known where it is called, still runs its drop at scope exit. The region's release
frees it anyway, so the cost is a call into the region's `free` per value.

- *A function value's*, `let make: fn(i32) -> List<i32> = counted; make(n)`. Its call is
  placed, since a function type passes the placement on, but which function it is is not
  known. It would skip when every function taken as a value (every `FnItem` and
  `MethodItem` in the program, through a trait's every implementation for a trait's) whose
  type could be this one (the same result type, or one with a parameter) builds whole, and
  nothing else can make a function value: an `extern fn` has no body, so it is not whole, and
  reflection would need checking.
- *A trait's default that an implementation inherits*. `dz_mono`'s `impl_default` copies the
  trait's `Method` body with the implementation's owner, `ImplMethod`, which has no
  placement, so the copy builds every value on the heap, its result too, whatever placement
  it is passed (`Cached::values` in `tests/run/region_skipped_drops` shows it). Such a call
  is not taken as whole. The fix is placement's: emit the copy with the trait body's
  placement (the same expression ids; check that no decision depended on `Self`), and then
  `Drops::implementation` can return the trait's `Method` body for an implementation without
  its own. That is a result placement gap, more than a drop, and belongs with T-0141.

## Where the code is

| Piece | Where |
|---|---|
| Whether a call builds whole: `Whole::value`, `Drops::builds_whole`, `Drops::implementation`, `whole_functions` | `crates/dz_flow/src/release.rs` |
| An inherited default's copy, made with the implementation's owner: `impl_default` | `crates/dz_mono/src/lib.rs` |
| What is kept today | `Cached::values` in `tests/run/region_skipped_drops`; `a_drop_is_skipped_through_calls_traits_and_generic_bodies` in `crates/dz_flow/tests/placement.rs` |

