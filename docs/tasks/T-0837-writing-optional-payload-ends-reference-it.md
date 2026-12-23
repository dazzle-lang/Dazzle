---
id: T-0837
title: Writing an optional's payload ends the reference it was written through
milestone: M5
status: done
kind: bug
area: ownership
---

From the audit of 2026-12-22, [AUD-44](../audit-2026-12-22.md#aud-44): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

Done 2026-12-23 (r343). A payload has no place of its own: it is filed under its optional's. A view of one now
counts how many payloads into its place it is (`Inside::layers`, `crates/dz_flow/src/ties/body.rs`), and an
assignment or a call's kill through it ends only what is further in, or not known to be no further. So in a
`T??`, `a = none` still ends the reference into what `a` held.

Tests: `tests/run/payload_writes`, `tests/errors/payload_write_ends_an_inner_payload.dz`.
`docs/soundness-ties.md` says why it is sound.
