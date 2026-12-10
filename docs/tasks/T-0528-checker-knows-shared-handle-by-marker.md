---
id: T-0528
title: The checker knows a shared handle by a marker trait, not by the names Rc and Weak
milestone: M5
status: open
kind: feature
area: ownership
---

**D-0158 is chosen** but for the conversion trait's name (`ConvertsToBase` proposed, to
confirm when built): the marker is `SharedHandle`, anyone may implement it, and it covers
what a guard reaches only; the conversion moves onto a second trait that only `std`
implements, `Box`, `Rc` and `Weak`, as `Send` and `Share` are `std`'s. **After the 0.5
plan** (the user, 2026-12-10): no hole in safe code waits on it.

The ties check knows that two `Rc<T>`s may hold one value by the names `Rc` and `Weak`, so
a program's own shared handle, written with `unsafe` as `std/memory/rc.dz` is, has the hole
T-0527 closed for `Rc`, and no way to close it. D-0158 proposes a marker trait in `std`,
implemented by `Rc<T>`, which the checker reads in place of the names.

**What to do.**

1. Declare the trait in `std` (one file, listed in `STD_SOURCES`), `: Nullable`, and
   `impl<T> … for Rc<T>`. Find it as `Send` and `Share` are found (`prelude_trait`, beside
   `cx.table.send_trait` in `crates/dz_check/src/lib.rs`).
2. Replace each name match that carries the safety meaning with "implements the trait", or
   "its guard's type does" (which is how `Weak<T>` follows, its guard being an `Rc<T>`):
   - `table.handles` (`crates/dz_check/src/lib.rs`, the `["Rc", "Weak"]` lookup) and
     `is_handle`/`collect_handles` (`crates/dz_check/src/threads.rs`), which
     `handles_reached` and `handles_meet` build on;
   - `shared_root` and `unguarded`'s guard test, `crates/dz_flow/src/ties/body.rs`;
   - the shared place's rendering, `crates/dz_flow/src/ties/report.rs` (`rc_sym`).
3. Leave `missing_default_within`'s exemption (`crates/dz_check/src/lib.rs`) on the names, or
   move it onto the conversion trait: never onto `Nullable`, which would let a program's
   type be made without its constructor (D-0158). Leave `SharedCounts`'s atomic counting
   (`crates/dz_check/src/threads.rs`) on `Rc`: the marker means nothing for threads.
4. The conversion: declare `ConvertsToBase` in `std`, implemented by `Box`, `Rc` and `Weak`;
   refuse an `impl` of it outside `std` (as an `impl` of `Send` or `Share` is); and make
   `is_prelude_handle`, `handle_upcast` (`check.rs`) and `dz_c`'s `lower.rs` ask for the
   trait, keeping `Box`'s `virtual` rule (`DZ0588`). Leave the speed-only uses
   (`unguarded` leaving a guard out, placement's `Rc(…)`) on the names.
5. Tests: a program's own handle, implementing the trait with `unsafe` inside as `Rc`
   does, refused where `tests/flow/rc_shared_value.dz` refuses `Rc`; the same type without
   the `impl` accepted (its author's `unsafe` is trusted); `rc_shared_value.dz` unchanged.
   Spec §14.5 and §14.4, saying a `SharedHandle` hands its value out through its guard
   only; a §21 row; the site's pages on `Rc` if any name the rule.

## Where the code is

| What | Where |
|---|---|
| The names `Rc` and `Weak`, for the shared value | `table.handles`, `crates/dz_check/src/lib.rs`; `is_handle`, `collect_handles`, `handles_meet`, `crates/dz_check/src/threads.rs` |
| One place per type, and the call rule | `shared_root`, `rc_values_written`, `unguarded`, `crates/dz_flow/src/ties/body.rs` |
| How the shared place is shown | `report.rs`, `crates/dz_flow/src/ties/` (`rc_sym`) |
| Handle fields with no default | `missing_default_within`, `crates/dz_check/src/lib.rs` |
| Conversion, left on the names | `is_prelude_handle` (`dz_check/src/lib.rs`), `handle_upcast` (`dz_check/src/check.rs`), `crates/dz_c/src/lower.rs` |
| How `Send` and `Share` are found | `prelude_trait`, `crates/dz_check/src/lib.rs` |
