---
id: T-0848
title: Misspelled and repeated keys in `dazzle.toml` are ignored
milestone: none
status: done
kind: bug
area: project
---

From the audit of 2026-12-22, [AUD-64](../audit-2026-12-22.md#aud-64): **medium**, run and seen. The program that shows it, what it does, what it should do, the cause and a suggested fix and test are in that entry.

## Where the code is

As of `7667dfba`:

- `crates/dz_project/src/lib.rs`

**Done** (2026-12-23, r338). `known_tables` (`crates/dz_project/src/lib.rs`) checks every table's name,
and the keys of `[module]`, `[build]` and `[build.target.<os>]`, whose readers only ever looked for
what they knew; the other tables checked theirs already. `add` (`crates/dz_project/src/toml.rs`)
reports a key or a table written twice, in an inline table too, which took the place of what
`[dependencies]` and `[flags]` said each for itself. Each names the key meant when one is near
(`closest`, moved from `dz_resolve` to `dz_diag`), or lists what there is. `[dependencies.math]`, a
table of its own as other tools write it, was read past as well, and says how to write it here.

Held by `crates/dz_project/tests/manifest_keys.rs`. Every manifest in the repository checks as it did.
