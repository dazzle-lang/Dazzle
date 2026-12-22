---
id: T-0817
title: A node reached through an `Rc` cannot take a child
milestone: M5
status: open
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-40](../audit-2026-12-22.md#aud-40): **high**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Related: T-0794 (AUD-11).

Done with T-0794, whose rule is D-0185.

## Where the code is

As of `7667dfba`:

- `crates/dz_flow/src/ties/body.rs`, about line 3793
