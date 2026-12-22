---
id: T-0817
title: A node reached through an `Rc` cannot take a child
milestone: M5
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-40](../audit-2026-12-22.md#aud-40): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0794 (AUD-11).

Done with T-0794, whose rule is D-0185.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/ties/body.rs`, about line 3793

**Done** (2026-12-22): r325, with T-0794. A handle given to a call counts as able to reach what the call kills only where something it runs opens an `Rc` that may hold the same value (`Writes::opens` in `crates/dz_flow/src/rc_writes.rs`, `opened` in `ties/body.rs`). `push` opens none, nor does `add(&mut self, kid: Rc<Node>)`, so more is accepted than the audit asked for, which was a bare type parameter. `tests/run/rc_handles_in_calls` builds a tree by `push`, `push(null)`, a method, a function, and with `Weak` parents; `steals` in `tests/errors/freed_through_an_rc.dz` is a method that does open the child, and stays refused.
