---
id: T-0794
title: A call can free, through an `Rc`, what one of its own arguments views
milestone: M5
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-11](../audit-2026-12-22.md#aud-11): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

**The rule is settled**: D-0185 (2026-12-22).

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/ties/body.rs`, about line 2034
- `crates/dz_driver/tests/aliasing.rs`
- `tools/fuzz_ties.py`

**Done** (2026-12-22, r325): r325, with T-0817. `rc_writes.rs` keeps two more things for each function: what it frees in the values of the `Rc`s it opens, by path (`Writes::frees`), and which `Rc` types it opens at all (`Writes::opens`). The first comes from the ties walk of each body that writes through an `Rc` (`frees_through_rcs`), its callees' added by the same fixpoint. At a call, `freed_through_an_rc` in `ties/body.rs` tests what is freed against the receiver, each argument and a called closure's captures.

**Tried on the examples, as D-0185 asks**: all of `examples/`, `tests/run` and `tests/bench_programs`, 277 projects, the roguelike among them. None is refused.

`tests/errors/freed_through_an_rc.dz` has eleven calls, each let through and run under AddressSanitizer: every one read freed memory. `tests/run/rc_handles_in_calls` has what is accepted, clean under it. `tools/fuzz_ties.py` makes calls given a view and a handle.

What is left strict: which `Rc`s a function's handles may be is worked out once for all its callers, as T-0543 has it. So `rename(a.name.as_str(), &mut b)` is refused for an unrelated `b` if some other call of `rename` gives it a clone of `a`.

## Where the code is now

| what | where |
|---|---|
| what a body frees, by path | `crates/dz_flow/src/ties/body.rs`: `frees_through_rcs`, `shared_kills` |
| what a function frees and opens, with its callees | `crates/dz_flow/src/rc_writes.rs`: `Writes` |
| the test at a call | `crates/dz_flow/src/ties/body.rs`: `freed_through_an_rc`, `places_freed`, `opened` |
| the message | `crates/dz_flow/src/ties/report.rs`, `by_handle` |
