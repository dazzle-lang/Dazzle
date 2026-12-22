---
id: T-0789
title: A shadowed local can take another variable's name in the C
milestone: M4
status: done
kind: bug
area: codegen
---

From the audit of 2026-12-22, [AUD-06](../audit-2026-12-22.md#aud-06): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_c/src/lower.rs`, about line 620

**Done** (2026-12-22): `local_names` looks at every name the body writes before it makes one, so the
second `v` beside a `v_1` is `v_2`. `tests/run/shadow_names` has a function for each kind of binding.
