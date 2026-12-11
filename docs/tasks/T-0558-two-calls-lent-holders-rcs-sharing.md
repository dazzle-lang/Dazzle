---
id: T-0558
title: Two calls lent holders of Rcs sharing one value run side by side unless a body writes through one
milestone: M19
status: done
kind: feature
area: threads
---

**Met on 2026-12-11** in the roguelike's fourth feature (T-0138), breeds shared in `Rc`: once
every `Actor` held an `Rc<Breed>`, two games could not be played side by side. The sim's
`parallel { advance(&mut first, 200); advance(&mut second, 200) }` was DZ0424, "both write
through an `Rc<Breed>`", and the window's eight games in a `parallel for &mut g` were DZ0599,
"each pass may write `World`, which holds an `Rc<Breed>`". Nothing in `advance` writes a
`Breed`, which the whole-program analysis of D-0162 already knew: the sim's tournament, whose
passes each make and play a `World`, was accepted.

**Why.** T-0266 (r157) judged handles by type, before anything read the bodies: a handle not
lent as `&` was written, since "a handle given may be the last", and a pass writing its
element was given none. D-0162 (r253) added the analysis from bodies beside those rules
rather than in their place.

**Done 2026-12-11 (D-0165, the user's call; r257).** In `record_parallel` a handle an argument
or receiver reaches is read; what the call writes through any handle is `call_writes`'s, from
the bodies. The checker's `elements_share_handles` is gone: a pass that writes through its
element's handle is DZ0430, which `dz_flow` already said where it happens.

- `tests/run/parallel_rc` gains two calls lent 32 sprites each as `&mut`, every handle sharing
  one `Texture`, swapping each for a clone of the next 200 times side by side, then passes
  that each swap their own sprite's handle. Every count comes back exact, on three runs and
  under ThreadSanitizer (clang).
- `tests/workspace/typed/src/parallel_handles.dz` holds the two forms now accepted; the
  refusals, a call lent `&mut` that writes through it beside a reader
  (`parallel_rc_write_beside_read.dz`, DZ0424) and a pass that does
  (`parallel_for_writes_rc_element.dz`, now DZ0430), are its pair.

**Left as it was:** on one thread, a call given a handle through `&mut` still ends the caller's
views into every value of that type (§14.5, `rc_values_written`). D-0165 says it is the rule
to revise next if a program is refused by it.

## Where the code is

| Piece | Location |
|---|---|
| A call's accesses in a `parallel` block, handles read | `crates/dz_flow/src/ties/body.rs`, `record_parallel` |
| What each function writes through `Rc`s, from bodies | `crates/dz_flow/src/rc_writes.rs` |
| A pass writing through a handle (DZ0430) | `crates/dz_flow/src/ties/body.rs`, `pass_writes_handle` |
| What a pass's element must be (`Send`, `Share`) | `crates/dz_check/src/check/parallel_for.rs`, `parallel_elements` |
| The tests | `tests/run/parallel_rc`, `tests/workspace/typed/src/parallel_handles.dz`, `tests/errors/parallel_for_writes_rc_element.dz` |
