---
id: T-0792
title: A union variant named without its payload leaves the payload uninitialised
milestone: M8
status: done
kind: bug
area: checker
---

From the audit of 2026-12-22, [AUD-09](../audit-2026-12-22.md#aud-09): **critical**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_check/src/check/paths.rs`, about line 278

**Done** (2026-12-22, r313): a variant named with no braces is checked and built as `Variant{}`,
through `union_variant_literal`. `tests/run/variant_defaults`, `tests/errors/variant_named_without_its_payload.dz`.
